//! 执行：真的把文件搬走。单个文件失败不中断，随时可取消。
//!
//! 逐模块对齐 Python `executor.py`。

use crate::clock::now_stamp;
use crate::domain::{ExecutionResult, MoveAction, MovePlan, MoveRecord, Outcome};
use crate::paths::{as_long_path, ensure_parent_dir, path_exists};
use std::fs;
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// 取消令牌：调用方置位，执行在下一个文件前停下。
pub trait Cancel {
    fn is_cancelled(&self) -> bool;
}

/// 线程安全的取消开关（对应 Python 的 `threading.Event`）。
#[derive(Debug, Clone, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn new() -> Self {
        CancelFlag(Arc::new(AtomicBool::new(false)))
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

impl Cancel for CancelFlag {
    fn is_cancelled(&self) -> bool {
        CancelFlag::is_cancelled(self)
    }
}

/// 进度回调：`(已处理序号, 总数, 刚完成的这条记录)`。
pub type ProgressHandler<'a> = dyn FnMut(usize, usize, &MoveRecord) + 'a;

/// 按计划搬运。`cancel` 置位后在下一个文件前停下。
pub fn execute(
    plan: &MovePlan,
    cancel: Option<&dyn Cancel>,
    mut on_progress: Option<&mut ProgressHandler<'_>>,
) -> ExecutionResult {
    let mut result = ExecutionResult {
        started_at: now_stamp(),
        ..ExecutionResult::default()
    };
    let total = plan.actions.len();
    log::info!("开始执行：共 {total} 个文件");

    for (zero_based, action) in plan.actions.iter().enumerate() {
        let index = zero_based + 1;
        if cancel.is_some_and(Cancel::is_cancelled) {
            result.cancelled = true;
            log::info!("已取消：剩余 {} 个文件未处理", total - index + 1);
            break;
        }

        let record = move_one(action);
        match record.outcome {
            Outcome::Moved => result.moved.push(record.clone()),
            Outcome::Failed => {
                log::warn!("搬运失败 {}：{}", action.source.display(), record.detail);
                result.failed.push(record.clone());
            }
            _ => {
                log::info!("跳过 {}：{}", action.source.display(), record.detail);
                result.skipped.push(record.clone());
            }
        }

        if let Some(callback) = on_progress.as_deref_mut() {
            callback(index, total, &record);
        }
    }

    result.finished_at = now_stamp();
    log::info!(
        "执行结束：移动 {} / 跳过 {} / 失败 {}{}",
        result.moved_count(),
        result.skipped.len(),
        result.failed_count(),
        if result.cancelled { "（已取消）" } else { "" }
    );
    result
}

fn move_one(action: &MoveAction) -> MoveRecord {
    let record = |outcome: Outcome, detail: String| MoveRecord {
        stem: action.stem.clone(),
        category: action.category,
        source: action.source.clone(),
        target: action.target.clone(),
        outcome,
        detail,
    };
    // 建目录、判断存在、真正搬运必须用同一套长路径口径，
    // 否则超长路径下会出现「能搬却因为建不了目录而失败」。
    if let Err(exc) = ensure_parent_dir(&action.target) {
        let parent = action
            .target
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        return record(
            Outcome::Failed,
            format!("创建目标目录失败（{parent}）：OSError: {exc}"),
        );
    }
    if path_exists(&action.target) {
        return record(Outcome::Conflict, "目标已存在同名文件，跳过".to_string());
    }
    match move_file(&as_long_path(&action.source), &as_long_path(&action.target)) {
        Ok(()) => record(Outcome::Moved, String::new()),
        // 权限 / 占用 / 磁盘满 / 路径过长都只影响这一个文件
        Err(exc) => record(
            Outcome::Failed,
            format!("移动文件失败（→ {}）：OSError: {exc}", action.target.display()),
        ),
    }
}

/// 把 `source` 搬到 `target`：先 rename，不可用时退回「复制 + 删除源文件」（与 `shutil.move` 同口径）。
fn move_file(source: &str, target: &str) -> io::Result<()> {
    match fs::rename(source, target) {
        Ok(()) => Ok(()),
        Err(rename_error) => {
            // 目标已存在同名文件时不能借复制覆盖它（Windows 上 rename 本就会失败）。
            if fs::symlink_metadata(target).is_ok() {
                return Err(rename_error);
            }
            fs::copy(source, target)?;
            fs::remove_file(source)?;
            Ok(())
        }
    }
}

/// 人读的体积：`512 B` / `2.0 KB` / `5.0 MB`。
pub fn human_size(num_bytes: u64) -> String {
    let mut size = num_bytes as f64;
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if size < 1024.0 || unit == "TB" {
            return if unit == "B" {
                format!("{size:.0} {unit}")
            } else {
                format!("{size:.1} {unit}")
            };
        }
        size /= 1024.0;
    }
    format!("{size:.1} TB")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{path_name, Category, MoveAction, MovePlan, Outcome};
    use crate::layout::INBOX_DIR_NAME;
    use crate::paths::{path_exists, path_is_dir};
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
            let path = std::env::temp_dir().join(format!("siungo_executor_{tag}_{pid}_{n}"));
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

    fn write_file(path: &Path, content: &[u8]) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn make_plan(root: &Path, actions: Vec<MoveAction>) -> MovePlan {
        MovePlan {
            work_root: root.to_path_buf(),
            list_path: root.join("清单.csv"),
            actions,
            issues: Vec::new(),
        }
    }

    fn make_action(stem: &str, source: &Path, target: &Path, category: Category) -> MoveAction {
        MoveAction {
            stem: stem.to_string(),
            category,
            source: source.to_path_buf(),
            target: target.to_path_buf(),
            size: 0,
        }
    }

    // 对应 tests/test_executor.py::test_execute_moves_files
    #[test]
    fn test_execute_moves_files() {
        let root = TempRoot::new("move");
        let inbox = root.inbox();
        let first = inbox.join("A1.JPG");
        let second = inbox.join("A1.ARW");
        write_file(&first, b"data");
        write_file(&second, b"data");
        let target_dir = root.path().join("保留");
        let plan = make_plan(
            root.path(),
            vec![
                make_action("A1", &first, &target_dir.join("A1.JPG"), Category::Keep),
                make_action("A1", &second, &target_dir.join("A1.ARW"), Category::Keep),
            ],
        );

        let result = execute(&plan, None, None);

        assert_eq!(result.moved_count(), 2);
        assert_eq!(result.failed_count(), 0);
        assert!(path_exists(target_dir.join("A1.JPG")));
        assert!(path_exists(target_dir.join("A1.ARW")));
        assert!(!path_exists(first));
    }

    // 对应 tests/test_executor.py::test_target_folder_is_created
    #[test]
    fn test_target_folder_is_created() {
        let root = TempRoot::new("create_dir");
        let source = root.inbox().join("A1.JPG");
        write_file(&source, b"data");
        let target_dir = root.path().join("精修");
        assert!(!path_exists(&target_dir));

        execute(
            &make_plan(
                root.path(),
                vec![make_action("A1", &source, &target_dir.join("A1.JPG"), Category::Retouch)],
            ),
            None,
            None,
        );

        assert!(path_is_dir(&target_dir));
    }

    // 对应 tests/test_executor.py::test_existing_target_is_skipped_not_overwritten
    #[test]
    fn test_existing_target_is_skipped_not_overwritten() {
        let root = TempRoot::new("skip_existing");
        let source = root.inbox().join("A1.JPG");
        write_file(&source, b"data");
        let target_dir = root.path().join("保留");
        let occupied = target_dir.join("A1.JPG");
        write_file(&occupied, b"existing");

        let result = execute(
            &make_plan(
                root.path(),
                vec![make_action("A1", &source, &occupied, Category::Keep)],
            ),
            None,
            None,
        );

        assert_eq!(result.moved_count(), 0);
        assert_eq!(result.skipped.len(), 1);
        assert_eq!(result.skipped[0].outcome, Outcome::Conflict);
        assert_eq!(fs::read(&occupied).unwrap(), b"existing");
        assert!(path_exists(&source));
    }

    // 对应 tests/test_executor.py::test_single_failure_does_not_stop_the_rest
    #[test]
    fn test_single_failure_does_not_stop_the_rest() {
        let root = TempRoot::new("flaky");
        let first = root.inbox().join("A1.JPG");
        let second = root.inbox().join("A2.JPG");
        write_file(&first, b"data");
        write_file(&second, b"data");
        // 占用一条路径作为普通文件，第一条的目标目录因此建不出来，必然失败。
        let block_file = root.path().join("blockfile");
        write_file(&block_file, b"x");

        let plan = make_plan(
            root.path(),
            vec![
                make_action(
                    "A1",
                    &first,
                    &block_file.join("A1.JPG"),
                    Category::Keep,
                ),
                make_action(
                    "A2",
                    &second,
                    &root.path().join("保留").join("A2.JPG"),
                    Category::Keep,
                ),
            ],
        );

        let result = execute(&plan, None, None);

        assert_eq!(result.failed_count(), 1);
        assert_eq!(result.moved_count(), 1);
        assert!(!result.failed[0].detail.is_empty());
        assert!(path_exists(root.path().join("保留").join("A2.JPG")));
        assert!(path_exists(&first));
    }

    /// issue #96：建目录失败时 detail 必须带失败阶段与目标父目录，不再只有 `OSError: {exc}`。
    #[test]
    fn test_failed_detail_dir_creation_includes_stage_and_parent() {
        let root = TempRoot::new("dir_fail");
        let source = root.inbox().join("A1.JPG");
        write_file(&source, b"data");
        // 占用一条路径作为普通文件，其下子目录因此建不出来，必然失败。
        let block_file = root.path().join("blockfile");
        write_file(&block_file, b"x");
        let target = block_file.join("A1.JPG");

        let result = execute(
            &make_plan(
                root.path(),
                vec![make_action("A1", &source, &target, Category::Keep)],
            ),
            None,
            None,
        );

        assert_eq!(result.failed_count(), 1);
        let detail = &result.failed[0].detail;
        assert!(detail.contains("创建目标目录失败"), "detail: {detail}");
        assert!(
            detail.contains(&block_file.display().to_string()),
            "detail: {detail}"
        );
        assert!(detail.contains("OSError:"), "detail: {detail}");
        assert!(path_exists(&source));
    }

    /// issue #96：移动文件失败时 detail 必须带失败阶段与目标路径，不再只有 `OSError: {exc}`。
    /// 用「源文件不存在」触发 rename / copy 均失败的可控路径，不依赖真实 ACL 或文件占用。
    #[test]
    fn test_failed_detail_move_includes_stage_and_target() {
        let root = TempRoot::new("move_fail");
        let missing_source = root.inbox().join("A1.JPG");
        let target_dir = root.path().join("保留");
        let target = target_dir.join("A1.JPG");

        let result = execute(
            &make_plan(
                root.path(),
                vec![make_action("A1", &missing_source, &target, Category::Keep)],
            ),
            None,
            None,
        );

        assert_eq!(result.failed_count(), 1);
        let detail = &result.failed[0].detail;
        assert!(detail.contains("移动文件失败"), "detail: {detail}");
        assert!(
            detail.contains(&target.display().to_string()),
            "detail: {detail}"
        );
        assert!(detail.contains("OSError:"), "detail: {detail}");
    }

    // 对应 tests/test_executor.py::test_cancel_stops_remaining_files
    #[test]
    fn test_cancel_stops_remaining_files() {
        let root = TempRoot::new("cancel");
        let paths: Vec<PathBuf> = ["A1.JPG", "A2.JPG", "A3.JPG"]
            .iter()
            .map(|name| root.inbox().join(name))
            .collect();
        for path in &paths {
            write_file(path, b"data");
        }
        let target_dir = root.path().join("保留");
        let plan = make_plan(
            root.path(),
            paths
                .iter()
                .map(|path| {
                    make_action(
                        path.file_stem().and_then(|n| n.to_str()).unwrap_or_default(),
                        path,
                        &target_dir.join(path_name(path)),
                        Category::Keep,
                    )
                })
                .collect(),
        );

        let cancel = CancelFlag::new();
        let mut seen: Vec<usize> = Vec::new();
        let result = execute(
            &plan,
            Some(&cancel),
            Some(&mut |index, _total, _record| {
                seen.push(index);
                if index == 1 {
                    cancel.cancel();
                }
            }),
        );

        assert!(result.cancelled);
        assert_eq!(result.moved_count(), 1);
        assert_eq!(seen, vec![1]);
        assert!(!path_exists(target_dir.join("A2.JPG")));
    }

    // 对应 tests/test_executor.py::test_progress_reports_index_and_total
    #[test]
    fn test_progress_reports_index_and_total() {
        let root = TempRoot::new("progress");
        let paths: Vec<PathBuf> = ["A1.JPG", "A2.JPG"]
            .iter()
            .map(|name| root.inbox().join(name))
            .collect();
        for path in &paths {
            write_file(path, b"data");
        }
        let target_dir = root.path().join("保留");
        let plan = make_plan(
            root.path(),
            paths
                .iter()
                .map(|path| {
                    make_action(
                        path.file_stem().and_then(|n| n.to_str()).unwrap_or_default(),
                        path,
                        &target_dir.join(path_name(path)),
                        Category::Keep,
                    )
                })
                .collect(),
        );

        let mut seen: Vec<(usize, usize)> = Vec::new();
        execute(
            &plan,
            None,
            Some(&mut |index, total, _record| seen.push((index, total))),
        );

        assert_eq!(seen, vec![(1, 2), (2, 2)]);
    }

    // 对应 tests/test_executor.py::test_execution_result_keeps_timestamps
    #[test]
    fn test_execution_result_keeps_timestamps() {
        let root = TempRoot::new("timestamps");
        let result = execute(&make_plan(root.path(), Vec::new()), None, None);
        assert!(!result.started_at.is_empty());
        assert!(!result.finished_at.is_empty());
    }

    // 对应 tests/test_executor.py::test_human_size
    #[test]
    fn test_human_size() {
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(2048), "2.0 KB");
        assert_eq!(human_size(5 * 1024 * 1024), "5.0 MB");
    }

    // 对应 tests/test_executor.py::test_move_into_a_very_long_target_path
    #[test]
    fn test_move_into_a_very_long_target_path() {
        let root = TempRoot::new("long_target");
        let source = root.inbox().join("A1.JPG");
        write_file(&source, b"data");
        let mut target_dir = root.path().join("deep");
        while target_dir.as_os_str().len() < 240 {
            target_dir = target_dir.join("dddddddddddddddddddddddddddddd");
        }
        let target = target_dir.join("A1.JPG");

        let result = execute(
            &make_plan(
                root.path(),
                vec![make_action("A1", &source, &target, Category::Keep)],
            ),
            None,
            None,
        );

        assert_eq!(result.moved_count(), 1);
        assert_eq!(result.failed_count(), 0);
        assert!(path_exists(&target));
        assert!(!path_exists(&source));
    }
}