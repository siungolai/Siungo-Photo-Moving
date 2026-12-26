//! 独立于搬运 worker 的更新检查 / 下载后台线程与界面状态机（issue #54）。
//!
//! 搬运线程只处理扫描 / 计划 / 执行 / 报告；更新检查与下载走本模块自己的线程，
//! 15 MB 量级的下载不会阻塞搬运命令。规则（版本比较、Release 解析、下载校验、
//! 替换脚本生成）全部在 `siungo_core::update`，本模块只做线程编排、事件转发与
//! 本地替换前的文件准备。
//!
//! 测试中的网络用例只连 `127.0.0.1` 回环端口，不访问外网。

use siungo_core::update::{
    build_replace_script, check_update, download_and_verify, UpdateInfo, ASSET_NAME,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// 环境变量名：存在且非空时覆盖默认 GitHub 更新源（真机测试指向本地 mock）；
/// 不写配置、不进界面。
pub const FEED_URL_ENV: &str = "SIUNGO_UPDATE_FEED_URL";
/// Releases 地址（替换失败时给手动处理路径用）。
pub const RELEASES_URL: &str = "https://github.com/siungolai/Siungo-Photo-Moving/releases";
/// 启动后延迟多久触发一次自动检查。
pub const AUTO_CHECK_DELAY: Duration = Duration::from_secs(3);
/// 手动检查防抖窗口。
pub const MANUAL_DEBOUNCE: Duration = Duration::from_secs(60);
/// 「已是最新版本」状态栏提示保留时长。
pub const NOTICE_TTL: Duration = Duration::from_secs(4);
/// 下载临时目录名（位于 `%TEMP%`）。
pub const DOWNLOAD_DIR_NAME: &str = "SiungoPhotoMoving-update";
/// 待换入的新 exe 文件名（与当前 exe 同目录）。
pub const NEW_EXE_NAME: &str = "SiungoPhotoMoving.exe.new";
/// 旧 exe 备份文件名（替换脚本回滚用）。
pub const BACKUP_EXE_NAME: &str = "SiungoPhotoMoving.exe.old";

/// UI → 更新线程的命令。
#[derive(Debug, Clone)]
pub enum UpdateCommand {
    /// 检查更新；`manual=true` 为手动点击，`false` 为启动自动检查。
    Check { manual: bool },
    /// 下载已解析出的更新资产（含 SHA-256 校验）。
    Download { info: UpdateInfo },
}

/// 更新线程 → UI 的事件。
#[derive(Debug, Clone)]
pub enum UpdateEvent {
    /// 已开始检查（后台请求在途）。
    Checking,
    /// 已是最新；`manual` 与 [`UpdateCommand::Check::manual`] 对应。
    UpToDate { latest: String, manual: bool },
    /// 发现可用更新。
    Available { info: UpdateInfo, manual: bool },
    /// 下载进度：(已下载字节, 总字节)。
    Progress { received: u64, total: u64 },
    /// 检查或下载失败；`manual` 决定 UI 弹窗还是只记日志。
    DownloadFailed { message: String, manual: bool },
    /// 资产已下载并通过校验，待 UI 准备本地替换。
    ReadyToInstall { info: UpdateInfo, downloaded_path: PathBuf },
}

/// 界面更新状态机。
#[derive(Debug, Clone, PartialEq, Default)]
pub enum UpdateState {
    /// 空闲（无在途任务）。
    #[default]
    Idle,
    /// 检查请求在途。
    Checking,
    /// 已发现可用更新，等待用户确认。
    Available(siungo_core::update::UpdateInfo),
    /// 下载 / 校验在途（不可关闭弹窗）。
    Downloading {
        info: siungo_core::update::UpdateInfo,
        received: u64,
        total: u64,
    },
    /// 上一次检查 / 下载失败；`cached` 为此前缓存的可用更新（可重开弹窗）。
    Failed {
        message: String,
        cached: Option<siungo_core::update::UpdateInfo>,
    },
    /// 已校验下载完成，等待 UI 执行替换前准备。
    ReadyToInstall {
        info: siungo_core::update::UpdateInfo,
        downloaded_path: PathBuf,
    },
}

/// 环境变量覆盖源；未设置或为空时返回 `None`（走 core 默认 GitHub 源）。
pub fn feed_url_override() -> Option<String> {
    match std::env::var(FEED_URL_ENV) {
        Ok(value) if !value.trim().is_empty() => Some(value.trim().to_string()),
        _ => None,
    }
}

/// 启动自动检查是否到期：仅当开关开启、尚未触发过、且已过延迟窗口时为真。
pub fn auto_check_due(auto_update: bool, triggered: bool, elapsed: Duration) -> bool {
    auto_update && !triggered && elapsed >= AUTO_CHECK_DELAY
}

/// 距上次检查是否仍在防抖窗口内（无历史检查时不防抖）。
pub fn within_debounce(last: Option<Instant>, now: Instant, window: Duration) -> bool {
    match last {
        Some(at) => now.duration_since(at) < window,
        None => false,
    }
}

/// 状态栏提示是否已过保留时长。
pub fn notice_expired(noticed_at: Instant, now: Instant, ttl: Duration) -> bool {
    now.duration_since(noticed_at) >= ttl
}

/// 下载临时目录（`%TEMP%\SiungoPhotoMoving-update`）。
pub fn download_dir() -> PathBuf {
    std::env::temp_dir().join(DOWNLOAD_DIR_NAME)
}

/// 更新控制器：持有后台线程通道、界面状态与防抖 / 启动时刻。
pub struct UpdateController {
    tx: Sender<UpdateCommand>,
    rx: Receiver<UpdateEvent>,
    /// 当前界面状态（供 app 渲染弹窗）。
    pub state: UpdateState,
    /// 上次检查完成时刻（手动防抖用）。
    pub last_check: Option<Instant>,
    /// 缓存的可用更新（下载失败 / 关闭弹窗后可直接重开）。
    pub cached: Option<siungo_core::update::UpdateInfo>,
    /// 启动自动检查是否已触发过（运行期不重复排程）。
    pub auto_check_triggered: bool,
    started: Instant,
}

impl UpdateController {
    /// 拉起更新后台线程，返回控制器；`current_version` 为当前运行版本号。
    pub fn spawn(ctx: egui::Context, current_version: &'static str) -> Self {
        let (tx_cmd, rx_cmd) = std::sync::mpsc::channel::<UpdateCommand>();
        let (tx_ui, rx_ui) = std::sync::mpsc::channel::<UpdateEvent>();

        std::thread::spawn(move || {
            while let Ok(command) = rx_cmd.recv() {
                match command {
                    UpdateCommand::Check { manual } => {
                        send(&ctx, &tx_ui, UpdateEvent::Checking);
                        let feed = feed_url_override().unwrap_or_else(|| {
                            siungo_core::update::DEFAULT_FEED_URL.to_string()
                        });
                        match check_update(current_version, &feed) {
                            Ok(siungo_core::update::UpdateCheck::Available(info)) => {
                                send(&ctx, &tx_ui, UpdateEvent::Available { info, manual });
                            }
                            Ok(siungo_core::update::UpdateCheck::UpToDate { latest }) => {
                                send(&ctx, &tx_ui, UpdateEvent::UpToDate { latest, manual });
                            }
                            Err(err) => {
                                send(
                                    &ctx,
                                    &tx_ui,
                                    UpdateEvent::DownloadFailed {
                                        message: err.to_string(),
                                        manual,
                                    },
                                );
                            }
                        }
                    }
                    UpdateCommand::Download { info } => {
                        run_download(&ctx, &tx_ui, info);
                    }
                }
            }
        });

        Self {
            tx: tx_cmd,
            rx: rx_ui,
            state: UpdateState::Idle,
            last_check: None,
            cached: None,
            auto_check_triggered: false,
            started: Instant::now(),
        }
    }

    /// 距控制器创建（应用启动）经过的时长。
    pub fn auto_check_elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// 是否有在途任务（检查 / 下载中）：期间禁用重复操作。
    pub fn is_busy(&self) -> bool {
        matches!(
            self.state,
            UpdateState::Checking | UpdateState::Downloading { .. }
        )
    }

    /// 发起一次检查。
    pub fn check(&mut self, manual: bool) {
        let _ = self.tx.send(UpdateCommand::Check { manual });
        self.state = UpdateState::Checking;
        self.last_check = Some(Instant::now());
    }

    /// 发起下载（后台线程含校验）。
    pub fn download(&mut self, info: siungo_core::update::UpdateInfo) {
        let _ = self.tx.send(UpdateCommand::Download { info: info.clone() });
        self.state = UpdateState::Downloading {
            info,
            received: 0,
            total: 0,
        };
    }

    /// 排空后台事件并应用到状态机；返回本批事件，供 app 区分弹窗 / 记日志。
    pub fn drain(&mut self, ctx: &egui::Context) -> Vec<UpdateEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.rx.try_recv() {
            self.apply_event(&event);
            events.push(event);
        }
        if !events.is_empty() {
            ctx.request_repaint();
        }
        events
    }

    fn apply_event(&mut self, event: &UpdateEvent) {
        match event {
            UpdateEvent::Checking => {
                self.state = UpdateState::Checking;
            }
            UpdateEvent::UpToDate { .. } => {
                self.state = UpdateState::Idle;
                self.last_check = Some(Instant::now());
            }
            UpdateEvent::Available { info, .. } => {
                self.cached = Some(info.clone());
                self.state = UpdateState::Available(info.clone());
                self.last_check = Some(Instant::now());
            }
            UpdateEvent::Progress { received, total } => {
                if let UpdateState::Downloading { info, .. } = &self.state {
                    self.state = UpdateState::Downloading {
                        info: info.clone(),
                        received: *received,
                        total: *total,
                    };
                }
            }
            UpdateEvent::DownloadFailed { message, .. } => {
                self.state = UpdateState::Failed {
                    message: message.clone(),
                    cached: self.cached.clone(),
                };
            }
            UpdateEvent::ReadyToInstall { info, downloaded_path } => {
                self.state = UpdateState::ReadyToInstall {
                    info: info.clone(),
                    downloaded_path: downloaded_path.clone(),
                };
            }
        }
    }
}

/// 后台下载 + 校验；进度由临时文件大小轮询上报（core 下载落盘临时文件，改名后即完成）。
fn run_download(ctx: &egui::Context, tx_ui: &Sender<UpdateEvent>, info: siungo_core::update::UpdateInfo) {
    let dir = download_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        send(
            ctx,
            tx_ui,
            UpdateEvent::DownloadFailed {
                message: format!("创建下载目录失败：{}", dir.display()),
                manual: true,
            },
        );
        return;
    }
    let dest = dir.join(ASSET_NAME);
    let tmp = dir.join(format!(".{ASSET_NAME}.tmp"));

    let stop = Arc::new(AtomicBool::new(false));
    let poll_stop = stop.clone();
    let poll_tx = tx_ui.clone();
    let total = info.asset_size;
    let poller = std::thread::spawn(move || {
        while !poll_stop.load(Ordering::SeqCst) {
            let received = std::fs::metadata(&tmp).map(|meta| meta.len()).unwrap_or(0);
            let _ = poll_tx.send(UpdateEvent::Progress { received, total });
            std::thread::sleep(Duration::from_millis(200));
        }
    });

    let result = download_and_verify(&info.asset_url, &info.sha256_hex, &dest);
    stop.store(true, Ordering::SeqCst);
    let _ = poller.join();

    match result {
        Ok(()) => send(
            ctx,
            tx_ui,
            UpdateEvent::ReadyToInstall {
                info,
                downloaded_path: dest,
            },
        ),
        Err(err) => send(
            ctx,
            tx_ui,
            UpdateEvent::DownloadFailed {
                message: err.to_string(),
                manual: true,
            },
        ),
    }
}

/// 把事件发回 UI 后请求一次重绘（与搬运 worker 同口径，issue #35）。
fn send(ctx: &egui::Context, tx: &Sender<UpdateEvent>, event: UpdateEvent) {
    let _ = tx.send(event);
    ctx.request_repaint();
}

/// 替换前准备：清理残留 `.new`、把已校验资产复制到 exe 同目录、写出 UTF-8 BOM
/// 的 PowerShell 替换脚本。成功返回脚本路径；失败返回可展示的原因。
pub fn prepare_replace(current_exe: &Path, downloaded: &Path) -> Result<PathBuf, String> {
    let exe_dir = current_exe
        .parent()
        .ok_or_else(|| "无法定位可执行文件所在目录".to_string())?;
    let new_exe = exe_dir.join(NEW_EXE_NAME);
    let backup = exe_dir.join(BACKUP_EXE_NAME);

    // 先清理上一次残留的 `.new`，避免占用 / 覆盖判断出错。
    if new_exe.exists() {
        let _ = std::fs::remove_file(&new_exe);
    }
    std::fs::copy(downloaded, &new_exe)
        .map_err(|exc| format!("写入新程序文件失败：{exc}"))?;

    let dir = download_dir();
    std::fs::create_dir_all(&dir).map_err(|exc| format!("创建脚本目录失败：{exc}"))?;
    let script = dir.join(format!("replace-{}.ps1", std::process::id()));
    let body = build_replace_script(
        &current_exe.display().to_string(),
        &new_exe.display().to_string(),
        &backup.display().to_string(),
        Some(std::process::id()),
    );
    // UTF-8 BOM：PowerShell 5.1 无 BOM 时按 ANSI 读取中文路径会乱码。
    let mut bytes = Vec::from([0xEF, 0xBB, 0xBF]);
    bytes.extend_from_slice(body.as_bytes());
    std::fs::write(&script, bytes).map_err(|exc| format!("写替换脚本失败：{exc}"))?;
    Ok(script)
}

/// 拉起隐藏窗口的 PowerShell 替换助手（助手等旧 PID 退出后换入并重启）。
pub fn launch_helper(script: &Path) -> Result<(), String> {
    std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-File",
        ])
        .arg(script)
        .spawn()
        .map_err(|exc| format!("拉起替换助手失败：{exc}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    //! 离线纯函数与状态机测试；不发起任何网络请求。

    use super::*;
    use siungo_core::update::UpdateInfo;

    fn sample_info(version: &str) -> UpdateInfo {
        UpdateInfo {
            version: version.to_string(),
            tag: format!("v{version}"),
            notes: "更新说明".to_string(),
            asset_url: "http://127.0.0.1:1/SiungoPhotoMoving.exe".to_string(),
            asset_size: 15_000_000,
            sha256_hex: "b995e3fc63745dce1e2942f099f3eb3379470a7708e0a5ac9868f53f1f9bed57".to_string(),
        }
    }

    // ---- 启动自动检查判定（issue #54 plan 2） ----

    #[test]
    fn auto_check_due_when_enabled_not_triggered_after_delay() {
        let elapsed = AUTO_CHECK_DELAY + Duration::from_secs(1);
        assert!(auto_check_due(true, false, elapsed));
    }

    #[test]
    fn auto_check_skipped_when_disabled() {
        let elapsed = AUTO_CHECK_DELAY + Duration::from_secs(1);
        assert!(!auto_check_due(false, false, elapsed));
    }

    #[test]
    fn auto_check_skipped_after_triggered() {
        let elapsed = AUTO_CHECK_DELAY + Duration::from_secs(1);
        assert!(!auto_check_due(true, true, elapsed));
    }

    #[test]
    fn auto_check_not_due_before_delay() {
        let elapsed = AUTO_CHECK_DELAY - Duration::from_millis(1);
        assert!(!auto_check_due(true, false, elapsed));
    }

    // ---- 手动防抖（plan 5） ----

    #[test]
    fn within_debounce_blocks_early_repeat() {
        let now = Instant::now();
        let last = Some(now - Duration::from_secs(30));
        assert!(within_debounce(last, now, MANUAL_DEBOUNCE));
    }

    #[test]
    fn within_debounce_allows_after_window() {
        let now = Instant::now();
        let last = Some(now - MANUAL_DEBOUNCE - Duration::from_secs(1));
        assert!(!within_debounce(last, now, MANUAL_DEBOUNCE));
        assert!(!within_debounce(None, now, MANUAL_DEBOUNCE));
    }

    // ---- 状态栏 notice 过期（plan 6） ----

    #[test]
    fn notice_expires_after_ttl() {
        let now = Instant::now();
        assert!(!notice_expired(now, now, NOTICE_TTL));
        let later = now + NOTICE_TTL;
        assert!(notice_expired(now, later, NOTICE_TTL));
    }

    // ---- 状态机迁移（plan 4/6） ----

    #[test]
    fn state_transitions_idle_available_downloading_failed() {
        let info = sample_info("2.1.0");
        let mut state = UpdateState::Available(info.clone());
        assert!(matches!(state, UpdateState::Available(_)));

        state = UpdateState::Downloading {
            info: info.clone(),
            received: 4_000_000,
            total: info.asset_size,
        };
        match state {
            UpdateState::Downloading { received, total, .. } => {
                assert_eq!(received, 4_000_000);
                assert_eq!(total, info.asset_size);
            }
            other => panic!("预期 Downloading，得到 {other:?}"),
        }

        state = UpdateState::Failed {
            message: "下载失败".to_string(),
            cached: Some(info.clone()),
        };
        match state {
            UpdateState::Failed { message, cached } => {
                assert_eq!(message, "下载失败");
                assert!(cached.is_some());
            }
            other => panic!("预期 Failed，得到 {other:?}"),
        }
    }

    #[test]
    fn state_transition_downloading_to_ready_to_install() {
        let info = sample_info("2.1.0");
        let downloaded = std::env::temp_dir().join("SiungoPhotoMoving-update").join(ASSET_NAME);
        let downloading = UpdateState::Downloading {
            info: info.clone(),
            received: info.asset_size,
            total: info.asset_size,
        };
        assert!(matches!(downloading, UpdateState::Downloading { .. }));
        let state = UpdateState::ReadyToInstall {
            info,
            downloaded_path: downloaded.clone(),
        };
        match state {
            UpdateState::ReadyToInstall { downloaded_path, .. } => {
                assert_eq!(downloaded_path, downloaded);
            }
            other => panic!("预期 ReadyToInstall，得到 {other:?}"),
        }
    }

    #[test]
    fn controller_apply_event_progress_updates_downloading() {
        let info = sample_info("2.1.0");
        let mut controller = UpdateController {
            tx: std::sync::mpsc::channel().0,
            rx: std::sync::mpsc::channel().1,
            state: UpdateState::Idle,
            last_check: None,
            cached: None,
            auto_check_triggered: false,
            started: Instant::now(),
        };
        controller.apply_event(&UpdateEvent::Available {
            info: info.clone(),
            manual: true,
        });
        assert!(matches!(controller.state, UpdateState::Available(_)));
        controller.apply_event(&UpdateEvent::Progress {
            received: 1_000,
            total: info.asset_size,
        });
        // 尚未进入 Downloading 时，Progress 事件不改写 Available 状态。
        assert!(matches!(controller.state, UpdateState::Available(_)));
        controller.apply_event(&UpdateEvent::ReadyToInstall {
            info: info.clone(),
            downloaded_path: std::env::temp_dir().join("x.exe"),
        });
        assert!(matches!(controller.state, UpdateState::ReadyToInstall { .. }));
    }
}
