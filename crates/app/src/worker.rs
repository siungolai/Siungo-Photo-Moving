//! 后台工作线程：所有扫描/解析/出计划/搬运/报告都在 worker 线程跑，UI 线程只回传快照。
//!
//! 线程内持有自己的 [`TaskSession`]；UI 线程通过 channel 转发命令、接收事件。
//! 取消用共享的 `Arc<AtomicBool>`，搬运循环在每个文件前检查。

use siungo_core::config::AppConfig;
use siungo_core::domain::Category;
use siungo_core::errors::SiungoError;
use siungo_core::executor::Cancel;
use siungo_core::session::{Snapshot, TaskSession};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

/// UI → worker 的命令。
#[derive(Debug, Clone)]
pub enum WorkerCommand {
    /// 打开（或重新扫描）工作目录。
    OpenWorkDir(PathBuf),
    /// 按清单文件名选用清单。
    UseListName(String),
    /// 按路径选用清单。
    UseList(PathBuf),
    /// 三个开关（`None` 表示不改）。
    SetOptions(Option<bool>, Option<bool>, Option<bool>),
    /// 同步自动检查更新开关到 worker 持有的配置副本（并落盘，避免整份保存写回旧值）。
    SetAutoUpdate(bool),
    /// 扫描 + 解析 + 出计划。
    Preview,
    /// 先记住未识别状态的归属，再重新出计划。
    ApplyMappingAndPreview(BTreeMap<String, Category>),
    /// 先记住人工列映射（语义列 → 实际表头名），再重新出计划。
    ApplyColumnMappingAndPreview(BTreeMap<String, String>),
    /// 取消未识别状态归属弹窗：不提交映射，状态栏复位到明确提示。
    CancelStatusMapping,
    /// 真的搬运。
    Run,
    /// 导出整理报告（`None` 走默认路径）。
    ExportReport(Option<PathBuf>),
}

/// worker → UI 的事件。
#[derive(Debug, Clone)]
pub enum UiEvent {
    /// 最新快照（工作目录/清单/计划/结果/报告路径/状态文案）。
    Snapshot(Box<Snapshot>),
    /// 出现未识别状态取值，需要人指定归属。
    NeedStatusMapping(Vec<String>),
    /// 表头无法识别，需要人手工指定列映射（文件名列 / 状态列）。
    NeedColumnMapping(Vec<String>),
    /// 搬运进度：(已完成, 总数, 当前文件)。
    Progress(usize, usize, PathBuf),
    /// 可预期错误，文案直接给人看。
    Error(String),
    /// 报告已写出到指定路径。
    ReportSaved(PathBuf),
}

/// 适配 core [`Cancel`] 的共享取消句柄。
pub struct UiCancel(Arc<AtomicBool>);

impl Cancel for UiCancel {
    fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// 把事件发回 UI 后请求一次重绘（issue #35）：worker 侧异步任务完成后唤醒 UI，
/// 避免事件到达后界面停在 busy 状态，直到用户输入事件才重绘。
pub(crate) fn send_event(ctx: &egui::Context, tx: &Sender<UiEvent>, event: UiEvent) {
    let _ = tx.send(event);
    ctx.request_repaint();
}

/// 启动 worker 线程，返回命令发送端与事件接收端。
pub fn spawn(
    settings: AppConfig,
    cancel: Arc<AtomicBool>,
    ctx: egui::Context,
) -> (Sender<WorkerCommand>, Receiver<UiEvent>) {
    let (tx_cmd, rx_cmd) = std::sync::mpsc::channel::<WorkerCommand>();
    let (tx_ui, rx_ui) = std::sync::mpsc::channel::<UiEvent>();

    std::thread::spawn(move || {
        let mut session = TaskSession::new(settings);
        let cancel_handle = UiCancel(cancel);

        while let Ok(command) = rx_cmd.recv() {
            let event = match command {
                WorkerCommand::OpenWorkDir(root) => {
                    UiEvent::Snapshot(Box::new(session.open_work_dir(&root)))
                }
                WorkerCommand::UseListName(name) => {
                    UiEvent::Snapshot(Box::new(session.use_list_name(&name)))
                }
                WorkerCommand::UseList(path) => {
                    UiEvent::Snapshot(Box::new(session.use_list(&path)))
                }
                WorkerCommand::SetOptions(extract, fallback, report) => {
                    UiEvent::Snapshot(Box::new(session.set_options(extract, fallback, report)))
                }
                WorkerCommand::SetAutoUpdate(value) => {
                    UiEvent::Snapshot(Box::new(session.set_auto_update(value)))
                }
                WorkerCommand::Preview => preview(&mut session, &ctx, &tx_ui),
                WorkerCommand::ApplyMappingAndPreview(mapping) => {
                    session.map_statuses(&mapping);
                    preview(&mut session, &ctx, &tx_ui)
                }
                WorkerCommand::CancelStatusMapping => {
                    UiEvent::Snapshot(Box::new(session.cancel_status_mapping()))
                }
                WorkerCommand::ApplyColumnMappingAndPreview(overrides) => {
                    session.set_column_overrides(&overrides);
                    preview(&mut session, &ctx, &tx_ui)
                }
                WorkerCommand::Run => {
                    let progress_tx = tx_ui.clone();
                    let progress_ctx = ctx.clone();
                    let result = session.run(
                        Some(&cancel_handle),
                        Some(&mut |index, total, record| {
                            send_event(
                                &progress_ctx,
                                &progress_tx,
                                UiEvent::Progress(index, total, record.source.clone()),
                            );
                        }),
                    );
                    match result {
                        Ok(snapshot) => UiEvent::Snapshot(Box::new(snapshot)),
                        Err(err) => UiEvent::Error(err.message()),
                    }
                }
                WorkerCommand::ExportReport(path) => match session.export_report(path.as_deref()) {
                    Ok(target) => UiEvent::ReportSaved(target),
                    Err(err) => UiEvent::Error(err.message()),
                },
            };
            send_event(&ctx, &tx_ui, event);
        }
    });

    (tx_cmd, rx_ui)
}

fn preview(
    session: &mut TaskSession,
    ctx: &egui::Context,
    tx_ui: &Sender<UiEvent>,
) -> UiEvent {
    match session.preview() {
        Ok(snapshot) => UiEvent::Snapshot(Box::new(snapshot)),
        Err(err) => {
            // 先回传带新状态文案的快照，避免状态栏残留「正在扫描…」；再通知弹窗。
            // 快照与后续弹窗事件同样经 helper 发送并请求重绘（issue #35）。
            send_event(ctx, tx_ui, UiEvent::Snapshot(Box::new(session.snapshot())));
            classify(err)
        }
    }
}

fn classify(err: SiungoError) -> UiEvent {
    if let Some(headers) = err.column_headers() {
        UiEvent::NeedColumnMapping(headers.to_vec())
    } else if let Some(unknown) = err.unknown_statuses() {
        UiEvent::NeedStatusMapping(unknown.to_vec())
    } else {
        UiEvent::Error(err.message())
    }
}
