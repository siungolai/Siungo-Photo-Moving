//! 整理报告：把「做了什么、没做什么、为什么」写成 CSV 与摘要。
//!
//! 逐模块对齐 Python `reporter.py`。报告只追加在本次操作范围内，不覆盖已有报告。

use crate::clock::now_compact_stamp;
use crate::domain::{path_name, ExecutionResult, MovePlan, MoveRecord};
use crate::paths::{as_long_path, path_exists};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

/// 报告文件名前缀：既是命名约定，也是「这是报告不是选片清单」的判定依据。
pub const REPORT_FILE_PREFIX: &str = "整理报告_";

pub const REPORT_FILE_SUFFIX: &str = ".csv";

/// 报告表头。列与列之间的含义见 CONTEXT.md 的「整理报告」。
pub const REPORT_HEADER: [&str; 8] = [
    "序号",
    "文件主干",
    "分类",
    "原文件名",
    "原路径",
    "目标路径",
    "结果",
    "说明",
];

/// 报告默认落在工作根目录，文件名带时间戳；已有同名报告时加序号避免覆盖。
pub fn default_report_path(work_root: &Path) -> PathBuf {
    default_report_path_for(work_root, &now_compact_stamp())
}

/// 与 [`default_report_path`] 同逻辑，时间戳由调用方给定（便于测试与复现）。
pub fn default_report_path_for(work_root: &Path, stamp: &str) -> PathBuf {
    let mut target = work_root.join(format!("{REPORT_FILE_PREFIX}{stamp}{REPORT_FILE_SUFFIX}"));
    let mut counter = 2usize;
    while path_exists(&target) {
        target = work_root.join(format!(
            "{REPORT_FILE_PREFIX}{stamp}_{counter}{REPORT_FILE_SUFFIX}"
        ));
        counter += 1;
    }
    target
}

/// 是不是本程序生成的整理报告（扫描选片清单时要跳过这类文件）。
pub fn is_report_file(path: &Path) -> bool {
    let name = path_name(path);
    name.starts_with(REPORT_FILE_PREFIX) && name.to_lowercase().ends_with(REPORT_FILE_SUFFIX)
}

/// 报告内容（不含表头）：先列计划里的搬运（含「未执行」状态），再列提示项。
pub fn build_rows(plan: &MovePlan, result: Option<&ExecutionResult>) -> Vec<Vec<String>> {
    let mut records: BTreeMap<&Path, &MoveRecord> = BTreeMap::new();
    if let Some(result) = result {
        for record in result.all_records() {
            records.insert(record.source.as_path(), record);
        }
    }

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut index = 0usize;

    for action in &plan.actions {
        index += 1;
        let record = records.get(action.source.as_path());
        rows.push(vec![
            index.to_string(),
            action.stem.clone(),
            action.category.value().to_string(),
            path_name(&action.source),
            action.source.display().to_string(),
            action.target.display().to_string(),
            record
                .map(|item| item.outcome.value().to_string())
                .unwrap_or_else(|| "未执行".to_string()),
            record.map(|item| item.detail.clone()).unwrap_or_default(),
        ]);
    }

    for issue in &plan.issues {
        index += 1;
        rows.push(vec![
            index.to_string(),
            issue.stem.clone(),
            String::new(),
            issue.path.as_deref().map(path_name).unwrap_or_default(),
            issue
                .path
                .as_deref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
            String::new(),
            issue.outcome.value().to_string(),
            issue.detail.clone(),
        ]);
    }

    rows
}

/// 写出整理报告（UTF-8 带 BOM + CRLF），返回实际写出的路径。
///
/// 先写后返回：界面上的「已生成报告」链接始终对应一个真的写出来的文件。
pub fn write_report(
    plan: &MovePlan,
    result: Option<&ExecutionResult>,
    path: Option<&Path>,
) -> io::Result<PathBuf> {
    let target = path
        .map(Path::to_path_buf)
        .unwrap_or_else(|| default_report_path(&plan.work_root));
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(as_long_path(parent))?;
        }
    }
    let long_target = as_long_path(&target);
    let file = File::create(&long_target)?;
    let mut buffered = BufWriter::new(file);
    // UTF-8 BOM：Excel 打开中文不乱码。
    buffered.write_all(&[0xEF, 0xBB, 0xBF])?;
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::CRLF)
        .from_writer(buffered);
    writer
        .write_record(REPORT_HEADER)
        .map_err(csv_to_io)?;
    for row in build_rows(plan, result) {
        writer.write_record(&row).map_err(csv_to_io)?;
    }
    writer.flush()?;
    Ok(target)
}

fn csv_to_io(exc: csv::Error) -> io::Error {
    io::Error::other(exc)
}

/// 报告顶部的摘要文字（给界面与复制到剪贴板用）。
pub fn summary_lines(plan: &MovePlan, result: Option<&ExecutionResult>) -> Vec<String> {
    let mut lines = vec![
        format!("选片清单：{}", path_name(&plan.list_path)),
        format!("工作目录：{}", plan.work_root.display()),
    ];
    match result {
        Some(result) => {
            let mut line = format!(
                "执行结果：移动 {} 个 / 跳过 {} 个 / 失败 {} 个",
                result.moved_count(),
                result.skipped.len(),
                result.failed_count()
            );
            if result.cancelled {
                line.push_str("（已取消）");
            }
            lines.push(line);
        }
        None => lines.push(format!("待搬运：{} 个文件", plan.total_files())),
    }

    let counts = plan.counts_by_category();
    if !counts.is_empty() {
        lines.push(String::new());
        for (category, (groups, files)) in &counts {
            lines.push(format!("  {}：{groups} 群 / {files} 个文件", category.value()));
        }
    } else {
        lines.push("  （没有需要搬运的文件）".to_string());
    }

    let buckets = plan.issues_by_outcome();
    if !buckets.is_empty() {
        lines.push(String::new());
        lines.push("需要你留意：".to_string());
        let mut sorted = buckets;
        sorted.sort_by_key(|(outcome, _)| outcome.order());
        for (outcome, issues) in sorted {
            lines.push(format!("  {}：{} 条", outcome.value(), issues.len()));
        }
    }

    lines
}

/// 需留意项的逐条说明；分类顺序由 `Outcome::ORDER` 决定，不按显示串排（与 `summary_lines` 同序）。
pub fn issues_detail_lines(plan: &MovePlan) -> Vec<String> {
    let mut buckets = plan.issues_by_outcome();
    buckets.sort_by_key(|(outcome, _)| outcome.order());
    let mut lines = Vec::new();
    for (_outcome, issues) in buckets {
        for issue in issues {
            let where_part = match &issue.path {
                Some(path) => format!(" @ {}", path.display()),
                None => String::new(),
            };
            let source = match issue.line_no {
                Some(line_no) if line_no > 0 => format!("[第{line_no}行] "),
                _ => String::new(),
            };
            lines.push(format!(
                "{}｜{}{}｜{}{}",
                issue.outcome.value(),
                issue.stem,
                where_part,
                source,
                issue.detail
            ));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{path_name, Category, MovePlan, Outcome};
    use crate::executor::execute;
    use crate::layout::{INBOX_DIR_NAME, WorkLayout};
    use crate::paths::path_exists;
    use crate::planner::PlanOptions;
    use crate::scanner;
    use crate::workflow;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// 临时工作根目录：进程 id + 原子计数器保证并行不撞名，Drop 时清理。
    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new(tag: &str) -> Self {
            let pid = std::process::id();
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!("siungo_reporter_{tag}_{pid}_{n}"));
            fs::create_dir_all(&path).unwrap();
            TempRoot(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// 造素材 + 清单，扫描解析后出计划（对应 Python `_plan` 夹具）。
    fn plan_for_files(root: &Path, rows: &[(&str, &str)], files: &[&str]) -> MovePlan {
        let inbox = root.join(INBOX_DIR_NAME);
        fs::create_dir_all(&inbox).unwrap();
        for name in files {
            fs::write(inbox.join(name), b"data").unwrap();
        }
        let mut lines = vec!["文件名,状态,留言,拍摄时间".to_string()];
        for (name, status) in rows {
            lines.push(format!("{name},{status},,"));
        }
        let list = root.join("选片清单.csv");
        fs::write(&list, lines.join("\n") + "\n").unwrap();

        let scan = scanner::scan(&WorkLayout::new(root)).unwrap();
        let task = workflow::prepare(&scan, Some(&list), None, None).unwrap();
        workflow::plan_for(&task, PlanOptions::default()).unwrap()
    }

    fn read_csv_rows(path: &Path) -> Vec<Vec<String>> {
        let bytes = fs::read(path).unwrap();
        let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
        let mut reader = csv::ReaderBuilder::new()
            .has_headers(false)
            .flexible(true)
            .from_reader(body);
        reader
            .records()
            .map(|record| {
                record
                    .unwrap()
                    .iter()
                    .map(|cell| cell.to_string())
                    .collect()
            })
            .collect()
    }

    // 对应 tests/test_reporter.py::test_default_report_path_lives_in_work_root
    #[test]
    fn test_default_report_path_lives_in_work_root() {
        let root = TempRoot::new("default_path");
        let path = default_report_path(root.path());

        assert_eq!(path.parent(), Some(root.path()));
        let name = path_name(&path);
        assert!(name.starts_with(REPORT_FILE_PREFIX));
        assert!(name.ends_with(REPORT_FILE_SUFFIX));
        let middle = name
            .trim_start_matches(REPORT_FILE_PREFIX)
            .trim_end_matches(REPORT_FILE_SUFFIX);
        assert_eq!(middle.len(), 15);
        assert!(middle[..8].chars().all(|ch| ch.is_ascii_digit()));
        assert!(&middle[8..9] == "_");
        assert!(middle[9..].chars().all(|ch| ch.is_ascii_digit()));
    }

    // 对应 tests/test_reporter.py::test_report_path_does_not_overwrite_a_same_second_report
    #[test]
    fn test_report_path_does_not_overwrite_a_same_second_report() {
        let root = TempRoot::new("no_overwrite");
        let first = default_report_path(root.path());
        fs::write(&first, "先写的那一份").unwrap();

        let second = default_report_path(root.path());

        assert_ne!(second, first);
        assert_eq!(fs::read_to_string(&first).unwrap(), "先写的那一份");
        assert_eq!(second.parent(), Some(root.path()));
    }

    // 对应 tests/test_reporter.py::test_report_path_still_looks_like_a_report
    #[test]
    fn test_report_path_still_looks_like_a_report() {
        let root = TempRoot::new("recognition");
        let first = default_report_path(root.path());
        fs::write(&first, "x").unwrap();

        let second = default_report_path(root.path());

        assert!(is_report_file(&second));
    }

    // 对应 tests/test_reporter.py::test_report_has_header_and_every_row
    #[test]
    fn test_report_has_header_and_every_row() {
        let root = TempRoot::new("header_rows");
        let plan = plan_for_files(
            root.path(),
            &[("A1.JPG", "精修"), ("ZZ.JPG", "保留")],
            &["A1.JPG", "ZZ.JPG"],
        );

        let target = write_report(&plan, None, None).unwrap();

        assert!(path_exists(&target));
        let bytes = fs::read(&target).unwrap();
        assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        let rows = read_csv_rows(&target);
        let header: Vec<String> = REPORT_HEADER.iter().map(|item| item.to_string()).collect();
        assert_eq!(rows[0], header);
        assert_eq!(rows.len(), 1 + plan.actions.len() + plan.issues.len());
    }

    // 对应 tests/test_reporter.py::test_report_marks_unexecuted_and_issues
    #[test]
    fn test_report_marks_unexecuted_and_issues() {
        let root = TempRoot::new("unexecuted");
        let plan = plan_for_files(
            root.path(),
            &[("A1.JPG", "精修"), ("ZZ.JPG", "保留")],
            &["A1.JPG"],
        );

        let rows = build_rows(&plan, None);

        assert!(rows.iter().any(|row| row[6] == "未执行"));
        assert!(rows.iter().any(|row| row[6] == Outcome::Unmatched.value()));
    }

    // 对应 tests/test_reporter.py::test_report_after_execution_shows_moved
    #[test]
    fn test_report_after_execution_shows_moved() {
        let root = TempRoot::new("after_execution");
        let plan = plan_for_files(root.path(), &[("A1.JPG", "精修")], &["A1.JPG"]);
        let result = execute(&plan, None, None);

        let rows = build_rows(&plan, Some(&result));

        assert!(rows.iter().any(|row| row[6] == "已移动"));
        assert!(path_exists(root.path().join("精修").join("A1.JPG")));
    }

    // 对应 tests/test_reporter.py::test_custom_report_path
    #[test]
    fn test_custom_report_path() {
        let root = TempRoot::new("custom_path");
        let plan = plan_for_files(root.path(), &[("A1.JPG", "保留")], &["A1.JPG"]);
        let target = write_report(
            &plan,
            None,
            Some(&root.path().join("子目录").join("报告.csv")),
        )
        .unwrap();

        assert!(path_exists(&target));
    }

    // 对应 tests/test_reporter.py::test_summary_lines_mention_categories
    #[test]
    fn test_summary_lines_mention_categories() {
        let root = TempRoot::new("summary_categories");
        let plan = plan_for_files(
            root.path(),
            &[("A1.JPG", "精修"), ("A2.JPG", "保留")],
            &["A1.JPG", "A2.JPG"],
        );

        let text = summary_lines(&plan, None).join("\n");

        assert!(text.contains("精修：1 群 / 1 个文件"));
        assert!(text.contains("待搬运：2 个文件"));
        assert!(text.contains("选片清单"));
    }

    // 对应 tests/test_reporter.py::test_summary_after_execution
    #[test]
    fn test_summary_after_execution() {
        let root = TempRoot::new("summary_execution");
        let plan = plan_for_files(root.path(), &[("A1.JPG", "精修")], &["A1.JPG"]);
        let result = execute(&plan, None, None);

        let text = summary_lines(&plan, Some(&result)).join("\n");

        assert!(text.contains("执行结果：移动 1 个"));
    }

    // 对应 tests/test_reporter.py::test_issues_detail_lines
    #[test]
    fn test_issues_detail_lines() {
        let root = TempRoot::new("issue_details");
        let plan = plan_for_files(root.path(), &[("ZZ.JPG", "保留")], &[]);

        let lines = issues_detail_lines(&plan);

        assert!(!lines.is_empty());
        assert!(lines.iter().any(|line| line.contains("ZZ")));
    }

    // 对应 tests/test_reporter.py::test_counts_by_category_order
    #[test]
    fn test_counts_by_category_order() {
        let root = TempRoot::new("count_order");
        let plan = plan_for_files(
            root.path(),
            &[("A1.JPG", "精修"), ("A2.JPG", "保留")],
            &["A1.JPG", "A2.JPG"],
        );

        let counts: Vec<Category> = plan
            .counts_by_category()
            .iter()
            .map(|(category, _)| *category)
            .collect();
        assert_eq!(counts, vec![Category::Retouch, Category::Keep]);
    }

    // 对应 tests/test_reporter.py::test_issue_sections_follow_priority_not_wording
    #[test]
    fn test_issue_sections_follow_priority_not_wording() {
        let root = TempRoot::new("priority_order");
        let inbox = root.path().join(INBOX_DIR_NAME);
        fs::create_dir_all(&inbox).unwrap();
        fs::write(inbox.join("A2.JPG"), b"data").unwrap();
        let keep_dir = root.path().join("保留");
        fs::create_dir_all(&keep_dir).unwrap();
        fs::write(keep_dir.join("A2.JPG"), b"data").unwrap();
        fs::write(inbox.join("CLIP.MP4"), b"data").unwrap();
        let list = root.path().join("选片清单.csv");
        fs::write(
            &list,
            "文件名,状态,留言,拍摄时间\nA2.JPG,保留,,\nCLIP.MP4,精修,,\n",
        )
        .unwrap();

        let scan = scanner::scan(&WorkLayout::new(root.path())).unwrap();
        let task = workflow::prepare(&scan, Some(&list), None, None).unwrap();
        let plan = workflow::plan_for(&task, PlanOptions::default()).unwrap();

        let text = summary_lines(&plan, None).join("\n");
        let conflict = text.find(Outcome::Conflict.value()).unwrap();
        let noted = text.find(Outcome::Noted.value()).unwrap();

        // 按文案排会把「提示」放前面；按优先级排是「目标同名，跳过」在前。
        assert!(Outcome::Noted.value() < Outcome::Conflict.value());
        assert!(conflict < noted);
    }

}