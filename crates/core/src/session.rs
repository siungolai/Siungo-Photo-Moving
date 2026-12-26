//! 任务会话：把扫描、解析、出计划、执行、报告与界面状态串成一台状态机。
//!
//! 逐模块对齐 Python `session.py`。界面（`app.py` / `theme.py`）不在这里，
//! 这里只留状态、状态迁移和「能不能点」的判定（`can_preview` / `can_run` / `can_report`）。
//!
//! 与 Python 的一处有意的结构差异：磁盘动作经 [`Pipeline`] trait 注入
//! （Python 是在测试里 monkeypatch 模块级函数与 `AppConfig.save`），
//! 因此 trait 比 Python 的 `Pipeline` 多一个 `save_config` 方法。

use crate::config::AppConfig;
use crate::domain::{path_name, Category, ExecutionResult, MovePlan};
use crate::errors::SiungoError;
use crate::executor::{execute, Cancel, ProgressHandler};
use crate::layout::{ScanResult, WorkLayout, INBOX_DIR_NAME};
use crate::planner::{build_plan, PlanOptions};
use crate::reporter::write_report;
use crate::scanner::{check_root, list_csv_candidates, scan};
use crate::workflow::{choose_list, prepare, Task};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 开关实际变化、作废旧预览后，状态栏提示重新预览（issue #36）。
pub const STATUS_OPTIONS_CHANGED: &str = "设置已修改，请重新预览";
/// 预览出现未识别状态、等待人工指定归属时的状态栏提示（issue #36）。
pub const STATUS_MAPPING_NEEDED: &str = "需要确认状态含义";
/// 取消「需要确认状态含义」弹窗后的状态栏提示（issue #36）。
pub const STATUS_MAPPING_CANCELLED: &str = "已取消状态确认，请重新预览";

/// 真实磁盘上的流程动作。测试用替身实现它，不依赖本机环境。
pub trait Pipeline {
    fn check_root(&self, layout: &WorkLayout) -> Result<(), SiungoError>;
    fn list_csv(&self, layout: &WorkLayout) -> Vec<PathBuf>;
    fn scan(&self, layout: &WorkLayout) -> Result<ScanResult, SiungoError>;
    fn prepare(
        &self,
        scan_result: &ScanResult,
        list_path: &Path,
        status_mapping: &BTreeMap<String, Category>,
        column_overrides: &BTreeMap<String, String>,
    ) -> Result<Task, SiungoError>;
    fn plan(&self, task: &Task, options: PlanOptions) -> Result<MovePlan, SiungoError>;
    fn execute(
        &self,
        plan: &MovePlan,
        cancel: Option<&dyn Cancel>,
        on_progress: Option<&mut ProgressHandler<'_>>,
    ) -> ExecutionResult;
    fn write_report(
        &self,
        plan: &MovePlan,
        result: Option<&ExecutionResult>,
        path: Option<&Path>,
    ) -> Result<PathBuf, SiungoError>;
    /// 保存设置。真实实现写 `%APPDATA%`；测试替身可以是空操作。
    fn save_config(&self, settings: &AppConfig);
}

/// 默认实现：各步骤直接委托给对应模块（与 Python `workflow` 的模块级函数一一对应）。
#[derive(Debug, Clone, Copy, Default)]
pub struct RealPipeline;

impl Pipeline for RealPipeline {
    fn check_root(&self, layout: &WorkLayout) -> Result<(), SiungoError> {
        check_root(layout)
    }

    fn list_csv(&self, layout: &WorkLayout) -> Vec<PathBuf> {
        list_csv_candidates(layout, None)
    }

    fn scan(&self, layout: &WorkLayout) -> Result<ScanResult, SiungoError> {
        scan(layout)
    }

    fn prepare(
        &self,
        scan_result: &ScanResult,
        list_path: &Path,
        status_mapping: &BTreeMap<String, Category>,
        column_overrides: &BTreeMap<String, String>,
    ) -> Result<Task, SiungoError> {
        prepare(
            scan_result,
            Some(list_path),
            Some(status_mapping),
            Some(column_overrides),
        )
    }

    fn plan(&self, task: &Task, options: PlanOptions) -> Result<MovePlan, SiungoError> {
        build_plan(&task.scan, &task.parsed, options)
    }

    fn execute(
        &self,
        plan: &MovePlan,
        cancel: Option<&dyn Cancel>,
        on_progress: Option<&mut ProgressHandler<'_>>,
    ) -> ExecutionResult {
        execute(plan, cancel, on_progress)
    }

    fn write_report(
        &self,
        plan: &MovePlan,
        result: Option<&ExecutionResult>,
        path: Option<&Path>,
    ) -> Result<PathBuf, SiungoError> {
        write_report(plan, result, path).map_err(|exc| SiungoError::Other(exc.to_string()))
    }

    fn save_config(&self, settings: &AppConfig) {
        settings.save(None);
    }
}

/// 界面/调用方需要的只读快照（与 Python `Snapshot` 同字段）。
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    pub work_root: Option<PathBuf>,
    pub list_path: Option<PathBuf>,
    pub list_options: Vec<PathBuf>,
    pub status: String,
    pub plan: Option<MovePlan>,
    pub result: Option<ExecutionResult>,
    pub status_mapping: BTreeMap<String, Category>,
    /// 人工列映射（语义列 → 实际表头名），与当前清单/工作目录绑定。
    pub column_overrides: BTreeMap<String, String>,
    pub report_path: Option<PathBuf>,
    pub report_error: String,
    pub plan_spent: bool,
}

impl Snapshot {
    /// 下拉框里显示的清单名（文件文件名）；一份都没有时给占位提示。
    pub fn list_names(&self) -> Vec<String> {
        if self.list_options.is_empty() {
            return vec!["（没找到 CSV）".to_string()];
        }
        self.list_options
            .iter()
            .map(|path| path_name(path))
            .collect()
    }

    pub fn can_preview(&self) -> bool {
        self.work_root.is_some() && self.list_path.is_some()
    }

    /// 有可执行的计划、还没执行过。
    pub fn can_run(&self) -> bool {
        !self.plan_spent && self.plan.as_ref().is_some_and(|plan| !plan.actions.is_empty())
    }

    pub fn can_report(&self) -> bool {
        self.plan.is_some()
    }
}

/// 一次整理任务的界面无关状态机。
pub struct TaskSession {
    settings: AppConfig,
    pipeline: Box<dyn Pipeline>,
    work_root: Option<PathBuf>,
    list_path: Option<PathBuf>,
    list_options: Vec<PathBuf>,
    status_mapping: BTreeMap<String, Category>,
    column_overrides: BTreeMap<String, String>,
    plan: Option<MovePlan>,
    result: Option<ExecutionResult>,
    status: String,
    report_path: Option<PathBuf>,
    report_error: String,
    plan_spent: bool,
}

impl TaskSession {
    /// 用真实磁盘动作构造会话。
    pub fn new(settings: AppConfig) -> Self {
        TaskSession::with_pipeline(settings, Box::new(RealPipeline))
    }

    /// 用自定义流程实现构造会话（测试用）。
    pub fn with_pipeline(settings: AppConfig, pipeline: Box<dyn Pipeline>) -> Self {
        TaskSession {
            settings,
            pipeline,
            work_root: None,
            list_path: None,
            list_options: Vec::new(),
            status_mapping: BTreeMap::new(),
            column_overrides: BTreeMap::new(),
            plan: None,
            result: None,
            status: "先选择工作目录".to_string(),
            report_path: None,
            report_error: String::new(),
            plan_spent: false,
        }
    }

    pub fn settings(&self) -> &AppConfig {
        &self.settings
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            work_root: self.work_root.clone(),
            list_path: self.list_path.clone(),
            list_options: self.list_options.clone(),
            status: self.status.clone(),
            plan: self.plan.clone(),
            result: self.result.clone(),
            status_mapping: self.status_mapping.clone(),
            column_overrides: self.column_overrides.clone(),
            report_path: self.report_path.clone(),
            report_error: self.report_error.clone(),
            plan_spent: self.plan_spent,
        }
    }

    /// 选中（或拖着）工作目录。
    ///
    /// 预览/执行结果一律作废：换了目录，旧计划作数不得。
    pub fn open_work_dir(&mut self, root: &Path) -> Snapshot {
        let layout = self.settings.layout_for(root);
        if let Err(err) = self.pipeline.check_root(&layout) {
            self.work_root = None;
            self.list_path = None;
            self.list_options.clear();
            self.clear_derived();
            self.status = err.message();
            return self.snapshot();
        }
        let found = self.pipeline.list_csv(&layout);
        self.work_root = Some(layout.root.clone());
        self.settings.last_work_dir = layout.root.display().to_string();
        self.pipeline.save_config(&self.settings);
        let choice = choose_list(&found);
        self.list_options = choice.options;
        self.status_mapping.clear();
        self.column_overrides.clear();
        self.clear_derived();
        if self.list_options.is_empty() {
            self.list_path = None;
            let root_name = path_name(&layout.root);
            self.status = format!("在 {root_name} 和 {INBOX_DIR_NAME} 两层里都没找到 CSV");
            return self.snapshot();
        }
        self.list_path = choice.path;
        self.status = choice.reason;
        self.snapshot()
    }

    /// 用户确定用某一份清单。
    pub fn use_list(&mut self, path: &Path) -> Snapshot {
        self.list_options = vec![path.to_path_buf()];
        self.adopt_list(path)
    }

    /// 按文件名从下拉框选项里选清单；不在选项里就原样返回。
    pub fn use_list_name(&mut self, name: &str) -> Snapshot {
        let found = self
            .list_options
            .iter()
            .find(|path| path_name(path) == name)
            .cloned();
        match found {
            Some(path) => self.adopt_list(&path),
            None => self.snapshot(),
        }
    }

    fn adopt_list(&mut self, path: &Path) -> Snapshot {
        self.list_path = Some(path.to_path_buf());
        self.status_mapping.clear();
        self.column_overrides.clear();
        self.clear_derived();
        self.status = format!("已选择清单：{}", path_name(path));
        self.snapshot()
    }

    /// 改开关；任一开关真的变了才保存设置并作废预览。参数给 `None` 表示不改。
    pub fn set_options(
        &mut self,
        extract_videos: Option<bool>,
        fallback_by_time: Option<bool>,
        write_report: Option<bool>,
    ) -> Snapshot {
        let mut changed = false;
        if let Some(value) = extract_videos {
            if self.settings.extract_videos != value {
                self.settings.extract_videos = value;
                changed = true;
            }
        }
        if let Some(value) = fallback_by_time {
            if self.settings.fallback_by_time != value {
                self.settings.fallback_by_time = value;
                changed = true;
            }
        }
        if let Some(value) = write_report {
            if self.settings.write_report != value {
                self.settings.write_report = value;
                changed = true;
            }
        }
        if changed {
            self.pipeline.save_config(&self.settings);
            self.clear_derived();
            self.status = STATUS_OPTIONS_CHANGED.to_string();
        }
        self.snapshot()
    }

    /// 切换自动更新开关；值变化时更新内存副本并落盘，供 app 同步 worker 持有的配置副本。
    ///
    /// 与 [`set_options`](Self::set_options) 同口径：值没变不写盘、不作废预览；
    /// 变了才保存设置并清掉派生状态。
    pub fn set_auto_update(&mut self, value: bool) -> Snapshot {
        if self.settings.auto_update != value {
            self.settings.auto_update = value;
            self.pipeline.save_config(&self.settings);
            self.clear_derived();
            self.status = STATUS_OPTIONS_CHANGED.to_string();
        }
        self.snapshot()
    }

    /// 扫描 + 解析 + 出计划（不创建目录、不搬文件）。
    pub fn preview(&mut self) -> Result<Snapshot, SiungoError> {
        let (Some(work_root), Some(list_path)) = (self.work_root.clone(), self.list_path.clone())
        else {
            return Err(SiungoError::Other(
                "请先选择工作目录和选片清单。".to_string(),
            ));
        };
        self.clear_derived();
        let layout = self.settings.layout_for(&work_root);
        let scan_result = self.pipeline.scan(&layout)?;
        let task = match self
            .pipeline
            .prepare(&scan_result, &list_path, &self.status_mapping, &self.column_overrides)
        {
            Ok(task) => task,
            Err(err) => {
                // 未识别状态等待人工归属：状态栏给明确提示；其它错误透传原始文案。
                self.status = if err.unknown_statuses().is_some() {
                    STATUS_MAPPING_NEEDED.to_string()
                } else {
                    err.message()
                };
                return Err(err);
            }
        };
        let options = PlanOptions {
            extract_videos: self.settings.extract_videos,
            fallback_by_time: self.settings.fallback_by_time,
        };
        let plan = match self.pipeline.plan(&task, options) {
            Ok(plan) => plan,
            Err(err) => {
                self.status = err.message();
                return Err(err);
            }
        };
        let status = if plan.actions.is_empty() {
            "预览完成：没有任何文件需要搬运".to_string()
        } else {
            format!(
                "预览完成：{} 个文件待搬运，{} 条提示",
                plan.total_files(),
                plan.issues.len()
            )
        };
        self.plan = Some(plan);
        self.plan_spent = false;
        self.status = status;
        Ok(self.snapshot())
    }

    /// 记住用户给未识别状态指定的归属（累积），作废旧预览。
    pub fn map_statuses(&mut self, mapping: &BTreeMap<String, Category>) -> Snapshot {
        for (raw, category) in mapping {
            self.status_mapping.insert(raw.clone(), *category);
        }
        self.clear_derived();
        self.snapshot()
    }

    /// 单个状态的归属（`map_statuses` 的便利版）。
    pub fn map_status(&mut self, raw_status: &str, category: Category) -> Snapshot {
        self.status_mapping
            .insert(raw_status.to_string(), category);
        self.clear_derived();
        self.snapshot()
    }

    /// 记住人工列映射（语义列 → 实际表头名），作废旧预览。
    ///
    /// 映射与当前清单 / 工作目录绑定：切换清单或工作目录时会被清空（见 `adopt_list` /
    /// `open_work_dir`）。
    pub fn set_column_overrides(&mut self, overrides: &BTreeMap<String, String>) -> Snapshot {
        self.column_overrides = overrides.clone();
        self.clear_derived();
        self.snapshot()
    }

    /// 取消「需要确认状态含义」弹窗：不提交任何人工映射，作废旧预览，
    /// 状态栏给明确的已取消提示（issue #36）。
    pub fn cancel_status_mapping(&mut self) -> Snapshot {
        self.clear_derived();
        self.status = STATUS_MAPPING_CANCELLED.to_string();
        self.snapshot()
    }

    /// 真的搬。取消后停在下一个文件前；结果与报告（开启时）一并更新。
    pub fn run(
        &mut self,
        cancel: Option<&dyn Cancel>,
        on_progress: Option<&mut ProgressHandler<'_>>,
    ) -> Result<Snapshot, SiungoError> {
        let Some(plan) = self.plan.clone() else {
            return Err(SiungoError::Other("还没有可执行的预览。".to_string()));
        };
        let result = self.pipeline.execute(&plan, cancel, on_progress);
        let mut status = format!(
            "完成：移动 {} 个 / 跳过 {} 个 / 失败 {} 个",
            result.moved_count(),
            result.skipped.len(),
            result.failed_count()
        );
        if result.cancelled {
            status.push_str("（已取消）");
        }
        self.result = Some(result);
        self.plan_spent = true;
        self.status = status;
        if self.settings.write_report {
            // 报告是附带产物：写不出来只记警告，不能把已经成功的搬运结果抹掉。
            if let Err(err) = self.write_report_internal(None) {
                log::warn!("整理报告写出失败：{}", err.message());
            }
        } else {
            // 关闭自动报告：执行前手动导出的报告不反映本轮结果，清空旧路径，
            // 摘要不再把陈旧文件当作「已写出」的本轮报告。
            self.report_path = None;
            self.report_error.clear();
        }
        Ok(self.snapshot())
    }

    /// 把当前预览（及执行结果，若有）导出成报告。
    pub fn export_report(&mut self, path: Option<&Path>) -> Result<PathBuf, SiungoError> {
        if self.plan.is_none() {
            return Err(SiungoError::Other("还没有可导出的预览。".to_string()));
        }
        self.write_report_internal(path)
    }

    /// 作废预览/执行结果/报告路径（保留工作目录、清单与状态映射）。
    pub fn invalidate(&mut self) -> Snapshot {
        self.clear_derived();
        self.snapshot()
    }

    fn write_report_internal(&mut self, path: Option<&Path>) -> Result<PathBuf, SiungoError> {
        let Some(plan) = self.plan.as_ref() else {
            return Err(SiungoError::Other("还没有可导出的预览。".to_string()));
        };
        let outcome = self
            .pipeline
            .write_report(plan, self.result.as_ref(), path);
        match outcome {
            Ok(target) => {
                self.report_path = Some(target.clone());
                self.report_error.clear();
                Ok(target)
            }
            Err(err) => {
                // 写出失败：旧路径不能继续当作「已写出」，只保留错误提示。
                self.report_path = None;
                self.report_error = err.message();
                Err(err)
            }
        }
    }

    fn clear_derived(&mut self) {
        self.plan = None;
        self.result = None;
        self.report_path = None;
        self.report_error.clear();
        self.plan_spent = false;
    }
}

#[cfg(test)]
mod tests {
    //! 逐条镜像 `tests/test_session.py`；磁盘动作经替身 `Pipeline` 注入，`save_config`
    //! 为空操作，不写真实 `%APPDATA%`；临时目录落在系统临时目录，结束自动清理。

    use super::*;
    use crate::config::AppConfig;
    use crate::domain::{Category, ExecutionResult, MovePlan, Outcome};
    use crate::errors::SiungoError;
    use crate::executor::{Cancel, ProgressHandler};
    use crate::layout::{INBOX_DIR_NAME, ScanResult, WorkLayout};
    use crate::planner::PlanOptions;
    use crate::workflow::Task;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    /// 真实磁盘动作的替身：除 `save_config`（空操作）与可选的报告失败外，
    /// 其余委托给 [`RealPipeline`]，并记录扫描/列目录的调用次数。
    struct StubPipeline {
        real: RealPipeline,
        scanned: Arc<Mutex<Vec<PathBuf>>>,
        listed: Arc<Mutex<Vec<PathBuf>>>,
        report_error: Option<String>,
    }

    impl StubPipeline {
        fn new() -> Self {
            Self {
                real: RealPipeline,
                scanned: Arc::new(Mutex::new(Vec::new())),
                listed: Arc::new(Mutex::new(Vec::new())),
                report_error: None,
            }
        }

        fn failing_report(message: &str) -> Self {
            Self {
                real: RealPipeline,
                scanned: Arc::new(Mutex::new(Vec::new())),
                listed: Arc::new(Mutex::new(Vec::new())),
                report_error: Some(message.to_string()),
            }
        }
    }

    impl Pipeline for StubPipeline {
        fn check_root(&self, layout: &WorkLayout) -> Result<(), SiungoError> {
            self.real.check_root(layout)
        }

        fn list_csv(&self, layout: &WorkLayout) -> Vec<PathBuf> {
            self.listed.lock().unwrap().push(layout.root.clone());
            self.real.list_csv(layout)
        }

        fn scan(&self, layout: &WorkLayout) -> Result<ScanResult, SiungoError> {
            self.scanned.lock().unwrap().push(layout.root.clone());
            self.real.scan(layout)
        }

        fn prepare(
            &self,
            scan_result: &ScanResult,
            list_path: &Path,
            status_mapping: &BTreeMap<String, Category>,
            column_overrides: &BTreeMap<String, String>,
        ) -> Result<Task, SiungoError> {
            self.real.prepare(scan_result, list_path, status_mapping, column_overrides)
        }

        fn plan(&self, task: &Task, options: PlanOptions) -> Result<MovePlan, SiungoError> {
            self.real.plan(task, options)
        }

        fn execute(
            &self,
            plan: &MovePlan,
            cancel: Option<&dyn Cancel>,
            on_progress: Option<&mut ProgressHandler<'_>>,
        ) -> ExecutionResult {
            self.real.execute(plan, cancel, on_progress)
        }

        fn write_report(
            &self,
            plan: &MovePlan,
            result: Option<&ExecutionResult>,
            path: Option<&Path>,
        ) -> Result<PathBuf, SiungoError> {
            match &self.report_error {
                Some(message) => Err(SiungoError::Other(message.clone())),
                None => self.real.write_report(plan, result, path),
            }
        }

        fn save_config(&self, _settings: &AppConfig) {}
    }

    /// 合成的工作根目录：根目录 + `待分类/`，析构时整体删除。
    struct TempJob {
        root: PathBuf,
    }

    impl TempJob {
        fn new(tag: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let serial = COUNTER.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "siungo_session_{}_{}_{}",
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
    }

    impl Drop for TempJob {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    fn session_with(pipeline: Box<dyn Pipeline>) -> TaskSession {
        TaskSession::with_pipeline(AppConfig::default(), pipeline)
    }

    fn keep_mapping(pairs: &[(&str, Category)]) -> BTreeMap<String, Category> {
        let mut mapping = BTreeMap::new();
        for (raw, category) in pairs {
            mapping.insert((*raw).to_string(), *category);
        }
        mapping
    }

    // 对应 tests/test_session.py::test_open_work_dir_adopts_the_only_list
    #[test]
    fn test_open_work_dir_adopts_the_only_list() {
        let job = TempJob::new("adopts_only");
        job.write_media("A1.JPG", None);
        let path = job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        let snap = session.open_work_dir(job.root());

        assert_eq!(snap.work_root.as_deref(), Some(job.root()));
        assert_eq!(snap.list_path.as_ref(), Some(&path));
        assert_eq!(snap.list_names(), vec![path_name(&path)]);
        assert!(snap.can_preview());
        assert!(snap.status.contains("自动选中"));
    }

    // 对应 tests/test_session.py::test_open_work_dir_without_a_csv_says_where_it_looked
    #[test]
    fn test_open_work_dir_without_a_csv_says_where_it_looked() {
        let job = TempJob::new("without_csv");
        job.write_media("A1.JPG", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        let snap = session.open_work_dir(job.root());

        assert!(snap.list_path.is_none());
        assert!(!snap.can_preview());
        assert!(snap.status.contains(INBOX_DIR_NAME));
        assert_eq!(snap.list_names(), vec!["（没找到 CSV）".to_string()]);
    }

    // 对应 tests/test_session.py::test_open_work_dir_on_a_bad_root_explains_and_clears_the_preview
    #[test]
    fn test_open_work_dir_on_a_bad_root_explains_and_clears_the_preview() {
        let job = TempJob::new("bad_root");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        assert!(session.preview().unwrap().plan.is_some());

        let missing = job.root().join("并不存在");
        let snap = session.open_work_dir(&missing);

        assert!(snap.work_root.is_none());
        assert!(!snap.can_preview());
        assert!(snap.plan.is_none());
        assert!(snap.status.contains("并不存在"));
    }

    // 对应 tests/test_session.py::test_list_selection_rules
    #[test]
    fn test_list_selection_rules() {
        let job = TempJob::new("selection_rules");
        job.write_media("A1.JPG", None);
        let first = job.write_list(&[("A1.JPG", "保留")], "a.csv", None);
        let second = job.write_list(&[("A1.JPG", "保留")], "b.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        let snap = session.open_work_dir(job.root());
        assert_eq!(
            snap.list_names().into_iter().collect::<std::collections::BTreeSet<_>>(),
            std::collections::BTreeSet::from(["a.csv".to_string(), "b.csv".to_string()])
        );
        assert_eq!(snap.list_path.as_ref(), Some(&first));

        assert_eq!(session.use_list_name("c.csv").list_path.as_ref(), Some(&first));
        assert_eq!(session.use_list_name("b.csv").list_path.as_ref(), Some(&second));

        let browsed = session.use_list(Path::new("D:/别处/清单.csv"));
        assert_eq!(browsed.list_names(), vec!["清单.csv".to_string()]);
        assert_eq!(browsed.status, "已选择清单：清单.csv");
    }

    // 对应 tests/test_session.py::test_switching_list_forgets_the_human_status_mapping
    #[test]
    fn test_switching_list_forgets_the_human_status_mapping() {
        let job = TempJob::new("switch_forgets_mapping");
        job.write_media("A1.JPG", None);
        job.write_media("A2.JPG", None);
        job.write_list(&[("A1.JPG", "待定")], "a.csv", None);
        let second = job.write_list(&[("A2.JPG", "保留")], "b.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        session.map_statuses(&keep_mapping(&[("待定", Category::Keep)]));
        assert_eq!(
            session.snapshot().status_mapping,
            keep_mapping(&[("待定", Category::Keep)])
        );

        session.use_list(&second);

        assert!(session.snapshot().status_mapping.is_empty());
    }

    // 对应 tests/test_session.py::test_set_options_invalidates_only_when_something_changed
    #[test]
    fn test_set_options_invalidates_only_when_something_changed() {
        let job = TempJob::new("options_invalidate");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        session.preview().unwrap();
        assert!(session.snapshot().plan.is_some());

        // 值没变：已算好的预览不作废。
        let keep = session.settings().extract_videos;
        session.set_options(Some(keep), None, None);
        assert!(session.snapshot().plan.is_some());

        // 值变了：预览作废，按钮跟着熄掉。
        let fall_back = session.settings().fallback_by_time;
        let snap = session.set_options(None, Some(!fall_back), None);
        assert!(snap.plan.is_none());
        assert!(!snap.can_run());
    }

    // issue #36：开关实际变化作废预览后，状态栏给出「请重新预览」提示，不再残留旧「预览完成：…」
    #[test]
    fn test_options_change_invalidates_plan_and_prompts_repreview() {
        let job = TempJob::new("options_stale_status");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        let before = session.preview().unwrap();
        assert!(before.status.starts_with("预览完成："));

        // 值没变：状态文案保持原样，旧预览不作废。
        let keep = session.settings().extract_videos;
        let unchanged = session.set_options(Some(keep), None, None);
        assert!(unchanged.plan.is_some());
        assert_eq!(unchanged.status, before.status);

        // 值变了：计划作废，状态为新的请重新预览提示。
        let fall_back = session.settings().fallback_by_time;
        let changed = session.set_options(None, Some(!fall_back), None);
        assert!(changed.plan.is_none());
        assert!(!changed.can_run());
        assert_eq!(changed.status, STATUS_OPTIONS_CHANGED);
        assert!(!changed.status.starts_with("预览完成："));

        // 切回原值：仍保持请重新预览提示，不得恢复旧「预览完成：…」。
        let restored = session.set_options(None, Some(fall_back), None);
        assert!(restored.plan.is_none());
        assert_eq!(restored.status, STATUS_OPTIONS_CHANGED);
    }

    // #53：set_auto_update 更新内存配置副本；值变化时落盘并作废预览，没变不动作。
    #[test]
    fn test_set_auto_update_updates_setting_and_invalidates_when_changed() {
        let job = TempJob::new("auto_update");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        session.preview().unwrap();
        assert!(session.snapshot().plan.is_some());
        assert!(!session.settings().auto_update);

        // 值没变：已算好的预览不作废。
        let unchanged = session.set_auto_update(false);
        assert!(unchanged.plan.is_some());

        // 值变了：开关翻转、派生状态作废、提示重新预览。
        let changed = session.set_auto_update(true);
        assert!(session.settings().auto_update);
        assert!(changed.plan.is_none());
        assert_eq!(changed.status, STATUS_OPTIONS_CHANGED);
    }

    // issue #36：未知状态映射弹窗取消后，状态栏为明确的已取消提示，映射不被提交、旧计划不展示。
    #[test]
    fn test_cancel_status_mapping_leaves_clear_prompt_and_no_plan() {
        let job = TempJob::new("mapping_cancel");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "待定")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());

        let err = session.preview().unwrap_err();
        assert!(err.unknown_statuses().is_some());
        // 等待人工指定归属时，状态栏给出明确提示，不停留在扫描中。
        assert_eq!(session.snapshot().status, STATUS_MAPPING_NEEDED);

        let snap = session.cancel_status_mapping();
        assert!(snap.plan.is_none());
        assert!(snap.status_mapping.is_empty());
        assert_eq!(snap.status, STATUS_MAPPING_CANCELLED);
    }

    // 对应 tests/test_session.py::test_preview_needs_a_work_dir_and_a_list
    #[test]
    fn test_preview_needs_a_work_dir_and_a_list() {
        let mut session = session_with(Box::new(StubPipeline::new()));

        let err = session.preview().unwrap_err();
        assert!(matches!(err, SiungoError::Other(_)));
    }

    // 对应 tests/test_session.py::test_unknown_status_blocks_preview_until_a_human_maps_it
    #[test]
    fn test_unknown_status_blocks_preview_until_a_human_maps_it() {
        let job = TempJob::new("unknown_status_blocks");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "待定")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());

        let err = session.preview().unwrap_err();
        match err {
            SiungoError::StatusMappingRequired { unknown } => {
                assert_eq!(unknown, vec!["待定".to_string()]);
            }
            other => panic!("预期 StatusMappingRequired，得到 {other:?}"),
        }
        assert!(session.snapshot().plan.is_none());

        session.map_statuses(&keep_mapping(&[("待定", Category::Retouch)]));

        let snap = session.preview().unwrap();
        let categories: Vec<Category> = snap.plan.unwrap().actions.iter().map(|a| a.category).collect();
        assert_eq!(categories, vec![Category::Retouch]);
    }

    // 对应 tests/test_session.py::test_preview_exposes_issues_for_the_view
    #[test]
    fn test_preview_exposes_issues_for_the_view() {
        let job = TempJob::new("exposes_issues");
        job.write_media("A2.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        let snap = session.preview().unwrap();

        assert!(snap
            .plan
            .unwrap()
            .issues
            .iter()
            .any(|issue| issue.outcome == Outcome::Unmatched));
    }

    // 对应 tests/test_session.py::test_can_run_follows_the_plan_and_is_spent_after_running
    #[test]
    fn test_can_run_follows_the_plan_and_is_spent_after_running() {
        let job = TempJob::new("run_spent");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        assert!(!session.snapshot().can_run());

        assert!(session.preview().unwrap().can_run());

        let snap = session.run(None, None).unwrap();

        let result = snap.result.as_ref().expect("执行结果应存在");
        assert_eq!(result.moved_count(), 1);
        assert!(!snap.can_run());
        assert!(snap.can_report());
        assert!(job.root().join("保留").join("A1.JPG").exists());
    }

    // 对应 tests/test_session.py::test_an_empty_plan_can_be_reported_but_not_run
    #[test]
    fn test_an_empty_plan_can_be_reported_but_not_run() {
        let job = TempJob::new("empty_plan");
        job.write_media("A1.JPG", Some("保留"));
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        let snap = session.preview().unwrap();

        assert!(snap.plan.as_ref().unwrap().actions.is_empty());
        assert!(!snap.can_run());
        assert!(snap.can_report());
    }

    // 对应 tests/test_session.py::test_run_writes_the_report_when_asked
    #[test]
    fn test_run_writes_the_report_when_asked() {
        let job = TempJob::new("writes_report");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        session.set_options(None, None, Some(true));
        session.preview().unwrap();

        let snap = session.run(None, None).unwrap();

        let report_path = snap.report_path.expect("报告路径应存在");
        assert!(report_path.exists());
        assert_eq!(report_path.parent(), Some(job.root()));
        assert_eq!(snap.report_error, "");
    }

    // 对应 tests/test_session.py::test_a_failed_report_does_not_swallow_the_result
    #[test]
    fn test_a_failed_report_does_not_swallow_the_result() {
        let job = TempJob::new("failed_report");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::failing_report("磁盘满了")));
        session.open_work_dir(job.root());
        session.set_options(None, None, Some(true));
        session.preview().unwrap();

        let snap = session.run(None, None).unwrap();

        let result = snap.result.as_ref().expect("搬运结果应存在");
        assert_eq!(result.moved_count(), 1);
        assert!(snap.report_path.is_none());
        assert!(snap.report_error.contains("磁盘满了"));
    }

    // 对应 tests/test_session.py::test_export_report_needs_a_plan_and_honours_the_given_path
    #[test]
    fn test_export_report_needs_a_plan_and_honours_the_given_path() {
        let job = TempJob::new("export_report");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());

        assert!(session.export_report(None).is_err());

        session.preview().unwrap();
        let target = session.export_report(Some(&job.root().join("报告.csv"))).unwrap();
        assert_eq!(target, job.root().join("报告.csv"));
        assert!(target.exists());
    }

    // #37：执行前手动导出报告；关闭自动报告后执行，旧报告路径应被清空，
    // 摘要不再误报「整理报告已写出」，导出文件本身保持执行前快照不改写。
    #[test]
    fn test_run_without_auto_report_clears_stale_exported_report_path() {
        let job = TempJob::new("stale_report_path");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        session.preview().unwrap();

        let pre = job.root().join("pre.csv");
        session.export_report(Some(&pre)).unwrap();
        assert_eq!(session.snapshot().report_path.as_ref(), Some(&pre));

        session.set_options(None, None, Some(false));
        let snap = session.run(None, None).unwrap();

        assert!(snap.report_path.is_none());
        assert_eq!(snap.report_error, "");
        // 执行前导出的文件不被改写，结果列仍是未执行。
        assert!(pre.exists());
        let body = fs::read_to_string(&pre).unwrap();
        assert!(body.contains("未执行"));
        assert!(!body.contains("已移动"));
    }

    // #37：未导出且关闭自动报告时，执行后本就没有报告路径（回归守卫）。
    #[test]
    fn test_run_without_export_and_without_auto_report_has_no_report_path() {
        let job = TempJob::new("no_export_no_report");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        session.preview().unwrap();

        let snap = session.run(None, None).unwrap();
        assert!(snap.report_path.is_none());
        assert_eq!(snap.report_error, "");
    }

    // #37：开启自动报告时，执行后报告路径指向本轮新写出的执行后报告，既有行为不回退。
    #[test]
    fn test_run_with_auto_report_writes_fresh_report_after_execution() {
        let job = TempJob::new("fresh_report_after_run");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        session.set_options(None, None, Some(true));
        session.preview().unwrap();

        let pre = job.root().join("pre.csv");
        session.export_report(Some(&pre)).unwrap();
        assert_eq!(session.snapshot().report_path.as_ref(), Some(&pre));

        let snap = session.run(None, None).unwrap();

        let fresh = snap.report_path.expect("自动报告路径应存在");
        assert_ne!(fresh, pre);
        assert!(fresh.exists());
        assert_eq!(snap.report_error, "");
        let body = fs::read_to_string(&fresh).unwrap();
        assert!(body.contains("已移动"));
        // 执行前导出的快照文件未被本轮执行改写。
        let pre_body = fs::read_to_string(&pre).unwrap();
        assert!(pre_body.contains("未执行"));
    }

    // 对应 tests/test_session.py::test_invalidate_clears_the_preview
    #[test]
    fn test_invalidate_clears_the_preview() {
        let job = TempJob::new("invalidate");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        session.preview().unwrap();

        let snap = session.invalidate();

        assert!(snap.plan.is_none());
        assert!(!snap.can_run());
        assert!(!snap.can_report());
    }

    // 对应 tests/test_session.py::test_one_full_scan_per_preview
    #[test]
    fn test_one_full_scan_per_preview() {
        let job = TempJob::new("one_scan_per_preview");
        job.write_media("A1.JPG", None);
        job.write_list(&[("A1.JPG", "保留")], "选片清单.csv", None);

        let scanned = Arc::new(Mutex::new(Vec::new()));
        let listed = Arc::new(Mutex::new(Vec::new()));
        let pipeline = Box::new(StubPipeline {
            real: RealPipeline,
            scanned: scanned.clone(),
            listed: listed.clone(),
            report_error: None,
        });
        let mut session = session_with(pipeline);

        session.open_work_dir(job.root());
        assert_eq!(*listed.lock().unwrap(), vec![job.root().to_path_buf()]);
        assert!(scanned.lock().unwrap().is_empty());

        session.preview().unwrap();
        assert_eq!(*scanned.lock().unwrap(), vec![job.root().to_path_buf()]);
    }

    fn column_overrides_map() -> BTreeMap<String, String> {
        let mut overrides = BTreeMap::new();
        overrides.insert("name".to_string(), "照片编号".to_string());
        overrides.insert("status".to_string(), "结论".to_string());
        overrides
    }

    // 表头认不出时先报 NeedColumnMapping，带上人工列映射后预览成功。
    #[test]
    fn test_preview_with_column_overrides_after_header_error() {
        let job = TempJob::new("column_mapping");
        job.write_media("A1.JPG", None);
        job.write_custom_list(&[("A1.JPG", "精修")], "选片清单.csv");

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());

        let err = session.preview().unwrap_err();
        match err {
            SiungoError::NeedColumnMapping { headers, .. } => {
                assert_eq!(headers, vec!["照片编号".to_string(), "结论".to_string()]);
            }
            other => panic!("预期 NeedColumnMapping，得到 {other:?}"),
        }
        assert!(session.snapshot().plan.is_none());

        session.set_column_overrides(&column_overrides_map());
        let snap = session.preview().unwrap();
        let categories: Vec<Category> = snap
            .plan
            .unwrap()
            .actions
            .iter()
            .map(|action| action.category)
            .collect();
        assert_eq!(categories, vec![Category::Retouch]);
    }

    // 切换清单后，人工列映射随之失效重置。
    #[test]
    fn test_switching_list_forgets_column_overrides() {
        let job = TempJob::new("switch_forgets_columns");
        job.write_media("A1.JPG", None);
        job.write_media("A2.JPG", None);
        job.write_custom_list(&[("A1.JPG", "保留")], "a.csv");
        let second = job.write_custom_list(&[("A2.JPG", "保留")], "b.csv");

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        session.set_column_overrides(&column_overrides_map());
        assert_eq!(session.snapshot().column_overrides, column_overrides_map());

        session.use_list(&second);
        assert!(session.snapshot().column_overrides.is_empty());
    }

    // 重新打开工作目录后，人工列映射随之失效重置。
    #[test]
    fn test_open_work_dir_forgets_column_overrides() {
        let job = TempJob::new("reopen_forgets_columns");
        job.write_media("A1.JPG", None);
        job.write_custom_list(&[("A1.JPG", "保留")], "选片清单.csv");

        let mut session = session_with(Box::new(StubPipeline::new()));
        session.open_work_dir(job.root());
        session.set_column_overrides(&column_overrides_map());
        assert_eq!(session.snapshot().column_overrides, column_overrides_map());

        let snap = session.open_work_dir(job.root());
        assert!(snap.column_overrides.is_empty());
    }
}