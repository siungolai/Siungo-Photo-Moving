//! 选片整理桌面界面入口。
//!
//! 界面只做「画快照、转发动作」；扫描、解析、出计划、搬运、报告等规则全部在
//! `siungo_core`（对应 ADR 0003：界面不拥有规则）。

// 仅 Windows release 链接为 GUI 子系统：双击启动不弹控制台终端窗口（issue #84）。
// debug 构建保留 console 子系统便于本地调试输出；非 Windows 目标不展开该属性。
#![cfg_attr(windows, cfg_attr(not(debug_assertions), windows_subsystem = "windows"))]

mod app;
mod fonts;
mod logging;
mod palette;
mod update_ui;
mod worker;

fn main() -> eframe::Result<()> {
    let log_buffer = logging::shared_buffer();
    let log_init = logging::init(log_buffer.clone());

    log::info!(
        "选片整理 v{} 启动",
        env!("CARGO_PKG_VERSION")
    );

    let native_options = app::native_options();
    eframe::run_native(
        "选片整理 · Siungo Photo Moving",
        native_options,
        Box::new(|cc| {
            Ok(Box::new(app::SiungoApp::new(
                cc,
                log_buffer,
                log_init.path,
                log_init.error,
            )))
        }),
    )
}
