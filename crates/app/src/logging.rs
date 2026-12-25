//! 运行日志：文件落盘 + 内存环形缓冲（供「日志」页签回显）。
//!
//! 文件目录与命名对齐 Python `logging_setup.py`：
//! `%APPDATA%\SiungoPhotoMoving\logs\%Y%m%d_%H%M%S%.log`；
//! 行格式 `时间 [级别] name: message`。

use chrono::Local;
use log::{Level, LevelFilter, Log, Metadata, Record};
use siungo_core::paths::log_dir;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const MAX_LINES: usize = 2000;

/// 内存环形缓冲的共享句柄：UI 线程只读，logger 线程写。
pub type LogBuffer = Arc<Mutex<Vec<String>>>;

pub fn shared_buffer() -> LogBuffer {
    Arc::new(Mutex::new(Vec::new()))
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
            buf.push(line.clone());
            if buf.len() > MAX_LINES {
                buf.remove(0);
            }
        }
        if let Ok(mut guard) = self.file.lock() {
            if let Some(file) = guard.as_mut() {
                let _ = writeln!(file, "{line}");
                let _ = file.sync_all();
            }
        }
    }

    fn flush(&self) {}
}

/// 安装全局 logger，返回实际写出的日志文件路径（打不开文件时为 `None`）。
pub fn init(buffer: LogBuffer) -> Option<PathBuf> {
    let dir = log_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return None;
    }
    let stamp = Local::now().format("%Y%m%d_%H%M%S").to_string();
    let path = dir.join(format!("{stamp}.log"));
    let file = File::create(&path).ok();
    let has_file = file.is_some();
    let logger = AppLogger {
        file: Mutex::new(file),
        buffer: buffer.clone(),
    };
    let _ = log::set_boxed_logger(Box::new(logger));
    log::set_max_level(LevelFilter::Info);
    if has_file {
        Some(path)
    } else {
        None
    }
}
