//! 流程编排：扫描 → 选清单 → 解析 → 状态映射 → 出计划。
//!
//! 逐模块对齐 Python `workflow.py`。界面只负责把文件/目录选出来，流程判断都在这里。

use crate::csv_reader::{apply_status_mapping, is_probable_list, parse_list, unknown_statuses};
use crate::domain::{path_name, Category, MovePlan, ParsedList};
use crate::errors::SiungoError;
use crate::layout::ScanResult;
use crate::planner::{build_plan, PlanOptions};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 一次准备完成的整理任务：扫描快照 + 解析后的清单。
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub scan: ScanResult,
    pub parsed: ParsedList,
}

impl Task {
    pub fn work_root(&self) -> &Path {
        self.scan.work_root()
    }
}

/// 选片清单的挑选结果（界面若拿不准，可以拿 `options` 让人选）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListChoice {
    /// 选中的清单；没有候选时为 `None`。
    pub path: Option<PathBuf>,
    pub options: Vec<PathBuf>,
    /// 看起来像选片清单的那些（`is_probable_list`）。
    pub probable: Vec<PathBuf>,
    /// 是否已自动确定（不需要人确认）。
    pub decided: bool,
    pub reason: String,
}

/// 决定用哪一份选片清单。
///
/// 只有一份 CSV、或多份里恰好只有一份像样时才自动确定；否则 `decided=false`，
/// 界面弹窗让人选（把 `options` 列出来）。
pub fn choose_list(candidates: &[PathBuf]) -> ListChoice {
    let mut options: Vec<PathBuf> = candidates.to_vec();
    options.sort_by_key(|path| path_name(path).to_lowercase());
    if options.is_empty() {
        return ListChoice {
            path: None,
            options,
            probable: Vec::new(),
            decided: false,
            reason: "没有找到 CSV 文件".to_string(),
        };
    }
    let probable: Vec<PathBuf> = options
        .iter()
        .filter(|path| is_probable_list(path))
        .cloned()
        .collect();
    if options.len() == 1 {
        return ListChoice {
            path: Some(options[0].clone()),
            reason: format!("自动选中唯一一份清单：{}", path_name(&options[0])),
            options,
            probable,
            decided: true,
        };
    }
    if probable.len() == 1 {
        return ListChoice {
            path: Some(probable[0].clone()),
            reason: format!("多份 CSV 中只有 {} 像选片清单，已自动选中", path_name(&probable[0])),
            options,
            probable,
            decided: true,
        };
    }
    ListChoice {
        path: Some(options[0].clone()),
        reason: format!("找到 {} 份 CSV，请确认要用的那一份", options.len()),
        options,
        probable,
        decided: false,
    }
}

/// 从扫描结果里定出选片清单：没有就 `ListNotFound`，拿不准也 `ListNotFound`（带候选）。
pub fn find_list(scan: &ScanResult) -> Result<PathBuf, SiungoError> {
    let choice = choose_list(&scan.csv_candidates);
    if choice.options.is_empty() {
        let searched = vec![
            scan.work_root().display().to_string(),
            scan.inbox().display().to_string(),
        ];
        return Err(SiungoError::ListNotFound {
            searched,
            found: Vec::new(),
        });
    }
    if !choice.decided {
        let listed = if choice.probable.is_empty() {
            choice.options
        } else {
            choice.probable
        };
        let found: Vec<String> = listed
            .iter()
            .map(|path| path.display().to_string())
            .collect();
        return Err(SiungoError::ListNotFound {
            searched: Vec::new(),
            found,
        });
    }
    Ok(choice.path.unwrap_or_default())
}

/// 解析选片清单并把人工指定的状态映射写回去，返回可生成计划的 [`Task`]。
///
/// 清单可来自界面（`list_path`），也可由 [`find_list`] 自己找；状态映射为空表时跳过。
/// `column_overrides` 为人手工指定的列映射（语义列 `name`/`status`/`time`/`remark` → 实际表头名），
/// 没有则按内置同义词自动识别。
pub fn prepare(
    scan: &ScanResult,
    list_path: Option<&Path>,
    status_mapping: Option<&BTreeMap<String, Category>>,
    column_overrides: Option<&BTreeMap<String, String>>,
) -> Result<Task, SiungoError> {
    let chosen = match list_path {
        Some(path) => path.to_path_buf(),
        None => find_list(scan)?,
    };
    let mut parsed = parse_list(&chosen, column_overrides)?;
    if let Some(mapping) = status_mapping {
        if !mapping.is_empty() {
            parsed = apply_status_mapping(&parsed, mapping);
        }
    }
    let unknown = unknown_statuses(&parsed);
    if !unknown.is_empty() {
        return Err(SiungoError::StatusMappingRequired { unknown });
    }
    Ok(Task {
        scan: scan.clone(),
        parsed,
    })
}

/// 生成搬运计划（选项默认都为开时用 `PlanOptions::default()`）。
pub fn plan_for(task: &Task, options: PlanOptions) -> Result<MovePlan, SiungoError> {
    build_plan(&task.scan, &task.parsed, options)
}

#[cfg(test)]
mod tests {
    //! 逐条镜像 `tests/test_workflow.py`；临时目录落在系统临时目录，结束自动清理。

    use super::*;
    use crate::errors::SiungoError;
    use crate::layout::{INBOX_DIR_NAME, ScanResult, WorkLayout};
    use crate::scanner::scan;
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// 合成的工作根目录：根目录 + `待分类/`，析构时整体删除。
    struct TempJob {
        root: PathBuf,
    }

    impl TempJob {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "siungo_workflow_{}_{}_{}",
                std::process::id(),
                serial,
                tag
            ));
            fs::create_dir_all(root.join(INBOX_DIR_NAME)).unwrap();
            Self { root }
        }

        fn root(&self) -> &Path {
            &self.root
        }

        fn write_media(&self, name: &str, folder: Option<&str>) -> PathBuf {
            let base = match folder {
                Some(folder) => self.root.join(folder),
                None => self.root.join(INBOX_DIR_NAME),
            };
            fs::create_dir_all(&base).unwrap();
            let target = base.join(name);
            fs::write(&target, b"data").unwrap();
            target
        }

        fn write_list(&self, rows: &[(&str, &str)], name: &str, folder: Option<&str>) -> PathBuf {
            let base = match folder {
                Some(folder) => self.root.join(folder),
                None => self.root.to_path_buf(),
            };
            fs::create_dir_all(&base).unwrap();
            let mut lines = vec![String::from("文件名,状态,留言,拍摄时间")];
            for (file_name, status) in rows {
                lines.push(format!("{file_name},{status},,"));
            }
            let body = format!("{}\n", lines.join("\n"));
            let mut bytes = Vec::from([0xEF, 0xBB, 0xBF]);
            bytes.extend_from_slice(body.as_bytes());
            let target = base.join(name);
            fs::write(&target, bytes).unwrap();
            target
        }

        fn write_plain_csv(&self, name: &str, body: &str) -> PathBuf {
            let target = self.root.join(name);
            fs::write(&target, body).unwrap();
            target
        }

        fn write_custom_list(&self, rows: &[(&str, &str)], name: &str) -> PathBuf {
            let mut lines = vec![String::from("照片编号,结论")];
            for (file_name, status) in rows {
                lines.push(format!("{file_name},{status}"));
            }
            let body = format!("{}\n", lines.join("\n"));
            let mut bytes = Vec::from([0xEF, 0xBB, 0xBF]);
            bytes.extend_from_slice(body.as_bytes());
            let target = self.root.join(name);
            fs::write(&target, bytes).unwrap();
            target
        }

        fn scanned(&self) -> ScanResult {
            scan(&WorkLayout::new(&self.root)).unwrap()
        }
    }

    impl Drop for TempJob {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn keep_mapping(pairs: &[(&str, Category)]) -> BTreeMap<String, Category> {
        let mut mapping = BTreeMap::new();
        for (raw, category) in pairs {
            mapping.insert((*raw).to_string(), *category);
        }
        mapping
    }

    // 对应 tests/test_workflow.py::test_find_list_when_there_is_exactly_one
    #[test]
    fn test_find_list_when_there_is_exactly_one() {
        let job = TempJob::new("exactly_one");
        let path = job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let found = find_list(&job.scanned()).unwrap();

        assert_eq!(found, path);
    }

    // 对应 tests/test_workflow.py::test_find_list_when_there_is_none
    #[test]
    fn test_find_list_when_there_is_none() {
        let job = TempJob::new("none");
        job.write_media("A1.JPG", None);

        let err = find_list(&job.scanned()).unwrap_err();

        match err {
            SiungoError::ListNotFound { searched, found } => {
                assert!(searched.contains(&job.root().display().to_string()));
                assert!(searched.contains(&job.root().join(INBOX_DIR_NAME).display().to_string()));
                assert!(found.is_empty());
            }
            other => panic!("预期 ListNotFound，得到 {other:?}"),
        }
    }

    // 对应 tests/test_workflow.py::test_find_list_prefers_the_probable_one
    #[test]
    fn test_find_list_prefers_the_probable_one() {
        let job = TempJob::new("probable");
        job.write_list(&[("A1.JPG", "保留")], "清单.csv", None);
        job.write_plain_csv("无关.csv", "a,b\n1,2\n");

        let found = find_list(&job.scanned()).unwrap();

        assert_eq!(path_name(&found), "清单.csv");
    }

    // 对应 tests/test_workflow.py::test_find_list_with_two_probable_raises
    #[test]
    fn test_find_list_with_two_probable_raises() {
        let job = TempJob::new("two_probable");
        job.write_list(&[("A1.JPG", "保留")], "a.csv", None);
        job.write_list(&[("A1.JPG", "保留")], "b.csv", None);

        let err = find_list(&job.scanned()).unwrap_err();

        match err {
            SiungoError::ListNotFound { found, .. } => assert_eq!(found.len(), 2),
            other => panic!("预期 ListNotFound，得到 {other:?}"),
        }
    }

    // 对应 tests/test_workflow.py::test_find_list_in_inbox
    #[test]
    fn test_find_list_in_inbox() {
        let job = TempJob::new("in_inbox");
        let path = job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", Some(INBOX_DIR_NAME));

        let found = find_list(&job.scanned()).unwrap();

        assert_eq!(found, path);
    }

    // 对应 tests/test_workflow.py::test_prepare_rejects_unknown_status
    #[test]
    fn test_prepare_rejects_unknown_status() {
        let job = TempJob::new("unknown_status");
        job.write_media("A1.JPG", None);
        let path = job.write_list(&[("A1.JPG", "待定")], "选片清单.csv", None);

        let err = prepare(&job.scanned(), Some(&path), None, None).unwrap_err();

        match err {
            SiungoError::StatusMappingRequired { unknown } => {
                assert_eq!(unknown, vec!["待定".to_string()]);
            }
            other => panic!("预期 StatusMappingRequired，得到 {other:?}"),
        }
    }

    // 对应 tests/test_workflow.py::test_prepare_autodetects_list
    #[test]
    fn test_prepare_autodetects_list() {
        let job = TempJob::new("autodetect");
        job.write_media("A1.JPG", None);
        let path = job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", Some(INBOX_DIR_NAME));

        let task = prepare(&job.scanned(), None, None, None).unwrap();

        assert_eq!(task.parsed.path, path);
        assert_eq!(task.work_root(), job.root());
        let stems: BTreeSet<String> = task.scan.candidates.keys().cloned().collect();
        assert_eq!(stems, BTreeSet::from(["A1".to_string()]));
    }

    // 对应 tests/test_workflow.py::test_choose_list_with_a_single_candidate
    #[test]
    fn test_choose_list_with_a_single_candidate() {
        let job = TempJob::new("single_candidate");
        let path = job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let choice = choose_list(&job.scanned().csv_candidates);

        assert_eq!(choice.path.as_ref(), Some(&path));
        assert!(choice.decided);
        assert_eq!(choice.options, vec![path]);
    }

    // 对应 tests/test_workflow.py::test_choose_list_when_there_is_none
    #[test]
    fn test_choose_list_when_there_is_none() {
        let job = TempJob::new("choose_none");
        job.write_media("A1.JPG", None);

        let choice = choose_list(&job.scanned().csv_candidates);

        assert!(choice.path.is_none());
        assert!(!choice.decided);
        assert!(choice.options.is_empty());
    }

    // 对应 tests/test_workflow.py::test_choose_list_prefers_the_only_probable_one
    #[test]
    fn test_choose_list_prefers_the_only_probable_one() {
        let job = TempJob::new("only_probable");
        job.write_list(&[("A1.JPG", "保留")], "清单.csv", None);
        job.write_plain_csv("无关.csv", "a,b\n1,2\n");

        let choice = choose_list(&job.scanned().csv_candidates);

        assert_eq!(choice.path.as_ref().map(|p| path_name(p)), Some("清单.csv".to_string()));
        assert!(choice.decided);
    }

    // 对应 tests/test_workflow.py::test_choose_list_asks_the_human_when_two_look_alike
    #[test]
    fn test_choose_list_asks_the_human_when_two_look_alike() {
        let job = TempJob::new("two_look_alike");
        let first = job.write_list(&[("A1.JPG", "保留")], "a.csv", None);
        let second = job.write_list(&[("A1.JPG", "保留")], "b.csv", None);

        let choice = choose_list(&job.scanned().csv_candidates);

        assert!(!choice.decided);
        assert_eq!(choice.probable, vec![first.clone(), second.clone()]);
        assert_eq!(choice.path, Some(first));
        assert!(choice.reason.contains("确认"));
    }

    // 对应 tests/test_workflow.py::test_choose_list_asks_the_human_when_none_looks_like_a_list
    #[test]
    fn test_choose_list_asks_the_human_when_none_looks_like_a_list() {
        let job = TempJob::new("none_like_list");
        job.write_media("A1.JPG", None);
        job.write_plain_csv("a.csv", "a,b\n1,2\n");
        job.write_plain_csv("b.csv", "x,y\n3,4\n");

        let choice = choose_list(&job.scanned().csv_candidates);

        assert!(!choice.decided);
        assert!(choice.probable.is_empty());
        assert_eq!(choice.options.len(), 2);
    }

    // 对应 tests/test_workflow.py::test_prepare_accepts_a_human_made_status_mapping
    #[test]
    fn test_prepare_accepts_a_human_made_status_mapping() {
        let job = TempJob::new("human_mapping");
        job.write_media("A1.JPG", None);
        let path = job.write_list(&[("A1.JPG", "待定")], "选片清单.csv", None);
        let mapping = keep_mapping(&[("待定", Category::Keep)]);

        let task = prepare(&job.scanned(), Some(&path), Some(&mapping), None).unwrap();

        assert_eq!(task.parsed.rows[0].category, Some(Category::Keep));
    }

    // 对应 tests/test_workflow.py::test_prepare_raises_only_for_statuses_left_unmapped
    #[test]
    fn test_prepare_raises_only_for_statuses_left_unmapped() {
        let job = TempJob::new("left_unmapped");
        job.write_media("A1.JPG", None);
        let path = job.write_list(
            &[("A1.JPG", "待定"), ("A2.JPG", "再看看")],
            "选片清单.csv",
            None,
        );
        let mapping = keep_mapping(&[("待定", Category::Keep)]);

        let err = prepare(&job.scanned(), Some(&path), Some(&mapping), None).unwrap_err();

        match err {
            SiungoError::StatusMappingRequired { unknown } => {
                assert_eq!(unknown, vec!["再看看".to_string()]);
            }
            other => panic!("预期 StatusMappingRequired，得到 {other:?}"),
        }
    }

    // 人工列映射：未给映射时报 NeedColumnMapping，给了映射后解析自定义表头清单。
    #[test]
    fn test_prepare_accepts_column_overrides() {
        let job = TempJob::new("column_overrides");
        job.write_media("A1.JPG", None);
        let path = job.write_custom_list(&[("A1.JPG", "保留")], "选片清单.csv");

        let err = prepare(&job.scanned(), Some(&path), None, None).unwrap_err();
        match err {
            SiungoError::NeedColumnMapping { headers, .. } => {
                assert_eq!(headers, vec!["照片编号".to_string(), "结论".to_string()]);
            }
            other => panic!("预期 NeedColumnMapping，得到 {other:?}"),
        }

        let mut overrides = BTreeMap::new();
        overrides.insert("name".to_string(), "照片编号".to_string());
        overrides.insert("status".to_string(), "结论".to_string());
        let task = prepare(&job.scanned(), Some(&path), None, Some(&overrides)).unwrap();
        assert_eq!(task.parsed.rows[0].category, Some(Category::Keep));
    }
}