//! 桌面界面主体：只画快照、转发动作，规则全部在 `siungo_core`。
//!
//! 对齐 Python `app.py` / `theme.py` 的界面行为：工作目录与清单选择、三开关、
//! 四页签、预览/搬运/取消/导出/打开目录、未识别状态归属弹窗与错误/确认弹窗。

use eframe::egui;
use egui::{ComboBox, RichText, ScrollArea, TextEdit, Window};
use siungo_core::config::AppConfig;
use siungo_core::domain::{Category, ExecutionResult, path_name};
use siungo_core::executor::human_size;
use siungo_core::paths::{executable_dir, path_is_dir};
use siungo_core::reporter::{issues_detail_lines, summary_lines};
use siungo_core::session::Snapshot;
use siungo_core::update::UpdateInfo;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Instant;

use crate::fonts;
use crate::logging::LogBuffer;
use crate::palette::Palette;
use crate::update_ui::{self, launch_helper, prepare_replace, UpdateController, UpdateEvent, UpdateState};
use crate::worker::{spawn, UiEvent, WorkerCommand};

const APP_DISPLAY_NAME: &str = "选片整理";
const VERSION: &str = env!("CARGO_PKG_VERSION");
/// 状态归属弹窗里可选的三类（视频不参与人工归类）。
const CHOICES: [Category; 3] = [Category::Retouch, Category::Keep, Category::Reject];

/// 底部操作栏（状态文字 + 进度条 + 按钮行）在中央布局中预留的高度，
/// 避免搬运清单表格把状态栏/进度条/操作栏挤出视口。
const ACTION_BAR_RESERVED_HEIGHT: f32 = 96.0;
/// 搬运清单表格最小可见高度（表头 + 两行数据），窄窗口下不被压成一条。
const PLAN_TABLE_MIN_HEIGHT: f32 = 80.0;
/// 默认内尺寸（启动且无持久化窗口几何时使用）。
const DEFAULT_INNER_SIZE: [f32; 2] = [1040.0, 780.0];
/// 最小内尺寸：低于此值的持久化几何视为非法，回退默认。
const MIN_INNER_SIZE: [f32; 2] = [900.0, 660.0];

/// 计算搬运清单表格允许的最大滚动高度：在视口剩余高度内为底部操作栏预留位置，
/// 表格内部自行滚动，不再把状态栏/进度条/操作栏挤出窗口。
fn plan_table_max_height(available_height: f32) -> f32 {
    (available_height - ACTION_BAR_RESERVED_HEIGHT).max(PLAN_TABLE_MIN_HEIGHT)
}

/// 「日志」页签顶部状态行：落盘成功显示文件路径；未落盘显示失败原因；
/// 两者都缺失时返回 `None`（防御分支，issue #94）。
fn log_header_line(log_path: &Option<PathBuf>, log_error: &Option<String>) -> Option<String> {
    match log_path {
        Some(path) => Some(format!("本次运行日志：{}", path.display())),
        None => log_error
            .as_ref()
            .map(|err| format!("本次运行日志未能写入文件：{err}")),
    }
}

/// 「需要留意」提示行的渲染容器：与搬运清单表格同一口径，在视口剩余高度内为
/// 底部操作栏预留位置，条目多时在滚动区内部滚动，不再把操作栏挤出窗口（issue #69）。
fn render_issue_lines_with_scroll(ui: &mut egui::Ui, lines: &[String]) -> egui::Rect {
    let available_height = ui.available_height();
    ScrollArea::vertical()
        .max_height(plan_table_max_height(available_height))
        .show(ui, |ui| {
            for line in lines {
                ui.label(line);
            }
        })
        .inner_rect
}

/// 「需要留意」空提示分支的文案（issue #76 测试兜底，生产渲染处复用同一常量）。
const ISSUES_EMPTY_LABEL: &str = "没有需要特别留意的事项。";

/// 失败记录提示行：标题 + `  {source}｜{detail}` 记录行，顺序与快照 `result.failed` 一致。
fn failed_issue_lines(result: &ExecutionResult) -> Vec<String> {
    let mut lines: Vec<String> = Vec::with_capacity(result.failed.len() + 1);
    lines.push("以下文件搬运失败，仍留在原处：".to_string());
    for record in &result.failed {
        lines.push(format!("  {}｜{}", record.source.display(), record.detail));
    }
    lines
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Plan,
    Issues,
    Summary,
    Log,
}

struct MappingDialog {
    unknown: Vec<String>,
    selected: BTreeMap<String, Category>,
}

impl MappingDialog {
    /// 未识别状态默认归到「保留」（对应 Python 默认类别）。
    fn new(unknown: Vec<String>) -> Self {
        let selected = unknown
            .iter()
            .cloned()
            .map(|value| (value, Category::Keep))
            .collect();
        Self { unknown, selected }
    }
}

/// 以 worker/会话快照为单一事实源，把有效工作目录回填进配置（issue #33）：
/// `work_root` 为 `Some` 时同步 `last_work_dir`；为 `None`（目录未打开或打开失败）
/// 时保留旧值，不把空值写回配置，避免 `apply_appearance` / `Drop` 保存时用陈旧
/// settings 覆盖 worker 已持久化的正确目录。
fn sync_last_work_dir(settings: &mut AppConfig, snapshot: &Snapshot) {
    if let Some(root) = &snapshot.work_root {
        settings.last_work_dir = root.display().to_string();
    }
}

/// 表头列映射弹窗：把实际表头指认成文件名列 / 状态列。
struct ColumnMappingDialog {
    headers: Vec<String>,
    name_col: Option<String>,
    status_col: Option<String>,
}

impl ColumnMappingDialog {
    fn new(headers: Vec<String>) -> Self {
        Self {
            headers,
            name_col: None,
            status_col: None,
        }
    }

    /// 两列都选定后给出人工列映射；缺一列返回 `None`（确认按钮随之禁用）。
    fn to_overrides(&self) -> Option<BTreeMap<String, String>> {
        match (self.name_col.as_ref(), self.status_col.as_ref()) {
            (Some(name), Some(status)) => {
                let mut overrides = BTreeMap::new();
                overrides.insert("name".to_string(), name.clone());
                overrides.insert("status".to_string(), status.clone());
                Some(overrides)
            }
            _ => None,
        }
    }
}

pub struct SiungoApp {
    settings: AppConfig,
    snapshot: Snapshot,
    tx: Sender<WorkerCommand>,
    rx: std::sync::mpsc::Receiver<UiEvent>,
    cancel: Arc<AtomicBool>,

    work_dir_text: String,
    list_names: Vec<String>,
    selected_list: String,
    busy: bool,
    progress: f32,
    status_text: String,

    mapping: Option<MappingDialog>,
    mapping_open: bool,
    column_mapping: Option<ColumnMappingDialog>,
    column_mapping_open: bool,
    confirm_run: bool,
    run_question: String,
    error_open: bool,
    error_text: String,
    info_open: bool,
    info_text: String,

    active_tab: Tab,
    log_lines: LogBuffer,
    log_path: Option<PathBuf>,
    log_error: Option<String>,
    palette: Palette,
    appearance: String,

    /// 更新检查 / 下载后台线程与状态机（独立于搬运 worker）。
    update: UpdateController,
    /// 独立于搬运 `status_text` 的短暂提示（如「已是最新版本」），到期自动清除。
    notice: Option<(String, Instant)>,
}

pub fn native_options() -> eframe::NativeOptions {
    // 启动时读取持久化的窗口几何（issue #34）：非法/缺失时回退默认内尺寸。
    let stored = AppConfig::load(None);
    let stored_geometry = parse_window_geometry(&stored.window_geometry);
    let mut builder = egui::ViewportBuilder::default()
        .with_title(format!("{APP_DISPLAY_NAME} · Siungo Photo Moving v{VERSION}"))
        .with_min_inner_size(MIN_INNER_SIZE);
    builder = apply_persisted_geometry(builder, stored_geometry.as_ref());
    if let Some(icon) = load_icon() {
        builder = builder.with_icon(Arc::new(icon));
    }
    eframe::NativeOptions {
        viewport: builder,
        ..Default::default()
    }
}

/// 持久化到 config.json `window_geometry` 字符串里的窗口几何（不新增配置键、不引第三方库）。
///
/// 编码由 [`encode_window_geometry`] 生成、[`parse_window_geometry`] 解析：
/// `max=0|1`、可选 `inner=WxH`、可选 `pos=X,Y`，段间以 `;` 分隔；
/// 最大化时省略 `inner` / `pos`，避免把最大化时的屏幕尺寸当成普通窗口大小保存。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct PersistedGeometry {
    maximized: bool,
    inner: Option<(f32, f32)>,
    pos: Option<(f32, f32)>,
}

/// 解析一对有限浮点数；非法（非数值 / NaN / 无穷）返回 `None`。
fn parse_finite_pair(raw: &str, sep: char) -> Option<(f32, f32)> {
    let (a, b) = raw.split_once(sep)?;
    let a = a.trim().parse::<f32>().ok()?;
    let b = b.trim().parse::<f32>().ok()?;
    if a.is_finite() && b.is_finite() {
        Some((a, b))
    } else {
        None
    }
}

/// 解析持久化的窗口几何；空串、格式非法、尺寸低于最小内尺寸或坐标非有限时回退 `None`。
fn parse_window_geometry(raw: &str) -> Option<PersistedGeometry> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let mut geometry = PersistedGeometry::default();
    let mut recognized = false;
    for segment in raw.split(';') {
        let segment = segment.trim();
        if segment.is_empty() {
            continue;
        }
        let Some((key, value)) = segment.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "inner" => {
                if let Some((w, h)) = parse_finite_pair(value, 'x') {
                    if w >= MIN_INNER_SIZE[0] && h >= MIN_INNER_SIZE[1] {
                        geometry.inner = Some((w, h));
                        recognized = true;
                    }
                }
            }
            "pos" => {
                if let Some((x, y)) = parse_finite_pair(value, ',') {
                    if x >= 0.0 && y >= 0.0 {
                        geometry.pos = Some((x, y));
                        recognized = true;
                    }
                }
            }
            "max" => {
                geometry.maximized = match value {
                    "1" => true,
                    "0" => false,
                    _ => continue,
                };
                recognized = true;
            }
            _ => continue,
        }
    }
    if recognized {
        Some(geometry)
    } else {
        None
    }
}

/// 把窗口几何编码为 `window_geometry` 字符串；最大化时只保留 `max=1`。
fn encode_window_geometry(geometry: &PersistedGeometry) -> String {
    let mut parts = vec![format!("max={}", if geometry.maximized { 1 } else { 0 })];
    if !geometry.maximized {
        if let Some((w, h)) = geometry.inner {
            parts.push(format!("inner={w}x{h}"));
        }
        if let Some((x, y)) = geometry.pos {
            parts.push(format!("pos={x},{y}"));
        }
    }
    parts.join(";")
}

/// 把持久化几何应用到视口构建器；无持久化几何时回退默认内尺寸。
fn apply_persisted_geometry(
    builder: egui::ViewportBuilder,
    stored: Option<&PersistedGeometry>,
) -> egui::ViewportBuilder {
    let Some(stored) = stored else {
        return builder.with_inner_size(DEFAULT_INNER_SIZE);
    };
    if stored.maximized {
        return builder.with_maximized(true);
    }
    let mut builder = builder;
    if let Some((w, h)) = stored.inner {
        builder = builder.with_inner_size([w, h]);
    } else {
        builder = builder.with_inner_size(DEFAULT_INNER_SIZE);
    }
    if let Some((x, y)) = stored.pos {
        builder = builder.with_position([x, y]);
    }
    builder
}

/// 从 egui 视口信息提取当前几何；最小化 / 全屏 / 几何非法时返回 `None`，本次不回写配置。
fn geometry_from_viewport(info: &egui::ViewportInfo) -> Option<PersistedGeometry> {
    if info.minimized.unwrap_or(false) || info.fullscreen.unwrap_or(false) {
        return None;
    }
    if info.maximized.unwrap_or(false) {
        return Some(PersistedGeometry {
            maximized: true,
            inner: None,
            pos: None,
        });
    }
    let inner = info.inner_rect?;
    let w = inner.width();
    let h = inner.height();
    if !w.is_finite() || !h.is_finite() || w < MIN_INNER_SIZE[0] || h < MIN_INNER_SIZE[1] {
        return None;
    }
    let pos = info.outer_rect.and_then(|outer| {
        let x = outer.min.x;
        let y = outer.min.y;
        if x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0 {
            Some((x, y))
        } else {
            None
        }
    });
    Some(PersistedGeometry {
        maximized: false,
        inner: Some((w, h)),
        pos,
    })
}

fn load_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon.ico");
    let image = image::load_from_memory(bytes).ok()?;
    let rgba = image.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

impl SiungoApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        log_lines: LogBuffer,
        log_path: Option<PathBuf>,
        log_error: Option<String>,
    ) -> Self {
        let settings = AppConfig::load(None);
        let appearance = settings.appearance.clone();
        let system_dark = cc.egui_ctx.system_theme() == Some(egui::Theme::Dark);
        let palette = Palette::for_appearance(&appearance, system_dark);
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = spawn(settings.clone(), cancel.clone(), cc.egui_ctx.clone());
        let mut update = UpdateController::spawn(cc.egui_ctx.clone(), VERSION);
        // 启动时刻的开关状态作为自动检查判定基线：启动为关的会话，中途改开也不补查。
        update.startup_auto_update = settings.auto_update;

        let initial_root = settings.last_work_dir.clone();
        let work_dir_text = if initial_root.is_empty() {
            executable_dir().display().to_string()
        } else {
            initial_root.clone()
        };

        let app = Self {
            settings,
            snapshot: Snapshot {
                work_root: None,
                list_path: None,
                list_options: Vec::new(),
                status: "先选择工作目录".to_string(),
                plan: None,
                result: None,
                status_mapping: BTreeMap::new(),
                column_overrides: BTreeMap::new(),
                report_path: None,
                report_error: String::new(),
                plan_spent: false,
            },
            tx,
            rx,
            cancel,
            work_dir_text,
            list_names: Vec::new(),
            selected_list: String::new(),
            busy: false,
            progress: 1.0f32,
            status_text: "先选择工作目录".to_string(),
            mapping: None,
            mapping_open: false,
            column_mapping: None,
            column_mapping_open: false,
            confirm_run: false,
            run_question: String::new(),
            error_open: false,
            error_text: String::new(),
            info_open: false,
            info_text: String::new(),
            active_tab: Tab::Plan,
            log_lines,
            log_path,
            log_error,
            palette,
            appearance,
            update,
            notice: None,
        };

        fonts::install(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(app.palette.visuals());

        if !initial_root.is_empty() && path_is_dir(&initial_root) {
            let _ = app.tx.send(WorkerCommand::OpenWorkDir(PathBuf::from(initial_root)));
        }
        app
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        let mut got = false;
        while let Ok(event) = self.rx.try_recv() {
            got = true;
            self.handle_event(event);
        }
        if got {
            ctx.request_repaint();
        }
    }

    fn handle_event(&mut self, event: UiEvent) {
        match event {
            UiEvent::Snapshot(snapshot) => {
                self.busy = false;
                self.sync_snapshot(*snapshot);
            }
            UiEvent::NeedStatusMapping(unknown) => {
                self.busy = false;
                self.progress = 0.0f32;
                self.mapping = Some(MappingDialog::new(unknown));
                self.mapping_open = true;
                self.active_tab = Tab::Issues;
            }
            UiEvent::NeedColumnMapping(headers) => {
                self.busy = false;
                self.column_mapping = Some(ColumnMappingDialog::new(headers));
                self.column_mapping_open = true;
                self.active_tab = Tab::Issues;
            }
            UiEvent::Progress(index, total, path) => {
                self.progress = if total == 0 {
                    1.0f32
                } else {
                    index as f32 / total as f32
                };
                self.status_text = format!("正在搬运 {index}/{total}：{}", path_name(&path));
            }
            UiEvent::Error(text) => {
                self.busy = false;
                self.status_text = "出错了".to_string();
                self.error_text = text;
                self.error_open = true;
                self.active_tab = Tab::Issues;
            }
            UiEvent::ReportSaved(target) => {
                self.info_text = format!("报告已写出：\n{}", target.display());
                self.info_open = true;
            }
        }
    }

    /// 排空更新线程事件；手动检查结果弹窗，自动检查失败仅记日志（issue #54 plan 5）。
    fn drain_update_events(&mut self, ctx: &egui::Context) {
        for event in self.update.drain(ctx) {
            match event {
                UpdateEvent::UpToDate { manual, latest } => {
                    if manual {
                        self.show_notice("已是最新版本");
                    } else {
                        log::info!("启动自动检查：已是最新版本（{latest}）");
                    }
                }
                UpdateEvent::Available { manual, .. } => {
                    if !manual {
                        log::info!("启动自动检查：发现可用更新");
                    }
                }
                UpdateEvent::DownloadFailed { message, manual } => {
                    // 失败详情统一由「更新失败」弹窗展示（单一弹窗路径）；
                    // 自动检查失败状态已在控制器复位 Idle，这里只记日志。
                    if manual {
                        log::warn!("手动检查更新失败：{message}");
                    } else {
                        log::warn!("启动自动检查失败：{message}");
                    }
                }
                _ => {}
            }
        }
    }

    /// 启动自动检查：仅当启动时 `auto_update == true`、当前仍开启、尚未触发过且已过 3 秒
    /// 延迟时排程一次；运行期不轮询。启动为关的会话中途改开不补查；触发前被关掉则本次
    /// 永久取消，后续重开也不补查（下次启动生效）。
    fn schedule_auto_check(&mut self, ctx: &egui::Context) {
        if self.update.auto_check_triggered {
            return;
        }
        if !self.update.startup_auto_update {
            // 启动时开关为关：本次会话不补查。
            return;
        }
        if update_ui::auto_check_canceled(
            self.update.startup_auto_update,
            self.settings.auto_update,
            self.update.auto_check_triggered,
        ) {
            // 启动后、触发前被关掉：本次取消，后续重开不补查。
            self.update.auto_check_triggered = true;
            return;
        }
        let elapsed = self.update.auto_check_elapsed();
        if update_ui::auto_check_due(self.update.startup_auto_update, self.settings.auto_update, false, elapsed) {
            self.update.check(false);
            self.update.auto_check_triggered = true;
        } else {
            ctx.request_repaint_after(update_ui::AUTO_CHECK_DELAY.saturating_sub(elapsed));
        }
    }

    fn show_notice(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), Instant::now()));
    }

    /// 到期清除 notice；未到期时按剩余时长调度一次重绘，避免无输入时提示超期停留。
    fn expire_notice(&mut self, ctx: &egui::Context) {
        if let Some((_, at)) = &self.notice {
            let now = Instant::now();
            if update_ui::notice_expired(*at, now, update_ui::NOTICE_TTL) {
                self.notice = None;
            } else if let Some(remaining) = update_ui::notice_remaining(*at, now, update_ui::NOTICE_TTL) {
                ctx.request_repaint_after(remaining);
            }
        }
    }

    /// 手动检查：已有可用更新缓存直接重开弹窗；否则走 60 秒防抖后发检查命令。
    fn on_manual_check(&mut self) {
        if let Some(info) = self.update.cached.clone() {
            self.update.state = UpdateState::Available(info);
            return;
        }
        let now = Instant::now();
        if update_ui::within_debounce(self.update.last_check, now, update_ui::MANUAL_DEBOUNCE) {
            return;
        }
        self.update.check(true);
    }

    fn sync_snapshot(&mut self, snapshot: Snapshot) {
        self.status_text = snapshot.status.clone();
        self.list_names = snapshot.list_names();
        let current = snapshot
            .list_path
            .as_ref()
            .map(|path| path_name(path))
            .unwrap_or_default();
        self.selected_list = if self.list_names.contains(&current) {
            current
        } else {
            self.list_names.first().cloned().unwrap_or_default()
        };
        if let Some(root) = &snapshot.work_root {
            self.work_dir_text = root.display().to_string();
        }
        sync_last_work_dir(&mut self.settings, &snapshot);
        // 计划与执行结果都已作废时，进度条复位到 0%，不残留搬运中的 100% 误导值（issue #36）。
        if snapshot.plan.is_none() && snapshot.result.is_none() {
            self.progress = 0.0f32;
        }
        self.snapshot = snapshot;
    }

    fn apply_appearance(&mut self, ctx: &egui::Context) {
        if self.appearance != self.settings.appearance {
            self.settings.appearance = self.appearance.clone();
            self.settings.save(None);
        }
        let system_dark = ctx.system_theme() == Some(egui::Theme::Dark);
        self.palette = Palette::for_appearance(&self.appearance, system_dark);
        ctx.set_visuals(self.palette.visuals());
    }

    /// 把当前视口几何同步到内存中的配置（issue #34）；不在此处落盘，
    /// 由 `Drop` / 主题切换保存时一并写入最新几何。
    fn sync_window_geometry(&mut self, ctx: &egui::Context) {
        let viewport = ctx.input(|input| input.viewport().clone());
        if let Some(geometry) = geometry_from_viewport(&viewport) {
            let encoded = encode_window_geometry(&geometry);
            if encoded != self.settings.window_geometry {
                self.settings.window_geometry = encoded;
            }
        }
    }

    fn render_header(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(APP_DISPLAY_NAME).size(24.0f32).strong());
                ui.label(
                    RichText::new("按选片清单，把一次拍摄的素材分到 精修 / 保留 / 不保留")
                        .color(self.palette.muted),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ComboBox::from_id_salt("appearance")
                    .selected_text(match self.appearance.as_str() {
                        "dark" => "深色",
                        "light" => "浅色",
                        _ => "跟随系统",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.appearance, "light".to_string(), "浅色");
                        ui.selectable_value(&mut self.appearance, "dark".to_string(), "深色");
                        ui.selectable_value(&mut self.appearance, "system".to_string(), "跟随系统");
                    });
            });
        });
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("工作目录");
                ui.add(TextEdit::singleline(&mut self.work_dir_text).desired_width(420.0f32));
                if ui.button("选择文件夹…").clicked() {
                    self.choose_dir();
                }
                if ui.button("重新扫描").clicked() {
                    self.refresh_lists();
                }
            });
            ui.horizontal(|ui| {
                ui.label("选片清单");
                let combo_text = if self.selected_list.is_empty() {
                    self.list_names.first().cloned().unwrap_or_default()
                } else {
                    self.selected_list.clone()
                };
                ComboBox::from_id_salt("list")
                    .selected_text(combo_text)
                    .show_ui(ui, |ui| {
                        for name in &self.list_names {
                            let name = name.clone();
                            if ui
                                .selectable_value(&mut self.selected_list, name.clone(), name.clone())
                                .clicked()
                            {
                                let _ = self.tx.send(WorkerCommand::UseListName(name));
                            }
                        }
                    });
                if ui.button("浏览…").clicked() {
                    self.browse_list();
                }
            });
            ui.horizontal(|ui| {
                let mut extract = self.settings.extract_videos;
                let mut fallback = self.settings.fallback_by_time;
                let mut write_report = self.settings.write_report;
                let mut auto_update = self.settings.auto_update;
                ui.checkbox(&mut extract, "把视频提取到「视频」文件夹");
                ui.checkbox(&mut fallback, "文件名对不上时用拍摄时间兜底");
                ui.checkbox(&mut write_report, "搬运后写出整理报告");
                ui.checkbox(&mut auto_update, "自动检查更新");
                let check_enabled = !self.update.is_busy();
                if ui
                    .add_enabled(check_enabled, egui::Button::new("检查更新").small())
                    .clicked()
                {
                    self.on_manual_check();
                }
                if extract != self.settings.extract_videos
                    || fallback != self.settings.fallback_by_time
                    || write_report != self.settings.write_report
                {
                    self.settings.extract_videos = extract;
                    self.settings.fallback_by_time = fallback;
                    self.settings.write_report = write_report;
                    let _ = self.tx.send(WorkerCommand::SetOptions(
                        Some(extract),
                        Some(fallback),
                        Some(write_report),
                    ));
                }
                if auto_update != self.settings.auto_update {
                    self.settings.auto_update = auto_update;
                    self.settings.save(None);
                    let _ = self.tx.send(WorkerCommand::SetAutoUpdate(auto_update));
                }
            });
        });
    }

    fn render_tabs(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (tab, label) in [
                (Tab::Plan, "搬运清单"),
                (Tab::Issues, "需要留意"),
                (Tab::Summary, "摘要"),
                (Tab::Log, "日志"),
            ] {
                if ui.selectable_label(self.active_tab == tab, label).clicked() {
                    self.active_tab = tab;
                }
            }
        });
        match self.active_tab {
            Tab::Plan => self.render_plan(ui),
            Tab::Issues => self.render_issues(ui),
            Tab::Summary => self.render_summary(ui),
            Tab::Log => self.render_log(ui),
        }
    }

    fn render_plan(&self, ui: &mut egui::Ui) {
        let Some(plan) = &self.snapshot.plan else {
            return;
        };
        let available_height = ui.available_height();
        egui_extras::TableBuilder::new(ui)
            .max_scroll_height(plan_table_max_height(available_height))
            .column(egui_extras::Column::auto())
            .column(egui_extras::Column::auto())
            .column(egui_extras::Column::auto())
            .column(egui_extras::Column::remainder())
            .header(24.0f32, |mut row| {
                row.col(|ui| {
                    ui.label("分类");
                });
                row.col(|ui| {
                    ui.label("文件主干");
                });
                row.col(|ui| {
                    ui.label("文件");
                });
                row.col(|ui| {
                    ui.label("去向");
                });
            })
            .body(|mut body| {
                for action in &plan.actions {
                    body.row(26.0f32, |mut row| {
                        row.col(|ui| {
                            ui.label(
                                RichText::new(action.category.value())
                                    .color(self.palette.category_color(action.category)),
                            );
                        });
                        row.col(|ui| {
                            ui.label(&action.stem);
                        });
                        row.col(|ui| {
                            ui.label(path_name(&action.source));
                        });
                        row.col(|ui| {
                            ui.label(
                                action.target.parent().map(path_name).unwrap_or_default(),
                            );
                        });
                    });
                }
            });
    }

    fn render_issues(&self, ui: &mut egui::Ui) {
        if let Some(result) = &self.snapshot.result {
            if !result.failed.is_empty() {
                let lines = failed_issue_lines(result);
                render_issue_lines_with_scroll(ui, &lines);
                return;
            }
        }
        let lines = self
            .snapshot
            .plan
            .as_ref()
            .map(issues_detail_lines)
            .unwrap_or_default();
        if lines.is_empty() {
            ui.label(ISSUES_EMPTY_LABEL);
        } else {
            render_issue_lines_with_scroll(ui, &lines);
        }
    }

    fn render_summary(&self, ui: &mut egui::Ui) {
        let Some(plan) = &self.snapshot.plan else {
            return;
        };
        let lines = summary_lines(plan, self.snapshot.result.as_ref());
        for line in &lines {
            ui.label(line);
        }
        if self.snapshot.result.is_some() {
            if let Some(report) = &self.snapshot.report_path {
                ui.label(format!("整理报告已写出：{}", report.display()));
            }
        } else {
            ui.label(format!(
                "预计搬运体积：{}",
                human_size(plan.total_bytes())
            ));
        }
        if !self.snapshot.report_error.is_empty() {
            ui.label(format!("整理报告写出失败：{}", self.snapshot.report_error));
        }
    }

    fn render_log(&self, ui: &mut egui::Ui) {
        if let Some(line) = log_header_line(&self.log_path, &self.log_error) {
            ui.label(line);
        }
        let lines = self.log_lines.lock().unwrap_or_else(|guard| guard.into_inner());
        ScrollArea::vertical().show(ui, |ui| {
            for line in &*lines {
                ui.monospace(line);
            }
        });
    }

    fn render_action_bar(&mut self, ui: &mut egui::Ui) {
        ui.add_space(8.0f32);
        // 短暂 notice（如「已是最新版本」）优先显示，到期后回到搬运状态文案，互不覆盖。
        let status_label = self
            .notice
            .as_ref()
            .map(|(text, _)| text.as_str())
            .unwrap_or(self.status_text.as_str());
        ui.label(RichText::new(status_label).color(self.palette.muted));
        ui.add(egui::ProgressBar::new(self.progress).show_percentage());
        ui.horizontal(|ui| {
            let preview_enabled = !self.busy && self.snapshot.can_preview();
            if ui
                .add_enabled(preview_enabled, egui::Button::new("预览"))
                .clicked()
            {
                self.on_preview();
            }
            let run_enabled = !self.busy && self.snapshot.can_run();
            if ui
                .add_enabled(run_enabled, egui::Button::new("开始搬运"))
                .clicked()
            {
                self.on_run_confirm();
            }
            if ui
                .add_enabled(self.busy, egui::Button::new("取消"))
                .clicked()
            {
                self.cancel.store(true, Ordering::SeqCst);
                self.status_text = "正在取消……".to_string();
            }
            let report_enabled = !self.busy && self.snapshot.can_report();
            if ui
                .add_enabled(report_enabled, egui::Button::new("导出报告"))
                .clicked()
            {
                self.on_export_report();
            }
            if ui.button("打开工作目录").clicked() {
                self.open_work_dir();
            }
        });
    }

    fn choose_dir(&mut self) {
        if self.busy {
            return;
        }
        let initial = if self.work_dir_text.trim().is_empty() {
            executable_dir()
        } else {
            PathBuf::from(&self.work_dir_text)
        };
        let picked = rfd::FileDialog::new()
            .set_title("选择工作目录")
            .set_directory(&initial)
            .pick_folder();
        if let Some(root) = picked {
            self.work_dir_text = root.display().to_string();
            self.refresh_lists();
        }
    }

    fn refresh_lists(&mut self) {
        if self.busy {
            return;
        }
        let raw = self.work_dir_text.trim().to_string();
        if raw.is_empty() {
            self.status_text = "请先选择工作目录".to_string();
            return;
        }
        let _ = self.tx.send(WorkerCommand::OpenWorkDir(PathBuf::from(raw)));
    }

    fn browse_list(&mut self) {
        if self.busy {
            return;
        }
        let initial = self.snapshot.work_root.clone().unwrap_or_else(executable_dir);
        let picked = rfd::FileDialog::new()
            .set_title("选择选片清单")
            .set_directory(&initial)
            .add_filter("CSV 选片清单", &["csv"])
            .add_filter("所有文件", &["*"])
            .pick_file();
        if let Some(path) = picked {
            let _ = self.tx.send(WorkerCommand::UseList(path));
        }
    }

    fn on_preview(&mut self) {
        if self.busy {
            return;
        }
        if !self.snapshot.can_preview() {
            self.info_text = "请先选择工作目录和选片清单。".to_string();
            self.info_open = true;
            return;
        }
        self.busy = true;
        self.progress = 0.0f32;
        self.status_text = "正在扫描并比对清单……".to_string();
        let _ = self.tx.send(WorkerCommand::Preview);
    }

    fn on_run_confirm(&mut self) {
        if self.busy {
            return;
        }
        let Some(plan) = &self.snapshot.plan else {
            return;
        };
        let mut detail = String::new();
        for (category, (groups, files)) in plan.counts_by_category() {
            detail.push_str(&format!(
                "  {}：{} 群 / {} 个文件\n",
                category.value(),
                groups,
                files
            ));
        }
        self.run_question = format!(
            "即将搬运 {} 个文件：\n{}\n\n文件只搬运、不删除、不覆盖；已就位或重名的会被跳过。\n确定现在执行吗？",
            plan.total_files(),
            detail
        );
        self.confirm_run = true;
    }

    fn start_run(&mut self) {
        self.cancel.store(false, Ordering::SeqCst);
        self.busy = true;
        self.progress = 0.0f32;
        self.status_text = "正在搬运……".to_string();
        let _ = self.tx.send(WorkerCommand::Run);
    }

    fn on_export_report(&mut self) {
        if self.busy {
            return;
        }
        let Some(plan) = &self.snapshot.plan else {
            return;
        };
        let default_stem = plan
            .list_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("报告");
        let picked = rfd::FileDialog::new()
            .set_title("导出整理报告")
            .set_directory(&plan.work_root)
            .set_file_name(format!("整理报告_{default_stem}.csv"))
            .add_filter("CSV 文件", &["csv"])
            .save_file();
        if let Some(path) = picked {
            let _ = self.tx.send(WorkerCommand::ExportReport(Some(path)));
        }
    }

    fn open_work_dir(&mut self) {
        let Some(target) = &self.snapshot.work_root else {
            self.info_text = "还没有可打开的工作目录。".to_string();
            self.info_open = true;
            return;
        };
        if !path_is_dir(target) {
            self.info_text = "还没有可打开的工作目录。".to_string();
            self.info_open = true;
            return;
        }
        let _ = std::process::Command::new("explorer").arg(target).spawn();
    }

    /// 更新弹窗：发现新版本 / 下载进度 / 失败 / 已就绪替换（issue #54 plan 6、7）。
    fn render_update_dialogs(&mut self, ctx: &egui::Context) {
        match self.update.state.clone() {
            UpdateState::Available(info) => self.render_update_available(ctx, info),
            UpdateState::Downloading {
                info,
                received,
                total,
            } => self.render_update_downloading(ctx, &info, received, total),
            UpdateState::Failed {
                message,
                cached,
                manual,
            } if manual => self.render_update_failed(ctx, &message, cached),
            UpdateState::Failed { .. } => {}
            UpdateState::ReadyToInstall {
                info,
                downloaded_path,
            } => self.handle_ready_to_install(ctx, info, downloaded_path),
            UpdateState::Idle | UpdateState::Checking => {}
        }
    }

    fn render_update_available(&mut self, ctx: &egui::Context, info: UpdateInfo) {
        let mut open = true;
        let mut close_requested = false;
        Window::new(format!("发现新版本 v{}", info.version))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("新版本：{}（{}）", info.version, info.tag)).strong(),
                );
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        ui.label(if info.notes.trim().is_empty() {
                            "（无更新说明）"
                        } else {
                            &info.notes
                        });
                    });
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("稍后").clicked() {
                        close_requested = true;
                    }
                    if ui.button("立即更新").clicked() {
                        self.update.download(info.clone());
                    }
                });
            });
        if close_requested {
            open = false;
        }
        if !open {
            // 稍后关闭不下载；缓存保留，可从「检查更新」按钮重开。
            self.update.state = UpdateState::Idle;
        }
    }

    fn render_update_downloading(
        &self,
        ctx: &egui::Context,
        info: &UpdateInfo,
        received: u64,
        total: u64,
    ) {
        let ratio = if total > 0 {
            received as f32 / total as f32
        } else {
            0.0
        };
        Window::new(format!("正在下载 v{}", info.version))
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add(egui::ProgressBar::new(ratio).show_percentage());
                ui.label(format!("{} / {} 字节", received, total));
                ui.label(
                    RichText::new("下载完成后自动校验；校验期间请勿关闭程序。")
                        .color(self.palette.muted),
                );
            });
    }

    fn render_update_failed(
        &mut self,
        ctx: &egui::Context,
        message: &str,
        cached: Option<UpdateInfo>,
    ) {
        let mut open = true;
        let mut close_requested = false;
        Window::new("更新失败")
            .open(&mut open)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(message);
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("手动下载：{}", update_ui::RELEASES_URL))
                        .color(self.palette.muted),
                );
                ui.horizontal(|ui| {
                    if ui.button("关闭").clicked() {
                        close_requested = true;
                    }
                    if cached.is_some() && ui.button("重新检查").clicked() {
                        self.on_manual_check();
                    }
                });
            });
        if close_requested {
            open = false;
        }
        if !open {
            self.update.state = match cached {
                Some(info) => UpdateState::Available(info),
                None => UpdateState::Idle,
            };
        }
    }

    /// 已校验下载完成：准备本地替换（清理残留 `.new`、复制资产、写 BOM 脚本、拉起助手），
    /// 成功后保存配置并关闭视口；目录不可写 / 写 `.new` 失败则在弹窗显示原因、已校验文件
    /// 绝对路径与 Releases 地址（plan 7）。
    fn handle_ready_to_install(
        &mut self,
        ctx: &egui::Context,
        info: UpdateInfo,
        downloaded_path: PathBuf,
    ) {
        // 一次性守卫：助手已拉起后，关闭前再渲染一帧也不重复准备 / 拉起。
        if self.update.install_started {
            return;
        }
        let current_exe = std::env::current_exe()
            .unwrap_or_else(|_| PathBuf::from("SiungoPhotoMoving.exe"));
        let failure = |err: String| UpdateState::Failed {
            message: format!(
                "{err}\n已校验安装包：{}\n手动下载：{}",
                downloaded_path.display(),
                update_ui::RELEASES_URL
            ),
            cached: Some(info),
            manual: true,
        };
        match prepare_replace(&current_exe, &downloaded_path) {
            Ok(script) => match launch_helper(&script) {
                Ok(()) => {
                    self.update.mark_install_started();
                    self.settings.save(None);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Err(err) => self.update.state = failure(err.to_string()),
            },
            Err(err) => self.update.state = failure(err),
        }
    }

    fn render_dialogs(&mut self, ctx: &egui::Context) {
        // 确认执行
        let mut open = self.confirm_run;
        let mut close_requested = false;
        if open {
            Window::new("确认执行")
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(&self.run_question);
                    ui.horizontal(|ui| {
                        if ui.button("取消").clicked() {
                            close_requested = true;
                        }
                        if ui.button("确认并继续").clicked() {
                            close_requested = true;
                            self.start_run();
                        }
                    });
                });
        }
        if close_requested {
            open = false;
        }
        self.confirm_run = open;

        // 未识别状态归属弹窗：先把弹窗数据取到本地，避免 `self` 同时被多处借用。
        let mut open = self.mapping_open;
        let mut close_requested = false;
        let mut dialog = self.mapping.take();
        if let Some(dialog) = dialog.as_mut() {
            Window::new("需要确认状态含义")
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(RichText::new("清单里有程序不认识的状态取值").strong());
                    ui.label(
                        RichText::new("请指定它们各属于哪一类，程序不会自己猜。")
                            .color(self.palette.muted),
                    );
                    for value in &dialog.unknown {
                        ui.horizontal(|ui| {
                            ui.label(format!("「{}」", value));
                            let current = dialog.selected[value];
                            ComboBox::from_id_salt(format!("map-{value}"))
                                .selected_text(current.value())
                                .show_ui(ui, |ui| {
                                    for choice in CHOICES {
                                        if let Some(category) = dialog.selected.get_mut(value) {
                                            ui.selectable_value(category, choice, choice.value());
                                        }
                                    }
                                });
                        });
                    }
                    ui.horizontal(|ui| {
                        if ui.button("取消").clicked() {
                            close_requested = true;
                            let _ = self.tx.send(WorkerCommand::CancelStatusMapping);
                        }
                        if ui.button("确认并继续").clicked() {
                            close_requested = true;
                            let mapping = dialog.selected.clone();
                            self.busy = true;
                            let _ = self
                                .tx
                                .send(WorkerCommand::ApplyMappingAndPreview(mapping));
                        }
                    });
                });
        }
        if close_requested {
            open = false;
        }
        if open {
            self.mapping = dialog;
        }
        self.mapping_open = open;

        // 列映射弹窗：先把弹窗数据取到本地，避免 `self` 同时被多处借用。
        let mut open = self.column_mapping_open;
        let mut close_requested = false;
        let mut dialog = self.column_mapping.take();
        if let Some(dialog) = dialog.as_mut() {
            Window::new("列映射")
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(RichText::new("清单里有程序不认识的表头").strong());
                    ui.label(
                        RichText::new("请指定哪一列是文件名、哪一列是状态，程序不会自己猜。")
                            .color(self.palette.muted),
                    );
                    ui.horizontal(|ui| {
                        ui.label("文件名列");
                        ComboBox::from_id_salt("column-name")
                            .selected_text(
                                dialog.name_col.as_deref().unwrap_or("（未选择）"),
                            )
                            .show_ui(ui, |ui| {
                                for header in &dialog.headers {
                                    ui.selectable_value(
                                        &mut dialog.name_col,
                                        Some(header.clone()),
                                        header.clone(),
                                    );
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        ui.label("状态列");
                        ComboBox::from_id_salt("column-status")
                            .selected_text(
                                dialog.status_col.as_deref().unwrap_or("（未选择）"),
                            )
                            .show_ui(ui, |ui| {
                                for header in &dialog.headers {
                                    ui.selectable_value(
                                        &mut dialog.status_col,
                                        Some(header.clone()),
                                        header.clone(),
                                    );
                                }
                            });
                    });
                    ui.horizontal(|ui| {
                        if ui.button("取消").clicked() {
                            close_requested = true;
                        }
                        let confirm_enabled = dialog.to_overrides().is_some();
                        if ui
                            .add_enabled(confirm_enabled, egui::Button::new("确认并继续"))
                            .clicked()
                        {
                            close_requested = true;
                            if let Some(overrides) = dialog.to_overrides() {
                                self.busy = true;
                                let _ = self
                                    .tx
                                    .send(WorkerCommand::ApplyColumnMappingAndPreview(overrides));
                            }
                        }
                    });
                });
        }
        if close_requested {
            open = false;
        }
        if open {
            self.column_mapping = dialog;
        }
        self.column_mapping_open = open;

        // 错误弹窗
        let mut open = self.error_open;
        let mut close_requested = false;
        if open {
            Window::new(APP_DISPLAY_NAME)
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(&self.error_text);
                    ui.horizontal(|ui| {
                        if ui.button("确定").clicked() {
                            close_requested = true;
                        }
                    });
                });
        }
        if close_requested {
            open = false;
        }
        self.error_open = open;

        // 信息弹窗
        let mut open = self.info_open;
        let mut close_requested = false;
        if open {
            Window::new(APP_DISPLAY_NAME)
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(&self.info_text);
                    ui.horizontal(|ui| {
                        if ui.button("确定").clicked() {
                            close_requested = true;
                        }
                    });
                });
        }
        if close_requested {
            open = false;
        }
        self.info_open = open;

        self.render_update_dialogs(ctx);
    }
}

impl Drop for SiungoApp {
    fn drop(&mut self) {
        self.settings.save(None);
    }
}

impl eframe::App for SiungoApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events(ctx);
        self.drain_update_events(ctx);
        self.apply_appearance(ctx);
        self.sync_window_geometry(ctx);
        self.schedule_auto_check(ctx);
        self.expire_notice(ctx);
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.vertical(|ui| {
                self.render_header(ui);
                self.render_settings(ui);
                self.render_tabs(ui);
                self.render_action_bar(ui);
            });
        });
        self.render_dialogs(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::Palette;

    fn snapshot_with_root(root: Option<PathBuf>) -> Snapshot {
        Snapshot {
            work_root: root,
            list_path: None,
            list_options: Vec::new(),
            status: String::new(),
            plan: None,
            result: None,
            status_mapping: BTreeMap::new(),
            column_overrides: BTreeMap::new(),
            report_path: None,
            report_error: String::new(),
            plan_spent: false,
        }
    }

    #[test]
    fn appearance_resolves_light_dark_system() {
        assert!(Palette::for_appearance("dark", false).dark);
        assert!(!Palette::for_appearance("light", true).dark);
        assert!(Palette::for_appearance("system", true).dark);
        assert!(!Palette::for_appearance("system", false).dark);
    }

    #[test]
    fn mapping_dialog_defaults_unknown_to_keep() {
        let dialog = MappingDialog::new(vec!["待定".to_string(), "再看看".to_string()]);
        assert_eq!(dialog.selected["待定"], Category::Keep);
        assert_eq!(dialog.selected["再看看"], Category::Keep);
    }

    #[test]
    fn plan_table_reserves_action_bar_height() {
        // 视口剩余高度充足时，表格高度须为底部操作栏预留位置，不超出剩余高度。
        let tall = plan_table_max_height(600.0);
        assert!(tall <= 600.0 - ACTION_BAR_RESERVED_HEIGHT + 1.0);
        // 视口很窄时保底最小可见高度，表格不至于被压成一条。
        let tiny = plan_table_max_height(20.0);
        assert_eq!(tiny, PLAN_TABLE_MIN_HEIGHT);
    }

    /// issue #69：「需要留意」页签 80+ 条提示时，提示区必须被限制在可用高度内
    /// 内部滚动，其后的底部操作栏按钮不得被挤出窗口（1040×780 / 900×660 两档窗口）。
    #[test]
    fn issues_tab_scroll_area_keeps_action_bar_visible() {
        use egui::{pos2, vec2, CentralPanel, RawInput, Rect};
        for (width, height) in [(1040.0f32, 780.0f32), (900.0f32, 660.0f32)] {
            let ctx = egui::Context::default();
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height));
            let raw = RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let lines: Vec<String> = (0..80)
                .map(|i| format!("[{i}] GHO_{i:04}.JPG：清单里有这一行，但扫描范围内没有对应素材"))
                .collect();
            let mut button_bottom = f32::NAN;
            let mut scroll_height = f32::NAN;
            let mut available_at_entry = f32::NAN;
            for _ in 0..2 {
                let _ = ctx.run(raw.clone(), |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.vertical(|ui| {
                            // 与 update() 同结构：render_header / render_settings / render_tabs 占位。
                            ui.label("选片整理");
                            ui.separator();
                            ui.label("工作目录 [选择文件夹…]");
                            ui.horizontal(|ui| {
                                let _ = ui.selectable_label(false, "搬运清单");
                                let _ = ui.selectable_label(true, "需要留意");
                                let _ = ui.selectable_label(false, "摘要");
                                let _ = ui.selectable_label(false, "日志");
                            });
                            available_at_entry = ui.available_height();
                            let scroll = render_issue_lines_with_scroll(ui, &lines);
                            scroll_height = scroll.height();
                            let button = ui.button("开始搬运");
                            button_bottom = button.rect.bottom();
                        });
                    });
                });
            }
            let height_cap = plan_table_max_height(available_at_entry);
            assert!(
                scroll_height <= height_cap + 1.0,
                "窗口 {width}×{height}：提示区高度 {scroll_height:.1} 超出滚动上限 {height_cap:.1}"
            );
            assert!(
                button_bottom <= height + 1.0,
                "窗口 {width}×{height}：80 条提示后操作栏按钮底边 y={button_bottom:.1} 超出窗口高度 {height:.1}，操作栏被挤出窗口"
            );
        }
    }

    /// issue #76：失败记录分支（`result.failed` 非空）——标题与 `  {source}｜{detail}`
    /// 记录行的文本/顺序不变；多条失败记录时提示区限高，其后操作栏按钮在两档窗口内不被挤出。
    #[test]
    fn issues_tab_failed_records_layout_text_and_order() {
        use egui::{pos2, vec2, CentralPanel, RawInput, Rect};
        use siungo_core::domain::{Category, ExecutionResult, MoveRecord, Outcome};

        let records: Vec<MoveRecord> = (0..60)
            .map(|i| MoveRecord {
                stem: format!("IMG_{i:04}"),
                category: Category::Retouch,
                source: PathBuf::from(format!(r"D:\photos\IMG_{i:04}.JPG")),
                target: PathBuf::from(format!(r"D:\out\精修\IMG_{i:04}.JPG")),
                outcome: Outcome::Failed,
                detail: format!("失败原因 {i}：目标目录不可写"),
            })
            .collect();
        let result = ExecutionResult {
            moved: Vec::new(),
            failed: records,
            skipped: Vec::new(),
            cancelled: false,
            started_at: String::new(),
            finished_at: String::new(),
        };

        // 文本与顺序断言命中生产函数 `failed_issue_lines`：首行标题，其后按快照顺序。
        let lines = failed_issue_lines(&result);
        assert_eq!(lines.len(), result.failed.len() + 1);
        assert_eq!(lines[0], "以下文件搬运失败，仍留在原处：");
        for (i, record) in result.failed.iter().enumerate() {
            assert_eq!(
                lines[i + 1],
                format!("  {}｜{}", record.source.display(), record.detail)
            );
        }

        for (width, height) in [(1040.0f32, 780.0f32), (900.0f32, 660.0f32)] {
            let ctx = egui::Context::default();
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height));
            let raw = RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut button_bottom = f32::NAN;
            let mut scroll_height = f32::NAN;
            let mut available_at_entry = f32::NAN;
            for _ in 0..2 {
                let _ = ctx.run(raw.clone(), |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.vertical(|ui| {
                            ui.label("选片整理");
                            ui.separator();
                            ui.label("工作目录 [选择文件夹…]");
                            ui.horizontal(|ui| {
                                let _ = ui.selectable_label(false, "搬运清单");
                                let _ = ui.selectable_label(true, "需要留意");
                                let _ = ui.selectable_label(false, "摘要");
                                let _ = ui.selectable_label(false, "日志");
                            });
                            available_at_entry = ui.available_height();
                            let scroll = render_issue_lines_with_scroll(ui, &lines);
                            scroll_height = scroll.height();
                            let button = ui.button("开始搬运");
                            button_bottom = button.rect.bottom();
                        });
                    });
                });
            }
            let height_cap = plan_table_max_height(available_at_entry);
            assert!(
                scroll_height <= height_cap + 1.0,
                "窗口 {width}×{height}：失败记录提示区高度 {scroll_height:.1} 超出滚动上限 {height_cap:.1}"
            );
            assert!(
                button_bottom <= height + 1.0,
                "窗口 {width}×{height}：失败记录后操作栏按钮底边 y={button_bottom:.1} 超出窗口高度 {height:.1}，操作栏被挤出窗口"
            );
        }
    }

    /// issue #76：空提示分支——`plan` 无明细行时显示「没有需要特别留意的事项。」，
    /// 文案与操作栏按钮在两档窗口内布局不越界。
    #[test]
    fn issues_tab_empty_state_label_and_layout() {
        use egui::{pos2, vec2, CentralPanel, RawInput, Rect};
        use siungo_core::domain::MovePlan;

        // 与 render_issues 空分支同口径：plan 为 None 时明细行默认为空。
        let lines: Vec<String> = None::<&MovePlan>.map(issues_detail_lines).unwrap_or_default();
        assert!(lines.is_empty());
        assert_eq!(ISSUES_EMPTY_LABEL, "没有需要特别留意的事项。");

        for (width, height) in [(1040.0f32, 780.0f32), (900.0f32, 660.0f32)] {
            let ctx = egui::Context::default();
            let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height));
            let raw = RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut button_bottom = f32::NAN;
            let mut label_bottom = f32::NAN;
            for _ in 0..2 {
                let _ = ctx.run(raw.clone(), |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.vertical(|ui| {
                            ui.label("选片整理");
                            ui.separator();
                            ui.label("工作目录 [选择文件夹…]");
                            ui.horizontal(|ui| {
                                let _ = ui.selectable_label(false, "搬运清单");
                                let _ = ui.selectable_label(true, "需要留意");
                                let _ = ui.selectable_label(false, "摘要");
                                let _ = ui.selectable_label(false, "日志");
                            });
                            let label = ui.label(ISSUES_EMPTY_LABEL);
                            label_bottom = label.rect.bottom();
                            let button = ui.button("开始搬运");
                            button_bottom = button.rect.bottom();
                        });
                    });
                });
            }
            assert!(
                label_bottom <= height + 1.0,
                "窗口 {width}×{height}：空状态文案底边 y={label_bottom:.1} 超出窗口高度 {height:.1}"
            );
            assert!(
                button_bottom <= height + 1.0,
                "窗口 {width}×{height}：空状态后操作栏按钮底边 y={button_bottom:.1} 超出窗口高度 {height:.1}，操作栏被挤出窗口"
            );
        }
    }

    // ------------------------------------------------ 窗口几何持久化（issue #34）

    #[test]
    fn geometry_roundtrip_normal_window() {
        let stored = PersistedGeometry {
            maximized: false,
            inner: Some((1200.0, 900.0)),
            pos: Some((120.0, 60.0)),
        };
        let encoded = encode_window_geometry(&stored);
        let parsed = parse_window_geometry(&encoded).expect("合法普通窗口几何应可解析");
        assert_eq!(parsed, stored);
    }

    #[test]
    fn geometry_roundtrip_maximized_omits_inner_and_pos() {
        let stored = PersistedGeometry {
            maximized: true,
            inner: None,
            pos: None,
        };
        let encoded = encode_window_geometry(&stored);
        assert!(!encoded.contains("inner="));
        assert!(!encoded.contains("pos="));
        let parsed = parse_window_geometry(&encoded).expect("最大化几何应可解析");
        assert_eq!(parsed, stored);
    }

    #[test]
    fn geometry_invalid_inputs_fall_back_to_none() {
        for raw in [
            "",
            "   ",
            "garbage",
            "inner=abcx900",
            "inner=1200xabc",
            "inner=1200x900x1",
            "inner=400x300",      // 低于最小内尺寸 900×660
            "inner=900x600",      // 高度低于最小内尺寸
            "inner=NaNx900",
            "inner=1200xInfinity",
            "pos=-50x60",
            "max=3",
        ] {
            assert_eq!(parse_window_geometry(raw), None, "非法几何应回退 None：{raw}");
        }
    }

    #[test]
    fn geometry_default_and_partial_normal() {
        // 只有 maximized=0、无 inner/pos 时，解析为默认普通窗口（回退默认尺寸由 builder 处理）。
        let parsed = parse_window_geometry("max=0").expect("max=0 可识别");
        assert!(!parsed.maximized);
        assert_eq!(parsed.inner, None);
        assert_eq!(parsed.pos, None);
    }

    #[test]
    fn apply_builder_uses_persisted_geometry() {
        let maximized = egui::ViewportBuilder::default();
        let maximized = apply_persisted_geometry(
            maximized,
            Some(&PersistedGeometry { maximized: true, inner: None, pos: None }),
        );
        assert_eq!(maximized.maximized, Some(true));

        let normal = egui::ViewportBuilder::default();
        let normal = apply_persisted_geometry(
            normal,
            Some(&PersistedGeometry { maximized: false, inner: Some((1200.0, 900.0)), pos: Some((120.0, 60.0)) }),
        );
        assert_eq!(normal.inner_size, Some(egui::Vec2::new(1200.0, 900.0)));
        assert_eq!(normal.position, Some(egui::Pos2::new(120.0, 60.0)));

        // 无持久化几何：回退默认内尺寸。
        let fallback = apply_persisted_geometry(egui::ViewportBuilder::default(), None);
        assert_eq!(fallback.inner_size, Some(egui::Vec2::new(DEFAULT_INNER_SIZE[0], DEFAULT_INNER_SIZE[1])));
    }

    #[test]
    fn viewport_to_geometry_skips_minimized_fullscreen_and_keeps_maximized() {
        let maximized = egui::ViewportInfo { maximized: Some(true), ..Default::default() };
        assert_eq!(
            geometry_from_viewport(&maximized),
            Some(PersistedGeometry { maximized: true, inner: None, pos: None }),
        );

        let minimized = egui::ViewportInfo { minimized: Some(true), maximized: Some(true), ..Default::default() };
        assert_eq!(geometry_from_viewport(&minimized), None);

        let fullscreen = egui::ViewportInfo { fullscreen: Some(true), ..Default::default() };
        assert_eq!(geometry_from_viewport(&fullscreen), None);
    }

    /// issue #33：快照带有效工作目录时，`settings.last_work_dir` 要同步为该目录。
    #[test]
    fn last_work_dir_follows_snapshot_root_when_present() {
        let mut settings = AppConfig::default();
        let root = PathBuf::from("W:/某次拍摄/A");
        sync_last_work_dir(&mut settings, &snapshot_with_root(Some(root.clone())));
        assert_eq!(settings.last_work_dir, root.display().to_string());
    }

    /// issue #33：快照 `work_root` 为 None（目录未打开/打开失败）时，保留旧值，不写空值。
    #[test]
    fn last_work_dir_kept_when_snapshot_root_is_none() {
        let mut settings = AppConfig {
            last_work_dir: "W:/旧目录".to_string(),
            ..AppConfig::default()
        };
        sync_last_work_dir(&mut settings, &snapshot_with_root(None));
        assert_eq!(settings.last_work_dir, "W:/旧目录");
    }

    /// issue #33：快照同步后，切换主题 / 关闭程序保存 settings 时，
    /// `last_work_dir` 不得被陈旧配置覆盖为空串；落盘再读回应保留 A 目录。
    #[test]
    fn last_work_dir_survives_appearance_save_after_sync() {
        let root = PathBuf::from("W:/某次拍摄/A");
        let mut settings = AppConfig::default();
        sync_last_work_dir(&mut settings, &snapshot_with_root(Some(root.clone())));

        let dir = std::env::temp_dir().join(format!("siungo_app_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("config.json");
        settings.appearance = "dark".to_string();
        settings.save(Some(&path));
        let again = AppConfig::load(Some(&path));
        assert_eq!(again.last_work_dir, root.display().to_string());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn column_mapping_dialog_requires_both_columns() {
        let mut dialog = ColumnMappingDialog::new(vec!["照片编号".to_string(), "结论".to_string()]);
        assert!(dialog.to_overrides().is_none());

        dialog.name_col = Some("照片编号".to_string());
        assert!(dialog.to_overrides().is_none());

        dialog.status_col = Some("结论".to_string());
        let overrides = dialog.to_overrides().unwrap();
        assert_eq!(overrides["name"], "照片编号");
        assert_eq!(overrides["status"], "结论");
    }

    // ------------------------------------------------ 后台任务完成后自动刷新（issue #35）

    #[test]
    fn worker_send_event_requests_repaint_without_user_input() {
        use crate::worker::{send_event, UiEvent};
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;

        let ctx = egui::Context::default();
        let wakeups = Arc::new(AtomicUsize::new(0));
        {
            let wakeups = wakeups.clone();
            ctx.set_request_repaint_callback(move |_info| {
                wakeups.fetch_add(1, Ordering::SeqCst);
            });
        }
        let (tx, rx) = std::sync::mpsc::channel::<UiEvent>();
        send_event(&ctx, &tx, UiEvent::Error("tdd repaint".to_string()));
        assert!(wakeups.load(Ordering::SeqCst) >= 1);
        assert!(rx.try_recv().is_ok());
    }

    // ------------------------------------------------ 自动更新开关同步（issue #54）

    /// 不写真实配置的流水线替身（仅用于让 `set_auto_update` 落盘走临时路径）。
    struct StubPipeline;
    impl siungo_core::session::Pipeline for StubPipeline {
        fn check_root(&self, _: &siungo_core::layout::WorkLayout) -> Result<(), siungo_core::errors::SiungoError> {
            Err(siungo_core::errors::SiungoError::Other("stub".into()))
        }
        fn list_csv(&self, _: &siungo_core::layout::WorkLayout) -> Vec<PathBuf> {
            Vec::new()
        }
        fn scan(&self, _: &siungo_core::layout::WorkLayout) -> Result<siungo_core::layout::ScanResult, siungo_core::errors::SiungoError> {
            Err(siungo_core::errors::SiungoError::Other("stub".into()))
        }
        fn prepare(
            &self,
            _: &siungo_core::layout::ScanResult,
            _: &std::path::Path,
            _: &BTreeMap<String, siungo_core::domain::Category>,
            _: &BTreeMap<String, String>,
        ) -> Result<siungo_core::workflow::Task, siungo_core::errors::SiungoError> {
            Err(siungo_core::errors::SiungoError::Other("stub".into()))
        }
        fn plan(
            &self,
            _: &siungo_core::workflow::Task,
            _: siungo_core::planner::PlanOptions,
        ) -> Result<siungo_core::domain::MovePlan, siungo_core::errors::SiungoError> {
            Err(siungo_core::errors::SiungoError::Other("stub".into()))
        }
        fn execute(
            &self,
            _: &siungo_core::domain::MovePlan,
            _: Option<&dyn siungo_core::executor::Cancel>,
            _: Option<&mut siungo_core::executor::ProgressHandler>,
        ) -> siungo_core::domain::ExecutionResult {
            siungo_core::domain::ExecutionResult::default()
        }
        fn write_report(
            &self,
            _: &siungo_core::domain::MovePlan,
            _: Option<&siungo_core::domain::ExecutionResult>,
            _: Option<&std::path::Path>,
        ) -> Result<PathBuf, siungo_core::errors::SiungoError> {
            Err(siungo_core::errors::SiungoError::Other("stub".into()))
        }
        fn save_config(&self, _: &AppConfig) {}
    }

    /// UI 改开关 → worker 副本经 `set_auto_update` 同步；落盘再读回，值不被旧配置写回（issue #54 plan 8）。
    #[test]
    fn auto_update_survives_session_sync_and_reload() {
        let settings = AppConfig::default();
        assert!(settings.auto_update);
        let mut session = siungo_core::session::TaskSession::with_pipeline(settings, Box::new(StubPipeline));

        let _ = session.set_auto_update(true);
        assert!(session.settings().auto_update);

        let dir = std::env::temp_dir().join(format!("siungo_app_54_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("config.json");
        session.settings().save(Some(&path));
        let again = AppConfig::load(Some(&path));
        assert!(again.auto_update);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// issue #94：日志成功落盘时，页签顶部状态行显示日志文件路径。
    #[test]
    fn log_header_line_shows_path_when_log_persisted() {
        let path = PathBuf::from("C:\\logs\\20261231_120000.log");
        let line = log_header_line(&Some(path.clone()), &None);
        assert_eq!(
            line.as_deref(),
            Some("本次运行日志：C:\\logs\\20261231_120000.log")
        );
    }

    /// issue #94：日志未落盘（目录不可写 / 权限被拒等）时，页签顶部状态行显示失败原因，
    /// 不再只有内存缓冲而无任何告警。
    #[test]
    fn log_header_line_shows_reason_when_log_not_persisted() {
        let err = "Access to the path is denied.".to_string();
        let line = log_header_line(&None, &Some(err.clone()))
            .expect("未落盘时应显示告警行");
        assert!(line.contains("本次运行日志未能写入文件："));
        assert!(line.contains("Access to the path is denied."));
    }

    /// issue #94：路径与原因都缺失的防御分支，顶部状态行为 `None`。
    #[test]
    fn log_header_line_is_none_without_path_or_reason() {
        assert_eq!(log_header_line(&None, &None), None);
    }
}
