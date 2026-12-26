//! 工作目录的形状：素材可能在哪、输出去哪、选片清单在哪。
//!
//! 逐模块对齐 Python `layout.py`。本模块是纯的：只做路径运算与数据，不碰磁盘。

use crate::domain::{Category, StemGroup};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 工作目录下用于临时堆放未整理素材的文件夹（见 CONTEXT.md 的「待分类」）。
pub const INBOX_DIR_NAME: &str = "待分类";

/// 分类的默认输出文件夹名（改名的入口是 config.json 的 `output_dir_names`）。
pub fn default_output_dir_name(category: Category) -> &'static str {
    match category {
        Category::Retouch => "精修",
        Category::Keep => "保留",
        Category::Reject => "不保留",
        Category::Video => "视频",
    }
}

/// 四个分类 -> 默认文件夹名。
pub fn default_output_dir_names() -> BTreeMap<Category, String> {
    Category::ORDER
        .into_iter()
        .map(|category| (category, default_output_dir_name(category).to_string()))
        .collect()
}

/// 一个工作目录，以及它下面每个文件夹的含义。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkLayout {
    pub root: PathBuf,
    /// 分类 -> 文件夹名。人改过就以改过的为准；缺键或空值回退默认。
    pub output_names: BTreeMap<Category, String>,
}

impl WorkLayout {
    /// 默认文件夹名的工作目录。
    pub fn new(root: impl Into<PathBuf>) -> Self {
        WorkLayout {
            root: root.into(),
            output_names: default_output_dir_names(),
        }
    }

    /// 带自定义文件夹名的工作目录（空表等价于默认）。
    pub fn with_names(
        root: impl Into<PathBuf>,
        output_names: BTreeMap<Category, String>,
    ) -> Self {
        WorkLayout {
            root: root.into(),
            output_names,
        }
    }

    /// 「待分类」文件夹。
    pub fn inbox(&self) -> PathBuf {
        self.root.join(INBOX_DIR_NAME)
    }

    /// 素材与选片清单只可能出现在这两层里：工作根目录 + 待分类。
    pub fn media_dirs(&self) -> Vec<PathBuf> {
        vec![self.root.clone(), self.inbox()]
    }

    /// 某个分类的文件夹名（空值或缺键都回退默认）。
    pub fn output_name(&self, category: Category) -> &str {
        match self.output_names.get(&category) {
            Some(name) if !name.is_empty() => name.as_str(),
            _ => default_output_dir_name(category),
        }
    }

    /// 某个分类的目标文件夹（只计算，不创建）。
    pub fn output_dir(&self, category: Category) -> PathBuf {
        self.root.join(self.output_name(category))
    }

    /// 去重后的输出文件夹。
    ///
    /// 人可以把两个分类指到同一个名字，这时只该扫一次；顺序按 `Category::ORDER`。
    pub fn output_dirs(&self) -> Vec<PathBuf> {
        let mut seen: Vec<String> = Vec::new();
        let mut dirs: Vec<PathBuf> = Vec::new();
        for category in Category::ORDER {
            let name = self.output_name(category).to_string();
            if !seen.contains(&name) {
                seen.push(name.clone());
                dirs.push(self.root.join(name));
            }
        }
        dirs
    }

    /// 每个分类各自的目标文件夹（即使两个分类共用一个名字也各自一项）。
    pub fn output_dirs_by_category(&self) -> BTreeMap<Category, PathBuf> {
        Category::ORDER
            .into_iter()
            .map(|category| (category, self.output_dir(category)))
            .collect()
    }
}

/// 一次扫描的快照：工作目录的形状 + 当时磁盘上的分组。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScanResult {
    pub layout: WorkLayout,
    /// 可搬运的素材（工作目录 + 待分类）。
    pub candidates: BTreeMap<String, StemGroup>,
    /// 输出文件夹里已就位的素材。
    pub placed: BTreeMap<String, StemGroup>,
    pub csv_candidates: Vec<PathBuf>,
}

impl ScanResult {
    pub fn work_root(&self) -> &Path {
        &self.layout.root
    }

    pub fn inbox(&self) -> PathBuf {
        self.layout.inbox()
    }

    pub fn candidate_file_count(&self) -> usize {
        self.candidates.values().map(|group| group.files.len()).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::domain::Category;
    use crate::planner::PlanOptions;
    use crate::scanner;
    use crate::workflow;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    /// 建在系统临时目录下的确定性临时目录：模块名 + pid + 原子计数器，结束清理。
    fn test_temp_dir(tag: &str) -> PathBuf {
        let pid = std::process::id();
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("siungo_layout_{tag}_{pid}_{n}"));
        fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    fn clean_up(dir: &Path) {
        let _ = fs::remove_dir_all(dir);
    }

    fn write_files(base: &Path, names: &[&str]) {
        fs::create_dir_all(base).expect("创建素材目录");
        for name in names {
            fs::write(base.join(name), b"data").expect("写素材文件");
        }
    }

    fn write_list(job: &Path, rows: &[(&str, &str)]) {
        let mut lines = vec!["文件名,状态,留言,拍摄时间".to_string()];
        for (name, status) in rows {
            lines.push(format!("{name},{status},,"));
        }
        fs::write(job.join("选片清单.csv"), lines.join("\n")).expect("写选片清单");
    }

    /// 对应 tests/test_layout.py::test_paths_are_derived_from_the_root
    #[test]
    fn test_paths_are_derived_from_the_root() {
        let root = test_temp_dir("root");
        let layout = WorkLayout::new(&root);

        assert_eq!(layout.root, root);
        assert_eq!(layout.inbox(), root.join(INBOX_DIR_NAME));
        assert_eq!(layout.media_dirs(), vec![root.clone(), layout.inbox()]);
        assert_eq!(layout.output_dir(Category::Retouch), root.join("精修"));
        clean_up(&root);
    }

    /// 对应 tests/test_layout.py::test_layout_is_pure_and_touches_nothing
    #[test]
    fn test_layout_is_pure_and_touches_nothing() {
        let root = test_temp_dir("ghost");
        let ghost = root.join("并不存在");

        let layout = WorkLayout::new(&ghost);

        assert_eq!(layout.output_dir(Category::Keep), ghost.join("保留"));
        assert_eq!(layout.output_dirs().len(), 4);
        assert!(!ghost.exists());
        clean_up(&root);
    }

    /// 对应 tests/test_layout.py::test_output_name_falls_back_to_defaults
    #[test]
    fn test_output_name_falls_back_to_defaults() {
        let mut names = BTreeMap::new();
        names.insert(Category::Retouch, "01_精修".to_string());
        names.insert(Category::Keep, String::new());
        let layout = WorkLayout::with_names(Path::new("X:/某次拍摄"), names);

        assert_eq!(layout.output_name(Category::Retouch), "01_精修");
        assert_eq!(layout.output_name(Category::Keep), "保留");
        assert_eq!(layout.output_name(Category::Reject), "不保留");
        assert_eq!(
            layout.output_dir(Category::Retouch),
            Path::new("X:/某次拍摄/01_精修")
        );
    }

    /// 对应 tests/test_layout.py::test_output_dirs_dedupes_shared_names
    #[test]
    fn test_output_dirs_dedupes_shared_names() {
        let root = test_temp_dir("dedup");
        let mut names = BTreeMap::new();
        names.insert(Category::Retouch, "挑片".to_string());
        names.insert(Category::Keep, "挑片".to_string());
        names.insert(Category::Reject, "废".to_string());
        names.insert(Category::Video, "视频".to_string());
        let layout = WorkLayout::with_names(&root, names);

        assert_eq!(
            layout.output_dirs(),
            vec![
                root.join("挑片"),
                root.join("废"),
                root.join("视频"),
            ]
        );
        clean_up(&root);
    }

    /// 对应 tests/test_layout.py::test_output_dirs_by_category_covers_every_category
    #[test]
    fn test_output_dirs_by_category_covers_every_category() {
        let root = test_temp_dir("by_cat");
        let layout = WorkLayout::new(&root);

        let by_category = layout.output_dirs_by_category();

        assert_eq!(by_category.len(), 4);
        assert_eq!(by_category[&Category::Retouch], root.join("精修"));
        assert_eq!(by_category[&Category::Video], root.join("视频"));
        clean_up(&root);
    }

    /// 对应 tests/test_layout.py::test_scan_result_derives_the_shape_from_its_layout
    #[test]
    fn test_scan_result_derives_the_shape_from_its_layout() {
        let root = test_temp_dir("result");
        let layout = WorkLayout::new(&root);
        let result = ScanResult {
            layout,
            candidates: BTreeMap::new(),
            placed: BTreeMap::new(),
            csv_candidates: Vec::new(),
        };

        assert_eq!(result.work_root(), root);
        assert_eq!(result.inbox(), root.join(INBOX_DIR_NAME));
        assert_eq!(result.candidate_file_count(), 0);
        clean_up(&root);
    }

    /// 对应 tests/test_layout.py::test_default_names_cover_the_four_categories
    #[test]
    fn test_default_names_cover_the_four_categories() {
        let names: std::collections::BTreeSet<Category> =
            default_output_dir_names().into_keys().collect();
        let expected: std::collections::BTreeSet<Category> =
            Category::ORDER.iter().copied().collect();
        assert_eq!(names, expected);
    }

    /// 对应 tests/test_layout.py::test_csv_listing_does_not_scale_with_the_number_of_media_files
    #[test]
    fn test_csv_listing_does_not_scale_with_the_number_of_media_files() {
        let job = test_temp_dir("csv_list");
        let inbox = job.join(INBOX_DIR_NAME);
        write_files(
            &inbox,
            &[
                "IMG_0000.JPG",
                "IMG_0001.JPG",
                "IMG_0002.JPG",
                "IMG_0003.JPG",
                "IMG_0004.JPG",
            ],
        );
        write_list(&job, &[("A1.JPG", "保留")]);

        let layout = WorkLayout::new(&job);
        let first: Vec<String> = scanner::list_csv_candidates(&layout, None)
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();

        let extra: Vec<String> = (0..20).map(|i| format!("EXTRA_{i:04}.JPG")).collect();
        write_files(&inbox, &extra.iter().map(String::as_str).collect::<Vec<_>>());
        let again: Vec<String> = scanner::list_csv_candidates(&layout, None)
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();

        assert_eq!(first, vec!["选片清单.csv"]);
        assert_eq!(again, first);
        clean_up(&job);
    }

    /// 对应 tests/test_layout.py::test_full_scan_does_stat_every_media_file
    #[test]
    fn test_full_scan_does_stat_every_media_file() {
        let job = test_temp_dir("full_scan");
        let inbox = job.join(INBOX_DIR_NAME);
        write_files(
            &inbox,
            &[
                "IMG_0000.JPG",
                "IMG_0001.JPG",
                "IMG_0002.JPG",
                "IMG_0003.JPG",
                "IMG_0004.JPG",
            ],
        );
        write_list(&job, &[("A1.JPG", "保留")]);

        let result = scanner::scan(&WorkLayout::new(&job)).expect("完整扫描");
        let file_count: usize = result.candidates.values().map(|group| group.files.len()).sum();

        assert!(file_count >= 5);
        clean_up(&job);
    }

    /// 对应 tests/test_layout.py::test_renamed_output_folder_is_used_by_scan_and_plan
    #[test]
    fn test_renamed_output_folder_is_used_by_scan_and_plan() {
        let job = test_temp_dir("rename_plan");
        write_files(&job.join(INBOX_DIR_NAME), &["A1.JPG"]);
        write_list(&job, &[("A1.JPG", "精修")]);

        let mut config = AppConfig::default();
        config
            .output_dir_names
            .insert(Category::Retouch, "Retouch".to_string());

        let layout = config.layout_for(&job);
        let result = scanner::scan(&layout).expect("扫描");
        assert_eq!(
            result.layout.output_dir(Category::Retouch),
            job.join("Retouch")
        );

        let task = workflow::prepare(&result, None, None, None).expect("准备清单");
        let plan = workflow::plan_for(&task, PlanOptions::default()).expect("生成计划");

        let targets: Vec<PathBuf> = plan.actions.iter().map(|action| action.target.clone()).collect();
        assert_eq!(targets, vec![job.join("Retouch").join("A1.JPG")]);
        clean_up(&job);
    }

    /// 对应 tests/test_layout.py::test_files_in_a_renamed_output_folder_are_placed_not_candidates
    #[test]
    fn test_files_in_a_renamed_output_folder_are_placed_not_candidates() {
        let job = test_temp_dir("placed");
        write_files(&job.join("Retouch"), &["A1.JPG"]);
        write_list(&job, &[("A1.JPG", "精修")]);

        let mut config = AppConfig::default();
        config
            .output_dir_names
            .insert(Category::Retouch, "Retouch".to_string());

        let result = scanner::scan(&config.layout_for(&job)).expect("扫描");

        assert!(result.candidates.is_empty());
        let mut placed: Vec<&String> = result.placed.keys().collect();
        placed.sort();
        assert_eq!(placed, vec!["A1"]);
        clean_up(&job);
    }
}