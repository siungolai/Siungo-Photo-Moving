//! 匹配：文件主干优先，文件名后缀可剥离，时间兜底，歧义绝不猜（ADR-0001/0004）。
//!
//! 逐模块对齐 Python `matcher.py`。

use crate::clock::local_to_timestamp;
use crate::domain::{ListRow, ParsedList, StemGroup};
use chrono::{NaiveDate, NaiveDateTime};
use std::collections::{BTreeMap, BTreeSet};

/// 清单里拍摄时间的可能写法（8 种，与 Python `TIME_FORMATS` 逐条对应）。
///
/// 按 Python `strptime` 的口径手写解析：`%Y` 恰好 4 位；`%m/%d/%H/%M/%S` 为 1–2 位（优先 2 位，
/// 失败回溯到 1 位）；分隔符逐字匹配；整串必须吃满；数值按日历校验。
const TIME_FORMATS: [&[Part]; 8] = [
    &[
        Part::Year, Part::Lit('-'), Part::Month, Part::Lit('-'), Part::Day,
        Part::Lit(' '), Part::Hour, Part::Lit(':'), Part::Minute, Part::Lit(':'), Part::Second,
    ],
    &[
        Part::Year, Part::Lit('/'), Part::Month, Part::Lit('/'), Part::Day,
        Part::Lit(' '), Part::Hour, Part::Lit(':'), Part::Minute, Part::Lit(':'), Part::Second,
    ],
    &[
        Part::Year, Part::Lit('.'), Part::Month, Part::Lit('.'), Part::Day,
        Part::Lit(' '), Part::Hour, Part::Lit(':'), Part::Minute, Part::Lit(':'), Part::Second,
    ],
    &[
        Part::Year, Part::Lit('-'), Part::Month, Part::Lit('-'), Part::Day,
        Part::Lit('T'), Part::Hour, Part::Lit(':'), Part::Minute, Part::Lit(':'), Part::Second,
    ],
    &[
        Part::Year, Part::Lit('-'), Part::Month, Part::Lit('-'), Part::Day,
        Part::Lit(' '), Part::Hour, Part::Lit(':'), Part::Minute,
    ],
    &[
        Part::Year, Part::Lit('/'), Part::Month, Part::Lit('/'), Part::Day,
        Part::Lit(' '), Part::Hour, Part::Lit(':'), Part::Minute,
    ],
    &[
        Part::Year, Part::Month, Part::Day, Part::Lit('_'), Part::Hour, Part::Minute, Part::Second,
    ],
    &[Part::Year, Part::Month, Part::Day, Part::Hour, Part::Minute, Part::Second],
];

#[derive(Debug, Clone, Copy)]
enum Part {
    Lit(char),
    Year,
    Month,
    Day,
    Hour,
    Minute,
    Second,
}

#[derive(Debug, Clone, Copy, Default)]
struct Fields {
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
}

fn numeric_range(part: Part) -> (u32, u32) {
    match part {
        Part::Month => (1, 12),
        Part::Day => (1, 31),
        Part::Hour => (0, 23),
        Part::Minute => (0, 59),
        Part::Second => (0, 59),
        _ => (0, u32::MAX),
    }
}

fn set_field(fields: &mut Fields, part: Part, value: u32) {
    match part {
        Part::Month => fields.month = value,
        Part::Day => fields.day = value,
        Part::Hour => fields.hour = value,
        Part::Minute => fields.minute = value,
        Part::Second => fields.second = value,
        _ => {}
    }
}

fn match_parts(parts: &[Part], chars: &[char], pos: usize, fields: &mut Fields) -> Option<()> {
    let Some((&part, rest)) = parts.split_first() else {
        return if pos == chars.len() { Some(()) } else { None };
    };
    match part {
        Part::Lit(expected) => {
            if pos < chars.len() && chars[pos] == expected {
                match_parts(rest, chars, pos + 1, fields)
            } else {
                None
            }
        }
        Part::Year => {
            if pos + 4 > chars.len() {
                return None;
            }
            let slice = &chars[pos..pos + 4];
            if !slice.iter().all(char::is_ascii_digit) {
                return None;
            }
            let text: String = slice.iter().collect();
            let value: i32 = text.parse().ok()?;
            if !(1..=9999).contains(&value) {
                return None;
            }
            let saved = fields.year;
            fields.year = value;
            let matched = match_parts(rest, chars, pos + 4, fields);
            if matched.is_none() {
                fields.year = saved;
            }
            matched
        }
        number => {
            let (low, high) = numeric_range(number);
            for width in [2usize, 1] {
                if pos + width > chars.len() {
                    continue;
                }
                let slice = &chars[pos..pos + width];
                if !slice.iter().all(char::is_ascii_digit) {
                    continue;
                }
                let text: String = slice.iter().collect();
                let Ok(value) = text.parse::<u32>() else {
                    continue;
                };
                if !(low..=high).contains(&value) {
                    continue;
                }
                let mut trial = *fields;
                set_field(&mut trial, number, value);
                if match_parts(rest, chars, pos + width, &mut trial).is_some() {
                    *fields = trial;
                    return Some(());
                }
            }
            None
        }
    }
}

/// 把字符串按 8 种写法之一解析成本地墙钟时间。
fn parse_local(text: &str) -> Option<NaiveDateTime> {
    let chars: Vec<char> = text.chars().collect();
    for format in TIME_FORMATS {
        let mut fields = Fields::default();
        if match_parts(format, &chars, 0, &mut fields).is_none() {
            continue;
        }
        let Some(date) = NaiveDate::from_ymd_opt(fields.year, fields.month, fields.day) else {
            continue;
        };
        if let Some(naive) =
            date.and_hms_opt(fields.hour, fields.minute, fields.second)
        {
            return Some(naive);
        }
    }
    None
}

/// 把清单里的拍摄时间转成「截断到秒的 Unix 时间戳」，与磁盘 mtime 同口径。
pub fn parse_shot_time(text: &str) -> Option<i64> {
    let value = text.trim();
    if value.is_empty() {
        return None;
    }
    parse_local(value).map(local_to_timestamp)
}

/// 把主干按「_」切开的全部非空前缀，即去后缀后的候选主干（ADR-0004）。
pub fn stem_prefixes(stem: &str) -> Vec<String> {
    stem.char_indices()
        .filter(|(index, ch)| *ch == '_' && *index > 0)
        .map(|(index, _)| stem[..index].to_string())
        .collect()
}

/// 匹配结果。`by_stem`、`by_stem_suffix` 与 `by_time` 的键都是文件主干。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MatchOutcome {
    pub by_stem: BTreeMap<String, ListRow>,
    /// 主干带「_后缀」的行，去后缀后唯一命中的匹配（见 ADR-0004）。
    pub by_stem_suffix: BTreeMap<String, ListRow>,
    pub by_time: BTreeMap<String, ListRow>,
    pub unmatched: Vec<ListRow>,
    pub ambiguous: Vec<(ListRow, Vec<String>)>,
    /// 「拍摄时间」写法认不出来的行（按文件主干）。
    pub unreadable_time_stems: BTreeSet<String>,
}

impl MatchOutcome {
    /// 三路命中合并后的 (主干 -> 清单行)；同键时后者覆盖前者（与 Python `{**a, **b, **c}` 一致）。
    pub fn matched(&self) -> BTreeMap<String, ListRow> {
        let mut merged = BTreeMap::new();
        for (stem, row) in self
            .by_stem
            .iter()
            .chain(self.by_stem_suffix.iter())
            .chain(self.by_time.iter())
        {
            merged.insert(stem.clone(), row.clone());
        }
        merged
    }
}

/// 把清单的每一行对到磁盘上的同主群。
pub fn match_rows(
    parsed: &ParsedList,
    candidates: &BTreeMap<String, StemGroup>,
    fallback_by_time: bool,
) -> MatchOutcome {
    let mut outcome = MatchOutcome::default();
    let mut pending: Vec<usize> = Vec::new();

    for (index, row) in parsed.rows.iter().enumerate() {
        if candidates.contains_key(&row.stem) {
            if outcome.by_stem.contains_key(&row.stem) {
                log::warn!("清单里文件主干 {} 出现多次，只采用第一行", row.stem);
                continue;
            }
            outcome.by_stem.insert(row.stem.clone(), row.clone());
        } else {
            pending.push(index);
        }
    }

    // 后缀剥离：清单文件名带「_后缀」时，按「_」切开的前缀在磁盘上唯一且未被占用才认领。
    // 这层属于主干匹配，不受「时间兜底」开关影响。
    let claimed: BTreeSet<String> = outcome.by_stem.keys().cloned().collect();
    let mut stripped: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for &index in &pending {
        let row = &parsed.rows[index];
        let bases: BTreeSet<String> = stem_prefixes(&row.stem)
            .into_iter()
            .filter(|prefix| candidates.contains_key(prefix) && !claimed.contains(prefix))
            .collect();
        if bases.len() == 1 {
            let base = bases.into_iter().next().unwrap_or_default();
            stripped.entry(base).or_default().push(index);
        }
    }
    let mut suffix_matched: Vec<usize> = Vec::new();
    for (stem, rows) in &stripped {
        if rows.len() == 1 {
            let index = rows[0];
            outcome
                .by_stem_suffix
                .insert(stem.clone(), parsed.rows[index].clone());
            suffix_matched.push(index);
        }
    }
    if !suffix_matched.is_empty() {
        log::info!("后缀剥离主干匹配 {} 行", suffix_matched.len());
        pending.retain(|index| !suffix_matched.contains(index));
    }

    if pending.is_empty() {
        return outcome;
    }
    if !fallback_by_time {
        outcome
            .unmatched
            .extend(pending.iter().map(|&index| parsed.rows[index].clone()));
        return outcome;
    }

    // 时间兜底只在「主干匹配层（精确 + 后缀剥离）都没认领」的素材里找，且排除视频。
    let mut time_index: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    for (stem, group) in candidates {
        if outcome.by_stem.contains_key(stem)
            || outcome.by_stem_suffix.contains_key(stem)
            || group.is_video()
        {
            continue;
        }
        time_index
            .entry(group.mtime() as i64)
            .or_default()
            .push(stem.clone());
    }
    for stems in time_index.values_mut() {
        stems.sort();
    }

    let mut rows_by_time: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    let mut without_time: Vec<usize> = Vec::new();
    for &index in &pending {
        let row = &parsed.rows[index];
        match parse_shot_time(&row.shot_time) {
            None => {
                without_time.push(index);
                // 列是空的 = 清单没填时间；填了但认不出来 = 要单独报出来。
                if !row.shot_time.trim().is_empty() {
                    outcome.unreadable_time_stems.insert(row.stem.clone());
                }
            }
            Some(key) => rows_by_time.entry(key).or_default().push(index),
        }
    }

    for (key, rows) in &rows_by_time {
        match time_index.get(key) {
            None => outcome
                .unmatched
                .extend(rows.iter().map(|&index| parsed.rows[index].clone())),
            Some(stems) if stems.len() == 1 && rows.len() == 1 => {
                outcome
                    .by_time
                    .insert(stems[0].clone(), parsed.rows[rows[0]].clone());
            }
            Some(stems) => {
                // 一个时间对应多个素材，或一行时间对应多行清单：两种都不猜。
                for &index in rows {
                    outcome
                        .ambiguous
                        .push((parsed.rows[index].clone(), stems.clone()));
                }
            }
        }
    }
    outcome
        .unmatched
        .extend(without_time.iter().map(|&index| parsed.rows[index].clone()));

    if !outcome.by_time.is_empty() {
        log::info!("时间兜底命中 {} 行", outcome.by_time.len());
    }
    if !outcome.ambiguous.is_empty() {
        log::warn!("时间兜底出现 {} 行歧义", outcome.ambiguous.len());
    }

    outcome
}

#[cfg(test)]
mod tests {
    //! 逐函数镜像 `tests/test_matcher.py`。

    use super::*;
    use crate::csv_reader::parse_list;
    use crate::layout::WorkLayout;
    use crate::scanner::scan;
    use chrono::{Local, TimeZone};
    use std::collections::{BTreeMap, BTreeSet};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, SystemTime};

    const EPOCH: i64 = 1_700_000_000;

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!(
                "siungo-match-{}-{}-{}",
                tag,
                std::process::id(),
                n
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    struct Job {
        root: TempDir,
    }

    impl Job {
        fn new() -> Self {
            let tmp = TempDir::new("job");
            let inbox = tmp.path.join(crate::layout::INBOX_DIR_NAME);
            fs::create_dir_all(&inbox).unwrap();
            Self { root: tmp }
        }

        fn write_files(&self, names: &[&str]) -> Vec<PathBuf> {
            let base = self.root.path.join(crate::layout::INBOX_DIR_NAME);
            let mut paths = Vec::new();
            for name in names {
                let path = base.join(name);
                fs::write(&path, b"data").unwrap();
                paths.push(path);
            }
            paths
        }

        fn make_list(&self, rows: &[(&str, &str, &str, &str)]) -> PathBuf {
            let header: [&str; 4] = ["文件名", "状态", "留言", "拍摄时间"];
            let mut lines = vec![header.join(",")];
            for (name, status, remark, time) in rows {
                lines.push([*name, *status, *remark, *time].join(","));
            }
            let text = format!("{}\n", lines.join("\n"));
            let mut bytes = vec![0xEF, 0xBB, 0xBF];
            bytes.extend_from_slice(text.as_bytes());
            let path = self.root.path.join("选片清单.csv");
            fs::write(&path, bytes).unwrap();
            path
        }

        fn candidates(&self) -> BTreeMap<String, StemGroup> {
            scan(&WorkLayout::new(&self.root.path))
                .unwrap()
                .candidates
        }
    }

    /// 与 Python `_stamp_for` 同口径：epoch 按本地时区转成墙钟字符串。
    fn stamp_for(epoch: i64) -> String {
        Local
            .timestamp_opt(epoch, 0)
            .unwrap()
            .format("%Y-%m-%d %H:%M:%S")
            .to_string()
    }

    fn set_mtime(path: &PathBuf, epoch: f64) {
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs_f64(epoch);
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(modified).unwrap();
    }

    fn stem_keys(map: &BTreeMap<String, ListRow>) -> BTreeSet<&str> {
        map.keys().map(String::as_str).collect()
    }

    fn unmatched_stems(outcome: &MatchOutcome) -> Vec<String> {
        outcome.unmatched.iter().map(|row| row.stem.clone()).collect()
    }

    // 对应 tests/test_matcher.py::test_parse_shot_time_roundtrip
    #[test]
    fn test_parse_shot_time_roundtrip() {
        assert_eq!(parse_shot_time(&stamp_for(EPOCH)), Some(EPOCH));
    }

    // 对应 tests/test_matcher.py::test_parse_shot_time_rejects_garbage
    #[test]
    fn test_parse_shot_time_rejects_garbage() {
        assert_eq!(parse_shot_time(""), None);
        assert_eq!(parse_shot_time("不是时间"), None);
    }

    // 对应 tests/test_matcher.py::test_match_by_stem_ignores_case_and_extension
    #[test]
    fn test_match_by_stem_ignores_case_and_extension() {
        let job = Job::new();
        job.write_files(&["SIU0001.JPG", "SIU0001.ARW"]);
        let parsed = parse_list(
            &job.make_list(&[("siu0001.jpg", "保留", "", "")]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert_eq!(stem_keys(&outcome.by_stem), BTreeSet::from(["SIU0001"]));
        assert!(outcome.unmatched.is_empty());
        assert!(outcome.ambiguous.is_empty());
    }

    // 对应 tests/test_matcher.py::test_time_fallback_matches_single_renamed_file
    #[test]
    fn test_time_fallback_matches_single_renamed_file() {
        let job = Job::new();
        let paths = job.write_files(&["RENAMED.JPG"]);
        set_mtime(&paths[0], EPOCH as f64 + 0.4);
        let parsed = parse_list(
            &job.make_list(&[("SIU9999.JPG", "保留", "", &stamp_for(EPOCH))]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert_eq!(
            stem_keys(&outcome.by_time),
            BTreeSet::from(["RENAMED"])
        );
        assert!(outcome.unmatched.is_empty());
        assert!(outcome.ambiguous.is_empty());
    }

    // 对应 tests/test_matcher.py::test_time_fallback_reports_ambiguity
    #[test]
    fn test_time_fallback_reports_ambiguity() {
        let job = Job::new();
        let first = job.write_files(&["A1.JPG"]);
        let second = job.write_files(&["A2.JPG"]);
        set_mtime(&first[0], EPOCH as f64 + 0.4);
        set_mtime(&second[0], EPOCH as f64 + 0.8);
        let parsed = parse_list(
            &job.make_list(&[("X.JPG", "保留", "", &stamp_for(EPOCH))]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert!(outcome.by_time.is_empty());
        assert_eq!(outcome.ambiguous.len(), 1);
        assert_eq!(
            outcome.ambiguous[0].1,
            vec!["A1".to_string(), "A2".to_string()]
        );
    }

    // 对应 tests/test_matcher.py::test_two_rows_same_time_are_ambiguous
    #[test]
    fn test_two_rows_same_time_are_ambiguous() {
        let job = Job::new();
        let paths = job.write_files(&["ONLY.JPG"]);
        set_mtime(&paths[0], EPOCH as f64);
        let parsed = parse_list(
            &job.make_list(&[
                ("X1.JPG", "保留", "", &stamp_for(EPOCH)),
                ("X2.JPG", "精修", "", &stamp_for(EPOCH)),
            ]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert!(outcome.by_time.is_empty());
        assert_eq!(outcome.ambiguous.len(), 2);
    }

    // 对应 tests/test_matcher.py::test_fallback_can_be_turned_off
    #[test]
    fn test_fallback_can_be_turned_off() {
        let job = Job::new();
        let paths = job.write_files(&["RENAMED.JPG"]);
        set_mtime(&paths[0], EPOCH as f64);
        let parsed = parse_list(
            &job.make_list(&[("SIU9999.JPG", "保留", "", &stamp_for(EPOCH))]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), false);
        assert!(outcome.by_time.is_empty());
        assert_eq!(outcome.unmatched.len(), 1);
    }

    // 对应 tests/test_matcher.py::test_video_is_excluded_from_time_fallback
    #[test]
    fn test_video_is_excluded_from_time_fallback() {
        let job = Job::new();
        let paths = job.write_files(&["CLIP.MP4"]);
        set_mtime(&paths[0], EPOCH as f64);
        let parsed = parse_list(
            &job.make_list(&[("X.JPG", "保留", "", &stamp_for(EPOCH))]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert!(outcome.by_time.is_empty());
        assert_eq!(outcome.unmatched.len(), 1);
    }

    // 对应 tests/test_matcher.py::test_unparsable_shot_time_is_flagged
    #[test]
    fn test_unparsable_shot_time_is_flagged() {
        let job = Job::new();
        job.write_files(&["A1.JPG"]);
        let parsed = parse_list(
            &job.make_list(&[("X.JPG", "保留", "", "21/09/2026 15:54")]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert_eq!(
            outcome.unreadable_time_stems,
            BTreeSet::from(["X".to_string()])
        );
        assert_eq!(unmatched_stems(&outcome), vec!["X".to_string()]);
    }

    // 对应 tests/test_matcher.py::test_parsable_shot_time_is_not_flagged
    #[test]
    fn test_parsable_shot_time_is_not_flagged() {
        let job = Job::new();
        job.write_files(&["A1.JPG"]);
        let parsed = parse_list(
            &job.make_list(&[("X.JPG", "保留", "", &stamp_for(EPOCH))]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert!(outcome.unreadable_time_stems.is_empty());
    }

    // 对应 tests/test_matcher.py::test_duplicate_stem_in_list_keeps_first_row
    #[test]
    fn test_duplicate_stem_in_list_keeps_first_row() {
        let job = Job::new();
        job.write_files(&["A1.JPG"]);
        let parsed = parse_list(
            &job.make_list(&[
                ("A1.JPG", "精修", "", ""),
                ("a1.jpg", "不保留", "", ""),
            ]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert_eq!(outcome.by_stem["A1"].status_raw, "精修");
    }

    // 对应 tests/test_matcher.py::test_suffix_stem_match
    #[test]
    fn test_suffix_stem_match() {
        let job = Job::new();
        job.write_files(&["SIU0001.JPG", "SIU0001.ARW"]);
        let parsed = parse_list(
            &job.make_list(&[("siu0001_烧鹅濑酱.jpg", "保留", "", "")]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert_eq!(
            stem_keys(&outcome.by_stem_suffix),
            BTreeSet::from(["SIU0001"])
        );
        assert!(outcome.by_stem.is_empty());
        assert!(outcome.unmatched.is_empty());
        assert!(outcome.ambiguous.is_empty());
    }

    // 对应 tests/test_matcher.py::test_suffix_stem_match_without_time_fallback
    #[test]
    fn test_suffix_stem_match_without_time_fallback() {
        let job = Job::new();
        job.write_files(&["SIU0001.JPG"]);
        let parsed = parse_list(
            &job.make_list(&[("siu0001_后缀.jpg", "精修", "", "")]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), false);
        assert_eq!(
            stem_keys(&outcome.by_stem_suffix),
            BTreeSet::from(["SIU0001"])
        );
        assert!(outcome.unmatched.is_empty());
    }

    // 对应 tests/test_matcher.py::test_suffix_stem_match_yields_to_exact_match
    #[test]
    fn test_suffix_stem_match_yields_to_exact_match() {
        let job = Job::new();
        job.write_files(&["A1.JPG"]);
        let parsed = parse_list(
            &job.make_list(&[
                ("A1.JPG", "精修", "", ""),
                ("A1_后缀.JPG", "保留", "", ""),
            ]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert_eq!(stem_keys(&outcome.by_stem), BTreeSet::from(["A1"]));
        assert!(outcome.by_stem_suffix.is_empty());
        assert_eq!(unmatched_stems(&outcome), vec!["A1_后缀".to_string()]);
    }

    // 对应 tests/test_matcher.py::test_suffix_stem_match_requires_unique_prefix
    #[test]
    fn test_suffix_stem_match_requires_unique_prefix() {
        let job = Job::new();
        job.write_files(&["A.JPG", "A_B.JPG"]);
        let parsed = parse_list(
            &job.make_list(&[("A_B_C.JPG", "保留", "", "")]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert!(outcome.by_stem_suffix.is_empty());
        assert_eq!(outcome.unmatched.len(), 1);
    }

    // 对应 tests/test_matcher.py::test_suffix_stem_match_two_rows_one_base_do_not_guess
    #[test]
    fn test_suffix_stem_match_two_rows_one_base_do_not_guess() {
        let job = Job::new();
        let paths = job.write_files(&["A.JPG"]);
        set_mtime(&paths[0], EPOCH as f64);
        let parsed = parse_list(
            &job.make_list(&[
                ("A_甲.JPG", "保留", "", &stamp_for(EPOCH)),
                ("A_乙.JPG", "精修", "", &stamp_for(EPOCH)),
            ]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert!(outcome.by_stem_suffix.is_empty());
        assert_eq!(outcome.ambiguous.len(), 2);
    }

    // 对应 issue #65：后缀已认领的主干，时间兜底不得再抢（兜底开启）。
    #[test]
    fn test_suffix_claimed_stem_is_excluded_from_time_fallback() {
        let job = Job::new();
        let paths = job.write_files(&["IMG_0001.JPG", "IMG_0002.JPG"]);
        set_mtime(&paths[0], EPOCH as f64);
        set_mtime(&paths[1], EPOCH as f64 + 100.0);
        let parsed = parse_list(
            &job.make_list(&[
                ("IMG_0001_edit.JPG", "精修", "", ""),
                ("OTHER.JPG", "保留", "", &stamp_for(EPOCH)),
            ]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), true);
        assert_eq!(
            stem_keys(&outcome.by_stem_suffix),
            BTreeSet::from(["IMG_0001"])
        );
        assert!(outcome.by_time.is_empty());
        assert_eq!(unmatched_stems(&outcome), vec!["OTHER".to_string()]);
        assert!(outcome.ambiguous.is_empty());
    }

    // 对应 issue #65：兜底关闭时行为不变——后缀行照常认领，剩余行进未匹配。
    #[test]
    fn test_suffix_claimed_stem_time_fallback_off_control() {
        let job = Job::new();
        let paths = job.write_files(&["IMG_0001.JPG"]);
        set_mtime(&paths[0], EPOCH as f64);
        let parsed = parse_list(
            &job.make_list(&[
                ("IMG_0001_edit.JPG", "精修", "", ""),
                ("OTHER.JPG", "保留", "", &stamp_for(EPOCH)),
            ]),
            None,
        )
        .unwrap();
        let outcome = match_rows(&parsed, &job.candidates(), false);
        assert_eq!(
            stem_keys(&outcome.by_stem_suffix),
            BTreeSet::from(["IMG_0001"])
        );
        assert!(outcome.by_time.is_empty());
        assert_eq!(unmatched_stems(&outcome), vec!["OTHER".to_string()]);
    }
}