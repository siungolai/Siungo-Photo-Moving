//! 运行日志：文件落盘 + 内存环形缓冲（供「日志」页签回显）。
//!
//! 文件目录与命名对齐 Python `logging_setup.py`：
//! `%APPDATA%\SiungoPhotoMoving\logs\%Y%m%d_%H%M%S%.log`；
//! 行格式 `时间 [级别] name: message`。

use chrono::Local;
use log::{Level, LevelFilter, Log, Metadata, Record};
use siungo_core::paths::log_dir;
use std::collections::VecDeque;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const MAX_LINES: usize = 2000;

/// 内存环形缓冲的共享句柄：UI 线程只读，logger 线程写。
///
/// `VecDeque` 队首为最旧一行、队尾为最新一行；超限 `pop_front()` O(1) 丢弃最旧行。
pub type LogBuffer = Arc<Mutex<VecDeque<String>>>;

pub fn shared_buffer() -> LogBuffer {
    Arc::new(Mutex::new(VecDeque::new()))
}

struct AppLogger {
    file: Mutex<Option<File>>,
    buffer: LogBuffer,
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Error => "ERROR",
        Level::Warn => "WARNING",
        Level::Info => "INFO",
        Level::Debug => "DEBUG",
        Level::Trace => "TRACE",
    }
}

impl Log for AppLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= Level::Info
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} [{}] {}: {}",
            Local::now().format("%Y-%m-%d %H:%M:%S"),
            level_name(record.level()),
            record.target(),
            record.args()
        );
        if let Ok(mut buf) = self.buffer.lock() {
            buf.push_back(line.clone());
            if buf.len() > MAX_LINES {
                buf.pop_front();
            }
        }
        if let Ok(mut guard) = self.file.lock() {
            if let Some(file) = guard.as_mut() {
                // 直写 `File`（无缓冲），其他进程/编辑器可即时看到内容；
                // 不逐行同步刷盘，落盘由进程退出/系统负责。
                let _ = writeln!(file, "{line}");
            }
        }
    }

    fn flush(&self) {}
}

/// 日志安装结果：成功给出落盘文件路径；未落盘给出可读失败原因，
/// 内存环形缓冲在两种情况下都照常可供界面回显。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogInit {
    /// 实际写出的日志文件路径；未落盘时为 `None`。
    pub path: Option<PathBuf>,
    /// 未落盘的可读原因；成功时为 `None`。
    pub error: Option<String>,
}

/// 安装全局 logger，返回实际写出的日志文件路径与未落盘原因（issue #94）。
pub fn init(buffer: LogBuffer) -> LogInit {
    let dir = log_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return LogInit {
            path: None,
            error: Some(format!("创建日志目录失败：{e}")),
        };
    }
    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let path = dir.join(format!("{stamp}.log"));
    match File::create(&path) {
        Ok(file) => {
            let logger = AppLogger {
                file: Mutex::new(Some(file)),
                buffer: buffer.clone(),
            };
            let _ = log::set_boxed_logger(Box::new(logger));
            log::set_max_level(LevelFilter::Info);
            LogInit {
                path: Some(path),
                error: None,
            }
        }
        Err(e) => {
            // 文件打不开时仍安装 buffer-only logger：内存缓冲照常回显，
            // 失败原因随 [`LogInit`] 交给界面在「日志」页签明确提示。
            let logger = AppLogger {
                file: Mutex::new(None),
                buffer: buffer.clone(),
            };
            let _ = log::set_boxed_logger(Box::new(logger));
            log::set_max_level(LevelFilter::Info);
            LogInit {
                path: None,
                error: Some(format!("创建日志文件失败：{e}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_logger() -> (AppLogger, LogBuffer, PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "siungo-68-test-{}.log",
            std::process::id()
        ));
        let file = File::create(&path).ok();
        let buffer = shared_buffer();
        let logger = AppLogger {
            file: Mutex::new(file),
            buffer: buffer.clone(),
        };
        (logger, buffer, path)
    }

    #[test]
    fn buffer_keeps_latest_max_lines_in_order_with_format() {
        let (logger, buffer, path) = make_logger();
        let total = MAX_LINES + 1000; // 3000，超出上限 1000 行
        for i in 0..total {
            let msg = format!("跳过 C:\\a\\b\\IMG_{i:05}.JPG：已在 保留/，跳过");
            let args = format_args!("{msg}");
            let record = Record::builder()
                .level(Level::Info)
                .target("siungo_photo_moving")
                .args(args)
                .build();
            logger.log(&record);
        }
        let buf = buffer.lock().unwrap();
        assert_eq!(buf.len(), MAX_LINES, "缓冲不得超过 MAX_LINES");
        // 保留最新 2000 行：队首为第 1001 条（0-index 1000），队尾为第 3000 条。
        let first = buf.front().expect("非空缓冲应有队首");
        let last = buf.back().expect("非空缓冲应有队尾");
        assert!(
            first.contains(&format!("IMG_{:05}.JPG", 1000)),
            "队首应是被保留的最旧一行（第 1001 条）"
        );
        assert!(
            last.contains(&format!("IMG_{:05}.JPG", total - 1)),
            "队尾应是最新一行（第 3000 条）"
        );
        // 行格式：`时间 [级别] target: message`。
        assert!(first.starts_with(|c: char| c.is_ascii_digit()));
        assert!(first.contains("[INFO] siungo_photo_moving: 跳过"));
        assert!(last.contains("[INFO] siungo_photo_moving: 跳过"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn log_source_does_not_fsync_each_line() {
        let src = include_str!("logging.rs");
        let prod = src.split("#[cfg(test)]").next().expect("生产代码段");
        assert!(
            !prod.contains("sync_all"),
            "log() 不得每行同步刷盘"
        );
    }
}
