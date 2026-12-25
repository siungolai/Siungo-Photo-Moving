//! 扫描：把工作目录 + 待分类 两层里的素材归成「同主群」。
//!
//! 逐模块对齐 Python `scanner.py`。「哪些文件夹要看」由 [`WorkLayout`] 说了算；
//! 这里只负责真的去看，并把结果装成一份可传值的 [`ScanResult`]。

use crate::domain::{
    file_suffix_lower, is_media_extension, is_sidecar_extension, is_video_name, normalise_stem,
    path_name, AssetFile, StemGroup, CSV_EXTENSION,
};
use crate::errors::SiungoError;
use crate::layout::{ScanResult, WorkLayout};
use crate::paths::{as_long_path, path_exists, path_is_dir};
use crate::reporter::is_report_file;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 列出一层里的文件（非递归）；目录不存在或不可读时返回空表。
///
/// 走长路径形式：素材目录本身可能就超过 MAX_PATH。返回的仍是常规路径。
pub fn iter_files(folder: &Path) -> Vec<PathBuf> {
    if !path_is_dir(folder) {
        return Vec::new();
    }
    let long = as_long_path(folder);
    let entries = match fs::read_dir(&long) {
        Ok(entries) => entries,
        Err(exc) => {
            log::warn!("无法读取目录 {}：{exc}", folder.display());
            return Vec::new();
        }
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        // 与 Python `DirEntry.is_file()` 一致：跟随符号链接，单条出错只跳过这一条。
        let is_file = fs::metadata(entry.path())
            .map(|meta| meta.is_file())
            .unwrap_or(false);
        if is_file {
            paths.push(folder.join(entry.file_name()));
        }
    }
    paths
}

fn make_asset(path: &Path) -> Option<AssetFile> {
    let meta = match fs::metadata(as_long_path(path)) {
        Ok(meta) => meta,
        Err(exc) => {
            log::warn!("无法读取文件信息 {}：{exc}", path.display());
            return None;
        }
    };
    let name = path_name(path);
    let mtime = match meta.modified() {
        Ok(modified) => match modified.duration_since(UNIX_EPOCH) {
            Ok(duration) => duration.as_secs_f64(),
            Err(exc) => -exc.duration().as_secs_f64(),
        },
        Err(_) => 0.0,
    };
    Some(AssetFile {
        stem: normalise_stem(&name),
        ext: file_suffix_lower(&name),
        is_video: is_video_name(&name),
        mtime,
        size: meta.len(),
        path: path.to_path_buf(),
    })
}

fn sort_group_files(group: &mut StemGroup) {
    group
        .files
        .sort_by_cached_key(|item| path_name(&item.path).to_lowercase());
}

/// 按文件主干分组；侧车文件跟随同主群，其它扩展名直接忽略。返回按主干排序的分组。
pub fn group_files(files: &[PathBuf]) -> BTreeMap<String, StemGroup> {
    let mut groups: BTreeMap<String, StemGroup> = BTreeMap::new();
    let mut sidecars: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();

    for path in files {
        let name = path_name(path);
        let stem = normalise_stem(&name);
        if stem.is_empty() {
            continue;
        }
        let ext = file_suffix_lower(&name);
        if is_media_extension(&ext) {
            if let Some(asset) = make_asset(path) {
                groups.entry(stem.clone()).or_insert_with(|| StemGroup::new(stem)).files.push(asset);
            }
        } else if is_sidecar_extension(&ext) {
            sidecars.entry(stem).or_default().push(path.clone());
        }
    }

    for (stem, paths) in &sidecars {
        // 侧车文件没有对应的素材，留在原地不动。
        let Some(group) = groups.get_mut(stem) else {
            continue;
        };
        for path in paths {
            if let Some(asset) = make_asset(path) {
                group.files.push(asset);
            }
        }
    }

    for group in groups.values_mut() {
        sort_group_files(group);
    }
    groups
}

/// 把 `extra` 并进 `target`；同主干的文件合并后按名字小写重排。
pub fn merge_groups(target: &mut BTreeMap<String, StemGroup>, extra: BTreeMap<String, StemGroup>) {
    for (stem, group) in extra {
        match target.get_mut(&stem) {
            None => {
                target.insert(stem, group);
            }
            Some(existing) => {
                existing.files.extend(group.files);
                sort_group_files(existing);
            }
        }
    }
}

/// 工作根目录必须是一个存在的文件夹；不是就返回 `WorkRoot` 错误。
pub fn check_root(layout: &WorkLayout) -> Result<(), SiungoError> {
    let root = &layout.root;
    if !path_exists(root) {
        return Err(SiungoError::WorkRoot(format!(
            "工作目录不存在：{}",
            root.display()
        )));
    }
    if !path_is_dir(root) {
        return Err(SiungoError::WorkRoot(format!(
            "工作目录不是文件夹：{}",
            root.display()
        )));
    }
    Ok(())
}

/// 列出两层里的选片清单候选（只看文件名，不 stat 素材；整理报告要排除掉）。
pub fn list_csv_candidates(layout: &WorkLayout, files: Option<&[PathBuf]>) -> Vec<PathBuf> {
    let collected: Vec<PathBuf>;
    let files: &[PathBuf] = match files {
        Some(files) => files,
        None => {
            collected = layout
                .media_dirs()
                .iter()
                .flat_map(|folder| iter_files(folder))
                .collect();
            &collected
        }
    };
    let mut found: Vec<PathBuf> = Vec::new();
    for path in files {
        if file_suffix_lower(&path_name(path)) == CSV_EXTENSION
            && !is_report_file(path)
            && !found.contains(path)
        {
            found.push(path.clone());
        }
    }
    found.sort_by_key(|item| path_name(item).to_lowercase());
    found
}

/// 按 `layout` 扫一遍工作目录，返回快照。
///
/// - 候选素材：工作根目录 + `待分类/` 两层里的文件
/// - 已就位素材：各输出文件夹里的文件（只用于判断幂等与重复运行）
/// - 选片清单候选：上述两层里的 `.csv`
pub fn scan(layout: &WorkLayout) -> Result<ScanResult, SiungoError> {
    check_root(layout)?;

    let candidate_files: Vec<PathBuf> = layout
        .media_dirs()
        .iter()
        .flat_map(|folder| iter_files(folder))
        .collect();
    let candidates = group_files(&candidate_files);

    let mut placed: BTreeMap<String, StemGroup> = BTreeMap::new();
    for folder in layout.output_dirs() {
        merge_groups(&mut placed, group_files(&iter_files(&folder)));
    }

    let csv_candidates = list_csv_candidates(layout, Some(&candidate_files));

    log::info!(
        "扫描完成：候选 {} 群 / {} 个文件；已就位 {} 群；清单候选 {} 份",
        candidates.len(),
        candidates
            .values()
            .map(|group| group.files.len())
            .sum::<usize>(),
        placed.len(),
        csv_candidates.len()
    );

    Ok(ScanResult {
        layout: layout.clone(),
        candidates,
        placed,
        csv_candidates,
    })
}

#[cfg(test)]
mod tests {
    //! 逐函数镜像 `tests/test_scanner.py`。

    use super::*;
    use crate::errors::SiungoError;
    use crate::layout::{INBOX_DIR_NAME, WorkLayout};
    use crate::paths::as_long_path;
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!(
                "siungo-scan-{}-{}-{}",
                tag,
                std::process::id(),
                n
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    struct Job {
        root: TempDir,
    }

    impl Job {
        fn new() -> Self {
            let tmp = TempDir::new("job");
            let inbox = tmp.path.join(INBOX_DIR_NAME);
            fs::create_dir_all(&inbox).unwrap();
            Self { root: tmp }
        }

        fn layout(&self) -> WorkLayout {
            WorkLayout::new(&self.root.path)
        }

        /// `folder` 为 `None` = 待分类；`Some("")` = 工作根目录；其余按名字建子文件夹。
        fn base(&self, folder: Option<&str>) -> PathBuf {
            match folder {
                None => self.root.path.join(INBOX_DIR_NAME),
                Some("") => self.root.path.clone(),
                Some(folder) => self.root.path.join(folder),
            }
        }

        fn write_files(&self, names: &[&str], folder: Option<&str>) -> Vec<PathBuf> {
            let base = self.base(folder);
            fs::create_dir_all(&base).unwrap();
            let mut paths = Vec::new();
            for name in names {
                let path = base.join(name);
                fs::write(&path, b"data").unwrap();
                paths.push(path);
            }
            paths
        }

        fn write_sidecar(&self, names: &[&str]) -> Vec<PathBuf> {
            let mut paths = Vec::new();
            for name in names {
                let path = self.root.path.join(name);
                fs::write(&path, b"sidecar").unwrap();
                paths.push(path);
            }
            paths
        }

        fn make_list(
            &self,
            rows: &[Vec<&str>],
            name: &str,
            folder: Option<&str>,
        ) -> PathBuf {
            let base = match folder {
                Some(folder) => self.root.path.join(folder),
                None => self.root.path.clone(),
            };
            fs::create_dir_all(&base).unwrap();
            let header: Vec<&str> = vec!["文件名", "状态", "留言", "拍摄时间"];
            let mut lines = vec![header.join(",")];
            for row in rows {
                lines.push(row.join(","));
            }
            let text = format!("{}\n", lines.join("\n"));
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(text.as_bytes());
            let path = base.join(name);
            fs::write(&path, bytes).unwrap();
            path
        }

        fn candidate_keys(result: &ScanResult) -> BTreeSet<&str> {
            result.candidates.keys().map(String::as_str).collect()
        }

        fn csv_names(result: &ScanResult) -> Vec<String> {
            result
                .csv_candidates
                .iter()
                .map(|path| path_name(path))
                .collect()
        }
    }

    // 对应 tests/test_scanner.py::test_pairs_raw_and_jpg_into_one_group
    #[test]
    fn test_pairs_raw_and_jpg_into_one_group() {
        let job = Job::new();
        job.write_files(
            &["SIU0001.JPG", "SIU0001.ARW", "SIU0002.JPG"],
            None,
        );
        let result = scan(&job.layout()).unwrap();
        assert_eq!(
            Job::candidate_keys(&result),
            BTreeSet::from(["SIU0001", "SIU0002"])
        );
        assert_eq!(result.candidates["SIU0001"].files.len(), 2);
        assert_eq!(result.candidate_file_count(), 3);
    }

    // 对应 tests/test_scanner.py::test_ignores_non_media_files
    #[test]
    fn test_ignores_non_media_files() {
        let job = Job::new();
        job.write_files(&["SIU0001.JPG"], None);
        job.write_sidecar(&[
            "SiungoPhotoMoving.exe",
            "README.md",
            "笔记.txt",
            "config.json",
        ]);
        let result = scan(&job.layout()).unwrap();
        assert_eq!(Job::candidate_keys(&result), BTreeSet::from(["SIU0001"]));
    }

    // 对应 tests/test_scanner.py::test_list_file_is_not_a_candidate
    #[test]
    fn test_list_file_is_not_a_candidate() {
        let job = Job::new();
        job.write_files(&["SIU0001.JPG"], None);
        job.make_list(&[vec!["SIU0001.JPG", "保留"]], "选片清单.csv", None);
        let result = scan(&job.layout()).unwrap();
        assert_eq!(Job::candidate_keys(&result), BTreeSet::from(["SIU0001"]));
        assert_eq!(
            Job::csv_names(&result),
            vec!["选片清单.csv".to_string()]
        );
    }

    // 对应 tests/test_scanner.py::test_sidecar_follows_its_group
    #[test]
    fn test_sidecar_follows_its_group() {
        let job = Job::new();
        job.write_files(&["SIU0001.JPG"], None);
        job.write_sidecar(&["SIU0001.xmp"]);
        let result = scan(&job.layout()).unwrap();
        let names: BTreeSet<String> = result.candidates["SIU0001"]
            .files
            .iter()
            .map(|item| item.name())
            .collect();
        assert_eq!(
            names,
            BTreeSet::from(["SIU0001.JPG".to_string(), "SIU0001.xmp".to_string()])
        );
    }

    // 对应 tests/test_scanner.py::test_orphan_sidecar_is_dropped
    #[test]
    fn test_orphan_sidecar_is_dropped() {
        let job = Job::new();
        job.write_sidecar(&["ORPHAN.xmp"]);
        let result = scan(&job.layout()).unwrap();
        assert!(result.candidates.is_empty());
    }

    // 对应 tests/test_scanner.py::test_output_folders_are_placed_not_candidates
    #[test]
    fn test_output_folders_are_placed_not_candidates() {
        let job = Job::new();
        job.write_files(&["SIU0001.JPG"], Some("精修"));
        job.write_files(&["SIU0002.JPG"], Some("视频"));
        let result = scan(&job.layout()).unwrap();
        assert!(result.candidates.is_empty());
        assert_eq!(
            result.placed.keys().map(String::as_str).collect::<BTreeSet<_>>(),
            BTreeSet::from(["SIU0001", "SIU0002"])
        );
    }

    // 对应 tests/test_scanner.py::test_files_in_root_and_inbox_both_count
    #[test]
    fn test_files_in_root_and_inbox_both_count() {
        let job = Job::new();
        job.write_files(&["A1.JPG"], Some(""));
        job.write_files(&["A2.JPG"], None);
        let result = scan(&job.layout()).unwrap();
        assert_eq!(Job::candidate_keys(&result), BTreeSet::from(["A1", "A2"]));
    }

    // 对应 tests/test_scanner.py::test_csv_candidates_only_from_two_shallow_layers
    #[test]
    fn test_csv_candidates_only_from_two_shallow_layers() {
        let job = Job::new();
        job.make_list(&[vec!["X.JPG", "保留"]], "root.csv", None);
        job.make_list(
            &[vec!["X.JPG", "保留"]],
            "inbox.csv",
            Some(INBOX_DIR_NAME),
        );
        job.write_files(&["deep.csv"], Some("子目录/更深"));
        let result = scan(&job.layout()).unwrap();
        assert_eq!(
            Job::csv_names(&result).into_iter().collect::<BTreeSet<_>>(),
            BTreeSet::from(["root.csv".to_string(), "inbox.csv".to_string()])
        );
    }

    // 对应 tests/test_scanner.py::test_generated_report_is_not_a_list_candidate
    #[test]
    fn test_generated_report_is_not_a_list_candidate() {
        let job = Job::new();
        job.write_files(&["A1.JPG"], None);
        job.make_list(&[vec!["A1.JPG", "保留"]], "选片清单.csv", None);
        let report = job.root.path.join("整理报告_20260922_120000.csv");
        fs::write(
            &report,
            "序号,文件主干,分类,原文件名,原路径,目标路径,结果,说明\n\
             1,A1,保留,A1.JPG,C:\\a,C:\\b\\A1.JPG,已移动,\n",
        )
        .unwrap();
        let result = scan(&job.layout()).unwrap();
        assert_eq!(
            Job::csv_names(&result),
            vec!["选片清单.csv".to_string()]
        );
    }

    // 对应 tests/test_scanner.py::test_missing_work_root_raises
    #[test]
    fn test_missing_work_root_raises() {
        let tmp = TempDir::new("missing-root");
        let layout = WorkLayout::new(tmp.path.join("不存在"));
        match scan(&layout) {
            Err(SiungoError::WorkRoot(_)) => {}
            other => panic!("期望 WorkRoot 错误，得到 {other:?}"),
        }
    }

    // 对应 tests/test_scanner.py::test_group_files_sorts_files_by_name
    #[test]
    fn test_group_files_sorts_files_by_name() {
        let tmp = TempDir::new("group-sort");
        let mut files = Vec::new();
        for name in ["A1.JPG", "A1.ARW", "A1.xmp"] {
            let path = tmp.path.join(name);
            fs::write(&path, b"x").unwrap();
            files.push(path);
        }
        let groups = group_files(&files);
        let names: Vec<String> = groups["A1"]
            .files
            .iter()
            .map(|item| item.name())
            .collect();
        assert_eq!(names, vec!["A1.ARW", "A1.JPG", "A1.xmp"]);
    }

    // 对应 tests/test_scanner.py::test_scan_reads_media_behind_a_very_long_path
    #[test]
    fn test_scan_reads_media_behind_a_very_long_path() {
        let tmp = TempDir::new("long");
        let mut root = tmp.path.join("long");
        while root.to_string_lossy().chars().count() < 240 {
            root = root.join("dddddddddddddddddddddddddddddd");
        }
        let inbox = root.join(INBOX_DIR_NAME);
        fs::create_dir_all(as_long_path(&inbox)).unwrap();
        let target = inbox.join("SIU0001.JPG");
        fs::write(as_long_path(&target), b"x").unwrap();

        let result = scan(&WorkLayout::new(&root)).unwrap();
        assert_eq!(
            Job::candidate_keys(&result),
            BTreeSet::from(["SIU0001"])
        );
        assert_eq!(result.candidate_file_count(), 1);
    }
}