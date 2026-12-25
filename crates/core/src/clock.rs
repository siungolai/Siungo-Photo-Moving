//! 时间口径：本地墙钟 ↔ Unix 秒、时间戳字符串（供 matcher / executor / reporter 共用）。

use chrono::{Duration, Local, LocalResult, NaiveDateTime, Offset, TimeZone};

/// 当前本地时间，格式 `YYYY-MM-DD HH:MM:SS`。
pub(crate) fn now_stamp() -> String {
    Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

/// 当前本地时间，格式 `YYYYMMDD_HHMMSS`。
pub(crate) fn now_compact_stamp() -> String {
    Local::now().format("%Y%m%d_%H%M%S").to_string()
}

/// 本地墙钟 → Unix 秒，与 Python naive `datetime.timestamp()` 的 fold=0 口径一致：
/// 夏令时回拨的歧义时刻取较早的那次；跳变里不存在的一刻用跳变前的偏移。
pub(crate) fn local_to_timestamp(naive: NaiveDateTime) -> i64 {
    match Local.from_local_datetime(&naive) {
        LocalResult::Single(dt) => dt.timestamp(),
        LocalResult::Ambiguous(earliest, _latest) => earliest.timestamp(),
        LocalResult::None => {
            let offset_seconds = match Local.from_local_datetime(&(naive - Duration::hours(1))) {
                LocalResult::Single(dt) => dt.offset().fix().local_minus_utc() as i64,
                LocalResult::Ambiguous(dt, _) => dt.offset().fix().local_minus_utc() as i64,
                LocalResult::None => Local::now().offset().fix().local_minus_utc() as i64,
            };
            naive.and_utc().timestamp() - offset_seconds
        }
    }
}