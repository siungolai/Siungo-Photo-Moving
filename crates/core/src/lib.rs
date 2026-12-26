//! 选片整理核心规则库（`siungo_core`）。
//!
//! 逐模块对齐 Python 参考实现 `src/siungo_photo_moving/` 的非 GUI 模块；
//! 规则归本库所有，界面只调这里的入口（ADR-0003）。

mod clock;
pub mod config;
pub mod csv_reader;
pub mod domain;
pub mod errors;
pub mod executor;
pub mod layout;
pub mod matcher;
pub mod paths;
pub mod planner;
pub mod reporter;
pub mod scanner;
pub mod session;
pub mod update;
pub mod workflow;