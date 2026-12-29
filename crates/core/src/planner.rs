//! 计划：把「扫描快照 + 选片清单」变成一份可预览、可确认的搬运清单。
//!
//! 逐模块对齐 Python `planner.py`。三条领域规则在这里各有明确落点：
//! - **素材不被漏掉**：收尾时任何还没被提到的候选主干都会带着一条提示出现（`add_uncovered`）。
//! - **同主群不被拆开**：一个文件主干的全部文件一起决定去处（`stem_files`）。
//! - **视频不参与三分类**：视频的去向只有 `place_video` 一个决定点。
//!
//! 这里只做判断：不建目录、不搬文件；磁盘访问只有入口每个分类目录一次「目录是否就绪」，以及目录就绪时逐文件「目标是否已存在同名文件」（与 Python 一致）。

use crate::domain::{
    path_name, AssetFile, Category, Issue, MoveAction, MovePlan, Outcome, ParsedList, StemGroup,
};
use crate::errors::SiungoError;
use crate::layout::ScanResult;
use crate::matcher::match_rows;
use crate::paths::{absolute, path_exists, path_is_dir};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// 计划的开关（对应 Python `build_plan` 的两个关键字参数，默认都为开）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanOptions {
    pub extract_videos: bool,
    pub fallback_by_time: bool,
}

impl Default for PlanOptions {
    fn default() -> Self {
        PlanOptions {
            extract_videos: true,
            fallback_by_time: true,
        }
    }
}

/// 分类 -> 目标文件夹（不创建，只计算）。去处由工作目录的形状说了算。
pub fn target_dirs(scan_result: &ScanResult) -> BTreeMap<Category, PathBuf> {
    scan_result.layout.output_dirs_by_category()
}

/// 生成搬运计划。
pub fn build_plan(
    scan_result: &ScanResult,
    parsed: &ParsedList,
    options: PlanOptions,
) -> Result<MovePlan, SiungoError> {
    reject_unresolved_statuses(parsed)?;

    let mut plan = MovePlan::new(scan_result.work_root().to_path_buf(), parsed.path.clone());
    let targets = target_dirs(scan_result);
    // 每个分类目录只在入口查一次是否就绪；目录不存在时其下不可能有同名文件，逐文件 stat 可跳过。
    let target_ready: BTreeMap<Category, bool> = targets
        .iter()
        .map(|(category, dir)| (*category, path_is_dir(dir)))
        .collect();
    let matched = match_rows(parsed, &scan_result.candidates, options.fallback_by_time);
    let groups = &scan_result.candidates;
    let placed = &scan_result.placed;
    let mut handled: BTreeSet<String> = BTreeSet::new();
    // 已经在本次计划里占用的目标路径。全程只维护这一份。
    let mut planned: BTreeSet<PathBuf> = BTreeSet::new();

    // 1) 清单命中的素材
    for (stem, row) in matched.matched() {
        if !groups.contains_key(&stem) && !placed.contains_key(&stem) {
            // 没人认领：留给收尾的兜底，绝不在这里静默 continue 掉。
            continue;
        }
        handled.insert(stem.clone());
        if is_video_stem(&stem, groups, placed) {
            plan.issues.push(Issue {
                stem: stem.clone(),
                outcome: Outcome::Noted,
                path: stem_folder(&stem, groups, placed),
                detail: "该主干是视频，不参与三分类，按视频处理".to_string(),
                line_no: Some(row.line_no),
            });
            place_video(
                &mut plan,
                &stem,
                &targets,
                &target_ready,
                groups,
                placed,
                &mut planned,
                options.extract_videos,
                Some(row.line_no),
            );
            continue;
        }
        let category = row
            .category
            .expect("未识别的状态取值已在入口被拒绝，走到这里的行必有分类");
        add_stem_actions(
            &mut plan,
            &stem,
            category,
            &targets[&category],
            target_ready[&category],
            groups,
            placed,
            &mut planned,
        );
    }

    // 2) 清单有行、但候选素材里找不到（可能已经躺在某个输出文件夹里）
    for row in &matched.unmatched {
        let Some(located) = placed.get(&row.stem) else {
            if matched.unreadable_time_stems.contains(&row.stem) {
                // 时间兜底本来该救这一行，但清单里的拍摄时间认不出来。
                plan.issues.push(Issue {
                    stem: row.stem.clone(),
                    outcome: Outcome::TimeUnreadable,
                    path: None,
                    detail: format!(
                        "拍摄时间「{}」无法识别，时间兜底用不上，且扫描范围内没有对应素材",
                        row.shot_time
                    ),
                    line_no: Some(row.line_no),
                });
            } else {
                plan.issues.push(Issue {
                    stem: row.stem.clone(),
                    outcome: Outcome::Unmatched,
                    path: None,
                    detail: "清单里有这一行，但扫描范围内没有对应素材".to_string(),
                    line_no: Some(row.line_no),
                });
            }
            continue;
        };
        handled.insert(row.stem.clone());
        if located.is_video() {
            // 视频不参与三分类：清单里哪怕写了「精修」，也只按视频处理。
            place_video(
                &mut plan,
                &row.stem,
                &targets,
                &target_ready,
                groups,
                placed,
                &mut planned,
                options.extract_videos,
                Some(row.line_no),
            );
            continue;
        }
        // 上次分错了或在别处：允许搬运纠正，仍是移动、仍可逆。
        let category = row
            .category
            .expect("未识别的状态取值已在入口被拒绝，走到这里的行必有分类");
        add_stem_actions(
            &mut plan,
            &row.stem,
            category,
            &targets[&category],
            target_ready[&category],
            groups,
            placed,
            &mut planned,
        );
    }

    // 3) 时间兜底出现的歧义：命中的素材一律保持原状，且不再落入「未识别素材」
    for (row, stems) in &matched.ambiguous {
        plan.issues.push(Issue {
            stem: row.stem.clone(),
            outcome: Outcome::Ambiguous,
            path: None,
            detail: format!("拍摄时间命中多个素材，保持原状：{}", stems.join("、")),
            line_no: Some(row.line_no),
        });
        for stem in stems {
            if handled.contains(stem) {
                continue;
            }
            handled.insert(stem.clone());
            let folder = groups.get(stem).and_then(StemGroup::folder);
            plan.issues.push(Issue {
                stem: stem.clone(),
                outcome: Outcome::Ambiguous,
                path: folder,
                detail: format!(
                    "被清单第 {} 行的拍摄时间命中，但结果不唯一，保持原状待人工确认",
                    row.line_no
                ),
                line_no: None,
            });
        }
    }

    // 4) 视频：清单里出现过的主干已在第 1/2 步定过去向，这里只管没被清单提到的
    for (stem, group) in groups {
        if !group.is_video() || handled.contains(stem) {
            continue;
        }
        handled.insert(stem.clone());
        place_video(
            &mut plan,
            stem,
            &targets,
            &target_ready,
            groups,
            placed,
            &mut planned,
            options.extract_videos,
            None,
        );
    }

    // 5) 清单里完全没出现的素材 -> 不保留
    for stem in groups.keys() {
        if handled.contains(stem) {
            continue;
        }
        add_stem_actions(
            &mut plan,
            stem,
            Category::Reject,
            &targets[&Category::Reject],
            target_ready[&Category::Reject],
            groups,
            placed,
            &mut planned,
        );
    }

    // 6) 已就位、清单也没提及的素材：不动，也不报告（不属于本次任务范围）

    add_uncovered(&mut plan, groups);

    plan.actions.sort_by(|left, right| {
        (
            left.category.order(),
            left.stem.as_str(),
            path_name(&left.source).to_lowercase(),
        )
            .cmp(&(
                right.category.order(),
                right.stem.as_str(),
                path_name(&right.source).to_lowercase(),
            ))
    });
    plan.issues.sort_by(|left, right| {
        (left.outcome.order(), left.stem.as_str(), left.detail.as_str()).cmp(&(
            right.outcome.order(),
            right.stem.as_str(),
            right.detail.as_str(),
        ))
    });
    log::info!(
        "计划：{} 个待搬运文件 / {} 条提示",
        plan.actions.len(),
        plan.issues.len()
    );
    Ok(plan)
}

// ---------------------------------------------------------------- 规则落点

/// 状态还没定的清单不该走到这里（正常路径上 `workflow::prepare` 会先拦住）。
fn reject_unresolved_statuses(parsed: &ParsedList) -> Result<(), SiungoError> {
    let unresolved: BTreeSet<&str> = parsed
        .rows
        .iter()
        .filter(|row| row.category.is_none())
        .map(|row| row.status_raw.as_str())
        .collect();
    if unresolved.is_empty() {
        return Ok(());
    }
    let labels: Vec<&str> = unresolved.into_iter().collect();
    Err(SiungoError::Other(format!(
        "这些状态取值还没有归属，不能生成搬运计划：{}",
        labels.join("、")
    )))
}

/// 一个文件主干的**全部**文件：候选位置的一半 + 已经躺在输出文件夹里的另一半。
fn stem_files<'a>(
    stem: &str,
    groups: &'a BTreeMap<String, StemGroup>,
    placed: &'a BTreeMap<String, StemGroup>,
) -> Vec<&'a AssetFile> {
    let mut files: Vec<&AssetFile> = Vec::new();
    let mut seen: BTreeSet<&Path> = BTreeSet::new();
    for group in [groups.get(stem), placed.get(stem)].into_iter().flatten() {
        for asset in &group.files {
            if seen.insert(asset.path.as_path()) {
                files.push(asset);
            }
        }
    }
    files
}

fn stem_group<'a>(
    stem: &str,
    groups: &'a BTreeMap<String, StemGroup>,
    placed: &'a BTreeMap<String, StemGroup>,
) -> Option<&'a StemGroup> {
    groups.get(stem).or_else(|| placed.get(stem))
}

fn is_video_stem(
    stem: &str,
    groups: &BTreeMap<String, StemGroup>,
    placed: &BTreeMap<String, StemGroup>,
) -> bool {
    stem_group(stem, groups, placed).is_some_and(StemGroup::is_video)
}

fn stem_folder(
    stem: &str,
    groups: &BTreeMap<String, StemGroup>,
    placed: &BTreeMap<String, StemGroup>,
) -> Option<PathBuf> {
    stem_group(stem, groups, placed).and_then(StemGroup::folder)
}

/// 视频的唯一去向决定点：不参与三分类；没勾选提取就留在原地。
#[allow(clippy::too_many_arguments)]
fn place_video(
    plan: &mut MovePlan,
    stem: &str,
    targets: &BTreeMap<Category, PathBuf>,
    target_ready: &BTreeMap<Category, bool>,
    groups: &BTreeMap<String, StemGroup>,
    placed: &BTreeMap<String, StemGroup>,
    planned: &mut BTreeSet<PathBuf>,
    extract_videos: bool,
    line_no: Option<usize>,
) {
    if !extract_videos {
        plan.issues.push(Issue {
            stem: stem.to_string(),
            outcome: Outcome::LeftInPlace,
            path: stem_folder(stem, groups, placed),
            detail: "未勾选提取视频，留在原地".to_string(),
            line_no,
        });
        return;
    }
    add_stem_actions(
        plan,
        stem,
        Category::Video,
        &targets[&Category::Video],
        target_ready[&Category::Video],
        groups,
        placed,
        planned,
    );
}

/// 收尾兜底：到这一步还没被任何一边提到的候选主干，绝不静默丢掉。
fn add_uncovered(plan: &mut MovePlan, groups: &BTreeMap<String, StemGroup>) {
    let covered = plan.covered_stems();
    let uncovered: Vec<&String> = groups.keys().filter(|stem| !covered.contains(*stem)).collect();
    for stem in &uncovered {
        plan.issues.push(Issue {
            stem: (*stem).clone(),
            outcome: Outcome::Noted,
            path: groups.get(*stem).and_then(StemGroup::folder),
            detail: "这次没有为它做出任何决定，保持原状".to_string(),
            line_no: None,
        });
    }
    if !uncovered.is_empty() {
        log::error!("这些主干既没进计划也没被提示，已按「保持原状」记下来：{uncovered:?}");
    }
}

/// 目标是否已被占用：同计划内同名目标，或目录就绪时磁盘上已有同名文件。
fn target_is_taken(planned: &BTreeSet<PathBuf>, target: &Path, dir_ready: bool) -> bool {
    planned.contains(target) || (dir_ready && path_exists(target))
}

/// 把一个同主群的全部文件挂到同一个目标分类下。
#[allow(clippy::too_many_arguments)]
fn add_stem_actions(
    plan: &mut MovePlan,
    stem: &str,
    category: Category,
    target_dir: &Path,
    dir_ready: bool,
    groups: &BTreeMap<String, StemGroup>,
    placed: &BTreeMap<String, StemGroup>,
    planned: &mut BTreeSet<PathBuf>,
) {
    let dir_name = path_name(target_dir);
    for asset in stem_files(stem, groups, placed) {
        let target = target_dir.join(asset.name());
        let source_parent = asset.path.parent().unwrap_or_else(|| Path::new(""));
        if same_folder(source_parent, target_dir) {
            plan.issues.push(Issue {
                stem: stem.to_string(),
                outcome: Outcome::AlreadyPlaced,
                path: Some(asset.path.clone()),
                detail: format!("已在 {dir_name}/，跳过"),
                line_no: None,
            });
            continue;
        }
        if target_is_taken(planned, &target, dir_ready) {
            plan.issues.push(Issue {
                stem: stem.to_string(),
                outcome: Outcome::Conflict,
                path: Some(asset.path.clone()),
                detail: format!("目标已有同名文件，跳过：{}", target.display()),
                line_no: None,
            });
            continue;
        }
        plan.actions.push(MoveAction {
            stem: stem.to_string(),
            category,
            source: asset.path.clone(),
            target: target.clone(),
            size: asset.size,
        });
        planned.insert(target);
    }
}

/// 两个文件夹是不是同一个：纯路径比较，不碰磁盘（等价 `os.path.normcase(abspath(a))`）。
fn same_folder(left: &Path, right: &Path) -> bool {
    normcase_abs(left) == normcase_abs(right)
}

fn normcase_abs(path: &Path) -> String {
    let text = absolute(path).display().to_string();
    if cfg!(windows) {
        text.replace('/', "\\").to_lowercase()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::local_to_timestamp;
    use crate::csv_reader::parse_list;
    use crate::domain::{
        file_suffix_lower, is_video_name, normalise_stem, path_name, AssetFile, Category, Issue,
        ListRow, MovePlan, Outcome, ParsedList, StemGroup,
    };
    use crate::layout::{INBOX_DIR_NAME, ScanResult, WorkLayout};
    use crate::scanner;
    use crate::workflow;
    use chrono::NaiveDateTime;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, SystemTime};

    /// 临时工作根目录：进程 id + 原子计数器保证并行不撞名，Drop 时清理。
    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(tag: &str) -> Self {
            let pid = std::process::id();
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!("siungo_planner_{tag}_{pid}_{n}"));
            fs::create_dir_all(&path).unwrap();
            TempRoot(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn inbox(&self) -> PathBuf {
            self.0.join(INBOX_DIR_NAME)
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// 造文件：`folder=None` 落待分类；`Some("")` 落工作根目录；其余按名字建子文件夹。
    fn write_files(root: &Path, names: &[&str], folder: Option<&str>, content: &[u8]) -> Vec<PathBuf> {
        let base = match folder {
            None => root.join(INBOX_DIR_NAME),
            Some("") => root.to_path_buf(),
            Some(name) => root.join(name),
        };
        fs::create_dir_all(&base).unwrap();
        names
            .iter()
            .map(|name| {
                let path = base.join(name);
                fs::write(&path, content).unwrap();
                path
            })
            .collect()
    }

    /// 写一份选片清单（四列：文件名,状态,留言,拍摄时间），默认放工作根目录。
    fn make_list(root: &Path, rows: &[(&str, &str, &str, &str)]) -> PathBuf {
        let mut lines = vec!["文件名,状态,留言,拍摄时间".to_string()];
        for (name, status, remark, time) in rows {
            lines.push(format!("{name},{status},{remark},{time}"));
        }
        let path = root.join("选片清单.csv");
        fs::write(&path, lines.join("\n") + "\n").unwrap();
        path
    }

    /// 扫描 + 解析清单 + 出计划（对应 Python `plan_for(prepare(scan(WorkLayout(job)), list_path))`）。
    fn plan_for_root(root: &Path, list_path: &Path, options: PlanOptions) -> MovePlan {
        let layout = WorkLayout::new(root);
        let scan = scanner::scan(&layout).unwrap();
        let task = workflow::prepare(&scan, Some(list_path), None, None).unwrap();
        workflow::plan_for(&task, options).unwrap()
    }

    fn stems_by_category(plan: &MovePlan) -> BTreeMap<Category, BTreeSet<String>> {
        let mut grouped: BTreeMap<Category, BTreeSet<String>> = BTreeMap::new();
        for action in &plan.actions {
            grouped
                .entry(action.category)
                .or_default()
                .insert(action.stem.clone());
        }
        grouped
    }

    fn asset_file(path: &Path, mtime: f64) -> AssetFile {
        let name = path_name(path);
        AssetFile {
            stem: normalise_stem(&name),
            ext: file_suffix_lower(&name),
            is_video: is_video_name(&name),
            mtime,
            size: 0,
            path: path.to_path_buf(),
        }
    }

    // 对应 tests/test_planner.py::test_three_categories_split
    #[test]
    fn test_three_categories_split() {
        let root = TempRoot::new("three_categories");
        write_files(
            root.path(),
            &["A1.JPG", "A1.ARW", "A2.JPG", "A3.JPG", "A4.JPG"],
            None,
            b"data",
        );
        let list = make_list(root.path(), &[("A1.JPG", "精修", "", ""), ("A2.JPG", "保留", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        let grouped = stems_by_category(&plan);
        assert_eq!(
            grouped.get(&Category::Retouch).unwrap(),
            &BTreeSet::from(["A1".to_string()])
        );
        assert_eq!(
            grouped.get(&Category::Keep).unwrap(),
            &BTreeSet::from(["A2".to_string()])
        );
        assert_eq!(
            grouped.get(&Category::Reject).unwrap(),
            &BTreeSet::from(["A3".to_string(), "A4".to_string()])
        );
        // A1 的 JPG + ARW 一起走
        assert_eq!(plan.total_files(), 5);
        assert!(plan.issues.is_empty());
    }

    // 对应 tests/test_planner.py::test_targets_are_flat_under_work_root
    #[test]
    fn test_targets_are_flat_under_work_root() {
        let root = TempRoot::new("flat_targets");
        write_files(root.path(), &["A1.JPG"], None, b"data");
        let list = make_list(root.path(), &[("A1.JPG", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert_eq!(
            plan.actions[0].target,
            root.path().join("精修").join("A1.JPG")
        );
    }

    // 对应 tests/test_planner.py::test_unlisted_media_defaults_to_reject
    #[test]
    fn test_unlisted_media_defaults_to_reject() {
        let root = TempRoot::new("unlisted_reject");
        write_files(root.path(), &["A1.JPG", "B9.JPG"], None, b"data");
        let list = make_list(root.path(), &[("A1.JPG", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        let rejects: Vec<&str> = plan
            .actions
            .iter()
            .filter(|action| action.category == Category::Reject)
            .map(|action| action.stem.as_str())
            .collect();
        assert_eq!(rejects, vec!["B9"]);
    }

    // 对应 tests/test_planner.py::test_non_media_files_are_never_touched
    #[test]
    fn test_non_media_files_are_never_touched() {
        let root = TempRoot::new("non_media");
        write_files(
            root.path(),
            &["SiungoPhotoMoving.exe", "README.md", "使用说明.txt", "config.json"],
            Some(""),
            b"data",
        );
        write_files(root.path(), &["A1.JPG"], None, b"data");
        let list = make_list(root.path(), &[("A1.JPG", "保留", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        let names: Vec<String> = plan
            .actions
            .iter()
            .map(|action| path_name(&action.source))
            .collect();
        assert_eq!(names, vec!["A1.JPG"]);
    }

    // 对应 tests/test_planner.py::test_sidecar_travels_with_its_group
    #[test]
    fn test_sidecar_travels_with_its_group() {
        let root = TempRoot::new("sidecar");
        write_files(root.path(), &["A1.JPG"], None, b"data");
        write_files(root.path(), &["A1.xmp"], Some(""), b"data");
        let list = make_list(root.path(), &[("A1.JPG", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        let names: Vec<String> = plan
            .actions
            .iter()
            .map(|action| path_name(&action.source))
            .collect();
        assert_eq!(names, vec!["A1.JPG", "A1.xmp"]);
        let parents: Vec<&str> = plan
            .actions
            .iter()
            .map(|action| action.target.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or_default())
            .collect();
        assert_eq!(parents, vec!["精修", "精修"]);
    }

    // 对应 tests/test_planner.py::test_video_extraction_on
    #[test]
    fn test_video_extraction_on() {
        let root = TempRoot::new("video_on");
        write_files(root.path(), &["A1.JPG", "CLIP.MP4"], None, b"data");
        let list = make_list(root.path(), &[("A1.JPG", "保留", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        let videos: Vec<&str> = plan
            .actions
            .iter()
            .filter(|action| action.category == Category::Video)
            .map(|action| action.stem.as_str())
            .collect();
        assert_eq!(videos, vec!["CLIP"]);
    }

    // 对应 tests/test_planner.py::test_video_extraction_off_leaves_in_place
    #[test]
    fn test_video_extraction_off_leaves_in_place() {
        let root = TempRoot::new("video_off");
        write_files(root.path(), &["A1.JPG", "CLIP.MP4"], None, b"data");
        let list = make_list(root.path(), &[("A1.JPG", "保留", "", "")]);

        let options = PlanOptions {
            extract_videos: false,
            fallback_by_time: true,
        };
        let plan = plan_for_root(root.path(), &list, options);

        assert!(plan
            .actions
            .iter()
            .all(|action| action.category != Category::Video));
        let left: Vec<&str> = plan
            .issues
            .iter()
            .filter(|issue| issue.outcome == Outcome::LeftInPlace)
            .map(|issue| issue.stem.as_str())
            .collect();
        assert_eq!(left, vec!["CLIP"]);
    }

    // 对应 tests/test_planner.py::test_video_row_in_list_is_not_classified
    #[test]
    fn test_video_row_in_list_is_not_classified() {
        let root = TempRoot::new("video_row");
        write_files(root.path(), &["CLIP.MP4"], None, b"data");
        let list = make_list(root.path(), &[("CLIP.MP4", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        let classified: Vec<(String, Category)> = plan
            .actions
            .iter()
            .map(|action| (action.stem.clone(), action.category))
            .collect();
        assert_eq!(classified, vec![("CLIP".to_string(), Category::Video)]);
        assert!(plan
            .issues
            .iter()
            .any(|issue| issue.outcome == Outcome::Noted));
    }

    // 对应 tests/test_planner.py::test_target_conflict_is_skipped
    #[test]
    fn test_target_conflict_is_skipped() {
        let root = TempRoot::new("conflict");
        write_files(root.path(), &["A1.JPG"], None, b"data");
        write_files(root.path(), &["A1.JPG"], Some("保留"), b"data");
        let list = make_list(root.path(), &[("A1.JPG", "保留", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert!(plan.actions.is_empty());
        let outcomes: Vec<Outcome> = plan.issues.iter().map(|issue| issue.outcome).collect();
        assert_eq!(outcomes, vec![Outcome::Conflict, Outcome::AlreadyPlaced]);
    }

    // 对应 tests/test_planner.py::test_rerun_is_idempotent
    #[test]
    fn test_rerun_is_idempotent() {
        let root = TempRoot::new("idempotent");
        write_files(root.path(), &["A1.JPG", "A1.ARW"], Some("精修"), b"data");
        let list = make_list(root.path(), &[("A1.JPG", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert!(plan.actions.is_empty());
        let outcomes: std::collections::BTreeSet<Outcome> =
            plan.issues.iter().map(|issue| issue.outcome).collect();
        assert_eq!(outcomes, std::collections::BTreeSet::from([Outcome::AlreadyPlaced]));
    }

    // 对应 tests/test_planner.py::test_file_in_wrong_folder_is_corrected
    #[test]
    fn test_file_in_wrong_folder_is_corrected() {
        let root = TempRoot::new("wrong_folder");
        write_files(root.path(), &["A1.JPG"], Some("保留"), b"data");
        let list = make_list(root.path(), &[("A1.JPG", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert_eq!(plan.actions.len(), 1);
        let action = &plan.actions[0];
        assert_eq!(action.category, Category::Retouch);
        assert_eq!(
            action.source.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()),
            Some("保留")
        );
        assert_eq!(
            action.target.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()),
            Some("精修")
        );
    }

    // 对应 tests/test_planner.py::test_ambiguous_files_stay_put
    #[test]
    fn test_ambiguous_files_stay_put() {
        let root = TempRoot::new("ambiguous");
        let stamp = "2023-11-14 22:13:20";
        let naive = NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S").unwrap();
        let key = local_to_timestamp(naive);

        let a1 = root.inbox().join("A1.JPG");
        let a2 = root.inbox().join("A2.JPG");
        fs::create_dir_all(root.inbox()).unwrap();
        let mut candidates = BTreeMap::new();
        for (path, offset) in [(&a1, 0.4_f64), (&a2, 0.8_f64)] {
            let mut group = StemGroup::new(normalise_stem(&path_name(path)));
            group.files.push(asset_file(path, key as f64 + offset));
            candidates.insert(group.stem.clone(), group);
        }
        let scan = ScanResult {
            layout: WorkLayout::new(root.path()),
            candidates,
            placed: BTreeMap::new(),
            csv_candidates: Vec::new(),
        };
        let parsed = ParsedList {
            path: root.path().join("选片清单.csv"),
            encoding: "utf-8".to_string(),
            delimiter: ",".to_string(),
            column_map: BTreeMap::new(),
            rows: vec![ListRow {
                line_no: 1,
                raw_name: "X.JPG".to_string(),
                stem: "X".to_string(),
                status_raw: "保留".to_string(),
                category: Some(Category::Keep),
                shot_time: stamp.to_string(),
                remark: String::new(),
            }],
        };

        let plan = build_plan(&scan, &parsed, PlanOptions::default()).unwrap();

        assert!(plan.actions.is_empty());
        let ambiguous: Vec<&Issue> = plan
            .issues
            .iter()
            .filter(|issue| issue.outcome == Outcome::Ambiguous)
            .collect();
        assert_eq!(ambiguous.len(), 3);
    }

    // 对应 tests/test_planner.py::test_unmatched_row_is_reported
    #[test]
    fn test_unmatched_row_is_reported() {
        let root = TempRoot::new("unmatched");
        write_files(root.path(), &["A2.JPG"], None, b"data");
        let list = make_list(root.path(), &[("A1.JPG", "保留", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert!(plan
            .issues
            .iter()
            .any(|issue| issue.outcome == Outcome::Unmatched));
        let stems: Vec<&str> = plan
            .actions
            .iter()
            .map(|action| action.stem.as_str())
            .collect();
        assert_eq!(stems, vec!["A2"]);
    }

    // 对应 tests/test_planner.py::test_plan_bytes_and_counts
    #[test]
    fn test_plan_bytes_and_counts() {
        let root = TempRoot::new("bytes_counts");
        write_files(root.path(), &["A1.JPG"], None, b"1234567890");
        let list = make_list(root.path(), &[("A1.JPG", "保留", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert_eq!(plan.total_bytes(), 10);
        let keep = plan
            .counts_by_category()
            .into_iter()
            .find(|(category, _)| *category == Category::Keep)
            .unwrap();
        assert_eq!(keep.1, (1, 1));
    }

    // 对应 tests/test_planner.py::test_unreadable_shot_time_gets_its_own_hint
    #[test]
    fn test_unreadable_shot_time_gets_its_own_hint() {
        let root = TempRoot::new("time_unreadable");
        write_files(root.path(), &["A2.JPG"], None, b"data");
        let list = make_list(
            root.path(),
            &[("A1.JPG", "保留", "", "21/09/2026 15:54")],
        );

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        let hints: Vec<&Issue> = plan
            .issues
            .iter()
            .filter(|issue| issue.outcome == Outcome::TimeUnreadable)
            .collect();
        assert_eq!(hints.len(), 1);
        assert!(hints[0].detail.contains("拍摄时间"));
        assert_eq!(hints[0].stem, "A1");
        assert!(!plan
            .issues
            .iter()
            .any(|issue| issue.outcome == Outcome::Unmatched));
    }

    // 对应 tests/test_planner.py::test_placed_row_with_unreadable_time_is_still_already_placed
    #[test]
    fn test_placed_row_with_unreadable_time_is_still_already_placed() {
        let root = TempRoot::new("placed_unreadable");
        write_files(root.path(), &["A1.JPG"], Some("保留"), b"data");
        let list = make_list(
            root.path(),
            &[("A1.JPG", "保留", "", "21/09/2026 15:54")],
        );

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert!(plan.actions.is_empty());
        let outcomes: std::collections::BTreeSet<Outcome> =
            plan.issues.iter().map(|issue| issue.outcome).collect();
        assert_eq!(outcomes, std::collections::BTreeSet::from([Outcome::AlreadyPlaced]));
    }

    // 对应 tests/test_planner.py::test_a_split_group_is_reunited
    #[test]
    fn test_a_split_group_is_reunited() {
        let root = TempRoot::new("split_reunite");
        write_files(root.path(), &["A1.ARW"], None, b"data");
        write_files(root.path(), &["A1.JPG"], Some("精修"), b"data");
        let list = make_list(root.path(), &[("A1.JPG", "保留", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        let mut actual: Vec<(String, String)> = plan
            .actions
            .iter()
            .map(|action| {
                (
                    path_name(&action.source),
                    action.target.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or_default().to_string(),
                )
            })
            .collect();
        actual.sort();
        assert_eq!(
            actual,
            vec![
                ("A1.ARW".to_string(), "保留".to_string()),
                ("A1.JPG".to_string(), "保留".to_string()),
            ]
        );
        assert!(plan.issues.is_empty());
    }

    // 对应 tests/test_planner.py::test_a_stray_half_in_a_wrong_folder_is_corrected_too
    #[test]
    fn test_a_stray_half_in_a_wrong_folder_is_corrected_too() {
        let root = TempRoot::new("stray_half");
        write_files(root.path(), &["A1.JPG"], None, b"data");
        write_files(root.path(), &["A1.ARW"], Some("不保留"), b"data");
        let list = make_list(root.path(), &[("A1.JPG", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        let parents: std::collections::BTreeSet<&str> = plan
            .actions
            .iter()
            .map(|action| action.target.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or_default())
            .collect();
        assert_eq!(parents, std::collections::BTreeSet::from(["精修"]));
        let names: std::collections::BTreeSet<String> = plan
            .actions
            .iter()
            .map(|action| path_name(&action.source))
            .collect();
        assert_eq!(
            names,
            std::collections::BTreeSet::from(["A1.JPG".to_string(), "A1.ARW".to_string()])
        );
    }

    // 对应 tests/test_planner.py::test_a_group_already_whole_in_the_right_folder_stays_put
    #[test]
    fn test_a_group_already_whole_in_the_right_folder_stays_put() {
        let root = TempRoot::new("whole_right");
        write_files(root.path(), &["A1.JPG", "A1.ARW"], Some("精修"), b"data");
        let list = make_list(root.path(), &[("A1.JPG", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert!(plan.actions.is_empty());
        let outcomes: std::collections::BTreeSet<Outcome> =
            plan.issues.iter().map(|issue| issue.outcome).collect();
        assert_eq!(outcomes, std::collections::BTreeSet::from([Outcome::AlreadyPlaced]));
    }

    // 对应 tests/test_planner.py::test_a_second_run_does_not_drag_a_video_back_out_of_the_video_folder
    #[test]
    fn test_a_second_run_does_not_drag_a_video_back_out_of_the_video_folder() {
        let root = TempRoot::new("video_idempotent");
        write_files(root.path(), &["CLIP.MP4"], Some("视频"), b"data");
        let list = make_list(root.path(), &[("CLIP.MP4", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert!(plan.actions.is_empty());
        let outcomes: std::collections::BTreeSet<Outcome> =
            plan.issues.iter().map(|issue| issue.outcome).collect();
        assert_eq!(outcomes, std::collections::BTreeSet::from([Outcome::AlreadyPlaced]));
    }

    // 对应 tests/test_planner.py::test_video_extraction_off_leaves_a_split_video_alone
    #[test]
    fn test_video_extraction_off_leaves_a_split_video_alone() {
        let root = TempRoot::new("split_video_off");
        write_files(root.path(), &["CLIP.MP4"], None, b"data");
        let list = make_list(root.path(), &[("CLIP.MP4", "精修", "", "")]);

        let options = PlanOptions {
            extract_videos: false,
            fallback_by_time: true,
        };
        let plan = plan_for_root(root.path(), &list, options);

        assert!(plan.actions.is_empty());
        assert!(plan
            .issues
            .iter()
            .any(|issue| issue.outcome == Outcome::LeftInPlace));
    }

    // 对应 tests/test_planner.py::test_every_candidate_stem_is_covered
    #[test]
    fn test_every_candidate_stem_is_covered() {
        let root = TempRoot::new("coverage");
        write_files(
            root.path(),
            &["A1.JPG", "A2.JPG", "A3.DNG", "CLIP.MP4", "MIX.MOV", "MIX.JPG"],
            None,
            b"data",
        );
        write_files(root.path(), &["A2.JPG"], Some("保留"), b"data");
        let list = make_list(
            root.path(),
            &[
                ("A1.JPG", "精修", "", ""),
                ("A2.JPG", "保留", "", ""),
                ("CLIP.MP4", "保留", "", ""),
            ],
        );

        let layout = WorkLayout::new(root.path());
        let scan = scanner::scan(&layout).unwrap();
        let candidates = scan.candidates.keys().cloned().collect::<BTreeSet<_>>();
        let task = workflow::prepare(&scan, Some(&list), None, None).unwrap();
        let plan = workflow::plan_for(&task, PlanOptions::default()).unwrap();

        assert!(candidates.is_subset(&plan.covered_stems()));
    }

    // 对应 tests/test_planner.py::test_unresolved_status_is_refused_instead_of_faked_as_missing
    #[test]
    fn test_unresolved_status_is_refused_instead_of_faked_as_missing() {
        let root = TempRoot::new("unresolved");
        write_files(root.path(), &["A3.DNG"], None, b"data");
        let list = make_list(root.path(), &[("A3.DNG", "待定", "", "")]);

        let parsed = parse_list(&list, None).unwrap();
        assert!(parsed.rows[0].category.is_none());

        let layout = WorkLayout::new(root.path());
        let scan = scanner::scan(&layout).unwrap();
        let result = build_plan(&scan, &parsed, PlanOptions::default());

        let error = result.expect_err("未识别状态应被拒绝");
        let message = error.message();
        assert!(message.contains("待定"));
        assert!(!message.contains(Outcome::Unmatched.value()));
    }

    // 对应 tests/test_planner.py::test_total_bytes_is_a_pure_calculation
    #[test]
    fn test_total_bytes_is_a_pure_calculation() {
        let root = TempRoot::new("pure_bytes");
        write_files(root.path(), &["A1.JPG"], None, b"1234567890");
        let list = make_list(root.path(), &[("A1.JPG", "保留", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());
        assert_eq!(plan.total_bytes(), 10);

        // 素材没了，计划里的数字不该变
        fs::remove_file(root.inbox().join("A1.JPG")).unwrap();
        assert_eq!(plan.total_bytes(), 10);
    }

    // 对应 tests/test_planner.py::test_plan_survives_a_machine_without_long_path_support
    #[test]
    fn test_plan_survives_a_machine_without_long_path_support() {
        let root = TempRoot::new("long_path");
        let mut deep = root.path().join("long");
        while deep.as_os_str().len() < 240 {
            deep = deep.join("dddddddddddddddddddddddddddddd");
        }
        let inbox = deep.join(INBOX_DIR_NAME);
        fs::create_dir_all(&inbox).unwrap();
        fs::write(inbox.join("A1.JPG"), vec![b'x'; 10_000]).unwrap();
        fs::write(
            deep.join("选片清单.csv"),
            "文件名,状态\nA1.JPG,保留\n",
        )
        .unwrap();

        let layout = WorkLayout::new(&deep);
        let scan = scanner::scan(&layout).unwrap();
        let task = workflow::prepare(&scan, None, None, None).unwrap();
        let plan = workflow::plan_for(&task, PlanOptions::default()).unwrap();

        let parents: Vec<&str> = plan
            .actions
            .iter()
            .map(|action| action.target.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or_default())
            .collect();
        assert_eq!(parents, vec!["保留"]);
        assert_eq!(plan.total_bytes(), 10_000);
    }

    // 对应 issue #65：后缀行认领的主干不被时间兜底抢走；未匹配行出 Unmatched 提示，无 Ambiguous。
    #[test]
    fn test_suffix_claimed_stem_not_robbed_by_time_fallback() {
        let root = TempRoot::new("suffix_time_claim");
        write_files(root.path(), &["IMG_0001.JPG", "IMG_0002.JPG"], None, b"data");
        let stamp = "2023-11-14 22:13:20";
        let naive = NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d %H:%M:%S").unwrap();
        let key = local_to_timestamp(naive);
        for (name, off) in [("IMG_0001.JPG", 0.4_f64), ("IMG_0002.JPG", 100.4_f64)] {
            let path = root.inbox().join(name);
            let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.set_modified(
                SystemTime::UNIX_EPOCH + Duration::from_secs((key as f64 + off) as u64),
            )
            .unwrap();
        }
        let list = make_list(
            root.path(),
            &[
                ("IMG_0001_edit.JPG", "精修", "", ""),
                ("OTHER.JPG", "保留", "", stamp),
            ],
        );

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        let retouched: Vec<&str> = plan
            .actions
            .iter()
            .filter(|action| action.category == Category::Retouch)
            .map(|action| action.stem.as_str())
            .collect();
        assert_eq!(retouched, vec!["IMG_0001"]);
        let unmatched: Vec<&str> = plan
            .issues
            .iter()
            .filter(|issue| issue.outcome == Outcome::Unmatched)
            .map(|issue| issue.stem.as_str())
            .collect();
        assert_eq!(unmatched, vec!["OTHER"]);
        assert!(!plan
            .issues
            .iter()
            .any(|issue| issue.outcome == Outcome::Ambiguous));
    }

    // 对应 issue #67：目标分类目录不存在时仍生成动作，且规划器不建目录（目录就绪集合在入口算一次）。
    #[test]
    fn test_missing_target_dir_still_generates_actions() {
        let root = TempRoot::new("missing_dir_actions");
        write_files(root.path(), &["A1.JPG"], None, b"data");
        let list = make_list(root.path(), &[("A1.JPG", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert_eq!(plan.actions.len(), 1);
        let target = &plan.actions[0].target;
        // 规划器不建目录：规划结束后目标分类目录仍不存在，也不做逐文件磁盘同名查询。
        assert!(!path_is_dir(target.parent().unwrap()));
    }

    // 对应 issue #67：目标目录已就绪且存在同名文件时，仍逐文件检查并报 Conflict。
    #[test]
    fn test_existing_target_dir_same_name_still_conflict() {
        let root = TempRoot::new("ready_conflict");
        write_files(root.path(), &["A1.JPG"], None, b"data");
        write_files(root.path(), &["A1.JPG"], Some("精修"), b"data");
        let list = make_list(root.path(), &[("A1.JPG", "精修", "", "")]);

        let plan = plan_for_root(root.path(), &list, PlanOptions::default());

        assert!(plan.actions.is_empty());
        let outcomes: Vec<Outcome> = plan.issues.iter().map(|issue| issue.outcome).collect();
        assert!(outcomes.contains(&Outcome::Conflict));
    }

    // 对应 issue #67：目录未就绪时跳过磁盘同名查询；同计划内已占用目标仍走 planned 冲突。
    #[test]
    fn test_target_taken_skips_disk_check_when_dir_not_ready() {
        let root = TempRoot::new("dir_ready_flag");
        let target = root.path().join("精修").join("A1.JPG");
        let planned: BTreeSet<PathBuf> = BTreeSet::new();

        // 目录不存在：不做磁盘同名查询，直接视为未占用。
        assert!(!target_is_taken(&planned, &target, false));

        // 目录就绪但磁盘上无同名文件：未占用。
        let ready = root.path().join("精修");
        fs::create_dir_all(&ready).unwrap();
        assert!(!target_is_taken(&planned, &target, true));

        // 已被本计划占用：planned 冲突照常命中（与目录是否就绪无关）。
        let mut planned = planned;
        planned.insert(target.clone());
        assert!(target_is_taken(&planned, &target, true));
        assert!(target_is_taken(&planned, &target, false));
    }
}