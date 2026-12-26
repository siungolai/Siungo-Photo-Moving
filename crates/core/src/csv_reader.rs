//! 选片清单解析：编码探测、分隔符探测、列名同义词、状态映射。
//!
//! 逐模块对齐 Python `csv_reader.py`。设计依据见 CONTEXT.md 与 ADR-0001。

use crate::domain::{normalise_stem, path_name, Category, ListRow, ParsedList};
use crate::errors::SiungoError;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

/// 依次尝试的编码。中文 Windows 上 Excel 另存的 CSV 常见为 GB18030。
pub const ENCODING_CANDIDATES: [&str; 5] = ["utf-8-sig", "utf-8", "gb18030", "cp936", "big5"];

/// 分隔符候选（按此顺序比较，出现次数相同时取靠前的）。
pub const DELIMITER_CANDIDATES: [char; 4] = [',', '\t', ';', '|'];

/// 语义列 -> 可接受的表头写法（均已归一化后比较）；顺序即匹配优先级。
pub const COLUMN_SYNONYMS: [(&str, &[&str]); 4] = [
    (
        "name",
        &[
            "文件名",
            "文件名称",
            "名称",
            "文件",
            "档名",
            "图片名",
            "照片名",
            "原始文件名",
            "filename",
            "file",
            "name",
            "filenames",
        ],
    ),
    (
        "status",
        &[
            "状态",
            "标记",
            "标志",
            "分类",
            "选片状态",
            "结果",
            "备注状态",
            "status",
            "mark",
            "flag",
            "tag",
            "state",
        ],
    ),
    (
        "time",
        &[
            "拍摄时间",
            "拍摄日期",
            "时间",
            "日期",
            "拍摄时刻",
            "创建时间",
            "datetime",
            "date",
            "time",
            "shottime",
            "shot_time",
            "captured",
        ],
    ),
    (
        "remark",
        &[
            "留言", "备注", "说明", "注释", "评价", "评语", "remark", "remarks", "note", "notes",
            "comment", "comments",
        ],
    ),
];

/// 状态取值 -> 分类。归一化后精确匹配，不做模糊猜测。
pub const STATUS_SYNONYMS: [(Category, &[&str]); 3] = [
    (
        Category::Retouch,
        &[
            "精修", "精修片", "需精修", "修图", "需要精修", "后期", "后期处理", "retouch",
            "retouched", "edit", "edited", "select", "selected",
        ],
    ),
    (
        Category::Keep,
        &[
            "保留", "留", "留存", "保留片", "通过", "keep", "kept", "pass", "passed", "yes", "ok",
        ],
    ),
    (
        Category::Reject,
        &[
            "不保留", "不保留片", "删除", "删", "否", "不要", "弃", "淘汰", "废片", "废", "no",
            "del", "delete", "deleted", "reject", "rejected", "ng", "-", "--", "—", "×", "/",
        ],
    ),
];

/// 未知状态在界面下拉里的默认预选项（仍需人确认后才生效）。
pub const DEFAULT_UNKNOWN_CATEGORY: Category = Category::Keep;

/// 归一化：全角转半角（NFKC）、去空白、转小写。
pub(crate) fn norm(value: &str) -> String {
    let nfkc: String = value.nfkc().collect();
    let squeezed: String = nfkc.chars().filter(|ch| !ch.is_whitespace()).collect();
    squeezed.to_lowercase()
}

fn status_lookup() -> &'static HashMap<String, Category> {
    static LOOKUP: OnceLock<HashMap<String, Category>> = OnceLock::new();
    LOOKUP.get_or_init(|| {
        let mut table = HashMap::new();
        for (category, words) in STATUS_SYNONYMS {
            for word in words {
                table.insert(norm(word), category);
            }
        }
        table
    })
}

/// 把一个状态取值翻成分类；认不出来就返回 `None`（绝不猜）。
pub fn resolve_status(raw_status: &str) -> Option<Category> {
    status_lookup().get(&norm(raw_status)).copied()
}

/// 严格解码：成功给文本，失败给 `None`（等价 Python `raw.decode(enc)` 抛 `UnicodeDecodeError`）。
fn decode_strict(raw: &[u8], encoding: &str) -> Option<String> {
    match encoding {
        "utf-8-sig" => {
            let body = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
            std::str::from_utf8(body).ok().map(str::to_string)
        }
        "utf-8" => std::str::from_utf8(raw).ok().map(str::to_string),
        "gb18030" => decode_without_bom(raw, encoding_rs::GB18030),
        "cp936" => decode_without_bom(raw, encoding_rs::GBK),
        "big5" => decode_without_bom(raw, encoding_rs::BIG5),
        _ => None,
    }
}

fn decode_without_bom(raw: &[u8], encoding: &'static encoding_rs::Encoding) -> Option<String> {
    let (text, had_errors) = encoding.decode_without_bom_handling(raw);
    if had_errors {
        None
    } else {
        Some(text.into_owned())
    }
}

/// 按候选编码解码文件，返回 (文本, 实际编码)。
pub fn read_text(path: &Path) -> Result<(String, String), SiungoError> {
    let raw =
        fs::read(path).map_err(|exc| SiungoError::CsvParse(format!("无法读取选片清单：{exc}")))?;
    for encoding in ENCODING_CANDIDATES {
        if let Some(text) = decode_strict(&raw, encoding) {
            return Ok((text, encoding.to_string()));
        }
    }
    let (text, _had_errors) = encoding_rs::UTF_8.decode_without_bom_handling(&raw);
    Ok((text.into_owned(), "utf-8(容错)".to_string()))
}

/// 按 Python `str.splitlines` 的口径切行。
pub(crate) fn py_splitlines(text: &str) -> Vec<&str> {
    fn is_break(ch: char) -> bool {
        matches!(
            ch,
            '\n' | '\r' | '\u{0b}' | '\u{0c}' | '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    }
    let mut lines = Vec::new();
    let mut start = 0usize;
    let mut chars = text.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        if !is_break(ch) {
            continue;
        }
        lines.push(&text[start..index]);
        let mut next_start = index + ch.len_utf8();
        if ch == '\r' {
            if let Some(&(newline_index, '\n')) = chars.peek() {
                chars.next();
                next_start = newline_index + 1;
            }
        }
        start = next_start;
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// 在前几行里数分隔符，取出现最多的那个。
pub fn detect_delimiter(text: &str) -> char {
    let lines: Vec<&str> = py_splitlines(text)
        .into_iter()
        .filter(|line| !line.trim().is_empty())
        .take(5)
        .collect();
    if lines.is_empty() {
        return ',';
    }
    let mut best = ',';
    let mut best_count = 0usize;
    for delimiter in DELIMITER_CANDIDATES {
        let count: usize = lines.iter().map(|line| line.matches(delimiter).count()).sum();
        if count > best_count {
            best_count = count;
            best = delimiter;
        }
    }
    if best_count > 0 {
        best
    } else {
        ','
    }
}

/// 把实际表头映射到语义列名（name / status / time / remark）。
pub fn map_columns(
    fieldnames: &[String],
    overrides: Option<&BTreeMap<String, String>>,
) -> BTreeMap<String, String> {
    let mut mapping: Vec<(String, String)> = Vec::new();
    if let Some(overrides) = overrides {
        for (semantic, raw) in overrides {
            if fieldnames.iter().any(|candidate| candidate == raw) {
                set_mapping(&mut mapping, semantic, raw);
            }
        }
    }
    // 精确同义词
    for (semantic, synonyms) in COLUMN_SYNONYMS {
        if mapping.iter().any(|(key, _)| key == semantic) {
            continue;
        }
        for candidate in fieldnames {
            if mapping.iter().any(|(_, raw)| raw == candidate) {
                continue;
            }
            let key = norm(candidate);
            if synonyms.iter().any(|word| norm(word) == key) {
                mapping.push((semantic.to_string(), candidate.clone()));
                break;
            }
        }
    }
    // 同义词没中的，再试一次子串包含（例如「文件名称(必填)」）
    for (semantic, synonyms) in COLUMN_SYNONYMS {
        if mapping.iter().any(|(key, _)| key == semantic) {
            continue;
        }
        for candidate in fieldnames {
            if mapping.iter().any(|(_, raw)| raw == candidate) {
                continue;
            }
            let key = norm(candidate);
            if !key.is_empty()
                && synonyms
                    .iter()
                    .any(|word| word.chars().count() >= 2 && key.contains(word))
            {
                mapping.push((semantic.to_string(), candidate.clone()));
                break;
            }
        }
    }
    mapping.into_iter().collect()
}

fn set_mapping(mapping: &mut Vec<(String, String)>, semantic: &str, raw: &str) {
    if let Some(existing) = mapping.iter_mut().find(|(key, _)| key == semantic) {
        existing.1 = raw.to_string();
    } else {
        mapping.push((semantic.to_string(), raw.to_string()));
    }
}

fn read_csv_rows(text: &str, delimiter: char) -> Result<Vec<Vec<String>>, csv::Error> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter as u8)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record?;
        rows.push(record.iter().map(str::to_string).collect());
    }
    Ok(rows)
}

/// 解析选片清单。列名认不出来或有歧义时返回 `CsvParse` 错误。
pub fn parse_list(
    path: &Path,
    overrides: Option<&BTreeMap<String, String>>,
) -> Result<ParsedList, SiungoError> {
    let (text, encoding) = read_text(path)?;
    let file_name = path_name(path);
    if text.trim().is_empty() {
        return Err(SiungoError::CsvParse(format!("选片清单是空文件：{file_name}")));
    }

    let delimiter = detect_delimiter(&text);
    let raw_rows = read_csv_rows(&text, delimiter).map_err(|exc| {
        SiungoError::CsvParse(format!("选片清单解析失败（分隔符 {delimiter:?}）：{exc}"))
    })?;
    let raw_rows: Vec<Vec<String>> = raw_rows
        .into_iter()
        .filter(|row| row.iter().any(|cell| !cell.trim().is_empty()))
        .collect();
    if raw_rows.is_empty() {
        return Err(SiungoError::CsvParse(format!("选片清单没有内容：{file_name}")));
    }

    let fieldnames: Vec<String> = raw_rows[0].iter().map(|cell| cell.trim().to_string()).collect();
    let column_map = map_columns(&fieldnames, overrides);

    let missing: Vec<&str> = ["name", "status"]
        .into_iter()
        .filter(|key| !column_map.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        let labels: Vec<String> = missing
            .iter()
            .map(|key| if *key == "name" { "文件名" } else { "状态" })
            .map(str::to_string)
            .collect();
        return Err(SiungoError::NeedColumnMapping {
            headers: fieldnames.clone(),
            message: format!(
                "选片清单的表头无法识别，缺少必需的列：{}\n实际表头：{}",
                labels.join("、"),
                fieldnames.join(" | ")
            ),
        });
    }

    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for (semantic, raw) in &column_map {
        if let Some(position) = fieldnames.iter().position(|name| name == raw) {
            index.insert(semantic.clone(), position);
        }
    }
    let cell = |row: &[String], semantic: &str| -> String {
        match index.get(semantic) {
            Some(&position) if position < row.len() => row[position].trim().to_string(),
            _ => String::new(),
        }
    };

    let mut rows: Vec<ListRow> = Vec::new();
    for (offset, raw_row) in raw_rows.iter().enumerate().skip(1) {
        let raw_name = cell(raw_row, "name");
        if raw_name.is_empty() {
            continue;
        }
        let stem = normalise_stem(&raw_name);
        if stem.is_empty() {
            continue;
        }
        let status_raw = cell(raw_row, "status");
        let category = resolve_status(&status_raw);
        rows.push(ListRow {
            line_no: offset + 1,
            raw_name,
            stem,
            status_raw,
            category,
            shot_time: cell(raw_row, "time"),
            remark: cell(raw_row, "remark"),
        });
    }

    if rows.is_empty() {
        return Err(SiungoError::CsvParse(format!(
            "选片清单里没有有效数据行：{file_name}"
        )));
    }

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for row in &rows {
        if !seen.insert(row.stem.as_str()) {
            log::warn!("选片清单里出现重复的文件主干：{}", row.stem);
            break;
        }
    }

    Ok(ParsedList {
        path: path.to_path_buf(),
        encoding,
        delimiter: delimiter.to_string(),
        column_map,
        rows,
    })
}

/// 按出现顺序给出未识别的状态取值。
pub fn unknown_statuses(parsed: &ParsedList) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for row in &parsed.rows {
        if row.category.is_none() && !result.contains(&row.status_raw) {
            result.push(row.status_raw.clone());
        }
    }
    result
}

/// 把人工指定的状态映射写回清单。
pub fn apply_status_mapping(
    parsed: &ParsedList,
    mapping: &BTreeMap<String, Category>,
) -> ParsedList {
    let lookup: HashMap<String, Category> = mapping
        .iter()
        .map(|(key, value)| (norm(key), *value))
        .collect();
    let rows = parsed
        .rows
        .iter()
        .map(|row| {
            if row.category.is_some() {
                row.clone()
            } else {
                let mut mapped = row.clone();
                mapped.category = lookup.get(&norm(&row.status_raw)).copied();
                mapped
            }
        })
        .collect();
    ParsedList {
        rows,
        ..parsed.clone()
    }
}

/// 快速判断一个 CSV 是否像选片清单（只看表头）。
pub fn is_probable_list(path: &Path) -> bool {
    let Ok((text, _encoding)) = read_text(path) else {
        return false;
    };
    let Some(first_line) = py_splitlines(&text)
        .into_iter()
        .find(|line| !line.trim().is_empty())
    else {
        return false;
    };
    let delimiter = detect_delimiter(&text);
    let Ok(rows) = read_csv_rows(first_line, delimiter) else {
        return false;
    };
    let header: Vec<String> = rows
        .first()
        .map(|row| row.iter().map(|cell| cell.trim().to_string()).collect())
        .unwrap_or_default();
    let column_map = map_columns(&header, None);
    column_map.contains_key("name") && column_map.contains_key("status")
}

#[cfg(test)]
mod tests {
    //! 逐函数镜像 `tests/test_csv_reader.py`。

    use super::*;
    use crate::errors::SiungoError;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let path = std::env::temp_dir().join(format!(
                "siungo-csv-{}-{}-{}",
                tag,
                std::process::id(),
                n
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn join(&self, name: &str) -> PathBuf {
            self.path.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[derive(Clone, Copy)]
    enum Enc {
        Utf8Bom,
        Gb18030,
    }

    fn encode_text(text: &str, enc: Enc) -> Vec<u8> {
        match enc {
            Enc::Utf8Bom => {
                let mut bytes = vec![0xEF, 0xBB, 0xBF];
                bytes.extend_from_slice(text.as_bytes());
                bytes
            }
            Enc::Gb18030 => {
                let (bytes, _, _) = encoding_rs::GB18030.encode(text);
                bytes.into_owned()
            }
        }
    }

    fn write_list(
        dir: &Path,
        name: &str,
        header: &[&str],
        rows: &[Vec<&str>],
        delimiter: char,
        enc: Enc,
    ) -> PathBuf {
        let mut lines: Vec<String> = vec![header.join(&delimiter.to_string())];
        for row in rows {
            lines.push(row.join(&delimiter.to_string()));
        }
        let text = format!("{}\n", lines.join("\n"));
        let path = dir.join(name);
        fs::write(&path, encode_text(&text, enc)).unwrap();
        path
    }

    fn default_header() -> Vec<&'static str> {
        vec!["文件名", "状态", "留言", "拍摄时间"]
    }

    // 对应 tests/test_csv_reader.py::test_parse_standard_list
    #[test]
    fn test_parse_standard_list() {
        let tmp = TempDir::new("standard");
        let path = write_list(
            &tmp.path,
            "选片清单.csv",
            &default_header(),
            &[
                vec!["SIU0001.JPG", "保留"],
                vec!["SIU0002.JPG", "精修"],
                vec!["SIU0003.JPG", "不保留"],
            ],
            ',',
            Enc::Utf8Bom,
        );
        let parsed = parse_list(&path, None).unwrap();
        assert_eq!(
            parsed.rows.iter().map(|row| row.category).collect::<Vec<_>>(),
            vec![
                Some(Category::Keep),
                Some(Category::Retouch),
                Some(Category::Reject)
            ]
        );
        assert_eq!(
            parsed.rows.iter().map(|row| row.stem.as_str()).collect::<Vec<_>>(),
            vec!["SIU0001", "SIU0002", "SIU0003"]
        );
        assert_eq!(parsed.column_map["name"].as_str(), "文件名");
        assert_eq!(parsed.column_map["status"].as_str(), "状态");
        assert_eq!(parsed.column_map["time"].as_str(), "拍摄时间");
    }

    // 对应 tests/test_csv_reader.py::test_gbk_encoded_list
    #[test]
    fn test_gbk_encoded_list() {
        let tmp = TempDir::new("gbk");
        let path = write_list(
            &tmp.path,
            "选片清单.csv",
            &default_header(),
            &[vec!["A1.JPG", "保留"]],
            ',',
            Enc::Gb18030,
        );
        let parsed = parse_list(&path, None).unwrap();
        assert_eq!(parsed.rows[0].category, Some(Category::Keep));
        assert_ne!(parsed.encoding, "utf-8-sig");
    }

    // 对应 tests/test_csv_reader.py::test_tab_delimited_list
    #[test]
    fn test_tab_delimited_list() {
        let tmp = TempDir::new("tab");
        let path = write_list(
            &tmp.path,
            "选片清单.csv",
            &default_header(),
            &[vec!["A1.JPG", "精修"]],
            '\t',
            Enc::Utf8Bom,
        );
        let parsed = parse_list(&path, None).unwrap();
        assert_eq!(parsed.delimiter, "\t");
        assert_eq!(parsed.rows[0].category, Some(Category::Retouch));
    }

    // 对应 tests/test_csv_reader.py::test_header_synonyms
    #[test]
    fn test_header_synonyms() {
        let tmp = TempDir::new("synonym");
        let path = write_list(
            &tmp.path,
            "选片清单.csv",
            &["文件名称", "标记"],
            &[vec!["A1.JPG", "保留"]],
            ',',
            Enc::Utf8Bom,
        );
        let parsed = parse_list(&path, None).unwrap();
        assert_eq!(parsed.column_map["name"].as_str(), "文件名称");
        assert_eq!(parsed.column_map["status"].as_str(), "标记");
        assert_eq!(parsed.rows[0].category, Some(Category::Keep));
    }

    // 对应 tests/test_csv_reader.py::test_custom_column_override
    #[test]
    fn test_custom_column_override() {
        let tmp = TempDir::new("override");
        let path = write_list(
            &tmp.path,
            "选片清单.csv",
            &["照片编号", "结论"],
            &[vec!["A1.JPG", "保留"]],
            ',',
            Enc::Utf8Bom,
        );
        assert!(parse_list(&path, None).is_err());

        let mut overrides = BTreeMap::new();
        overrides.insert("name".to_string(), "照片编号".to_string());
        overrides.insert("status".to_string(), "结论".to_string());
        let parsed = parse_list(&path, Some(&overrides)).unwrap();
        assert_eq!(parsed.rows[0].category, Some(Category::Keep));
    }

    // 对应 tests/test_csv_reader.py::test_missing_required_column_raises
    #[test]
    fn test_missing_required_column_raises() {
        let tmp = TempDir::new("missing");
        let path = write_list(
            &tmp.path,
            "选片清单.csv",
            &["文件名", "形容"],
            &[vec!["A1.JPG", "保留"]],
            ',',
            Enc::Utf8Bom,
        );
        match parse_list(&path, None) {
            Err(SiungoError::NeedColumnMapping { headers, .. }) => {
                assert_eq!(headers, vec!["文件名".to_string(), "形容".to_string()]);
            }
            other => panic!("期望 NeedColumnMapping 错误，得到 {other:?}"),
        }
    }

    // 对应 tests/test_csv_reader.py::test_unknown_status_is_not_guessed
    #[test]
    fn test_unknown_status_is_not_guessed() {
        let tmp = TempDir::new("unknown");
        let path = write_list(
            &tmp.path,
            "选片清单.csv",
            &default_header(),
            &[vec!["A1.JPG", "待定"], vec!["A2.JPG", "保留"]],
            ',',
            Enc::Utf8Bom,
        );
        let parsed = parse_list(&path, None).unwrap();
        assert_eq!(parsed.rows[0].category, None);
        assert_eq!(parsed.rows[1].category, Some(Category::Keep));
        assert_eq!(unknown_statuses(&parsed), vec!["待定".to_string()]);
    }

    // 对应 tests/test_csv_reader.py::test_apply_status_mapping
    #[test]
    fn test_apply_status_mapping() {
        let tmp = TempDir::new("mapping");
        let path = write_list(
            &tmp.path,
            "选片清单.csv",
            &default_header(),
            &[vec!["A1.JPG", "待定"]],
            ',',
            Enc::Utf8Bom,
        );
        let parsed = parse_list(&path, None).unwrap();
        let mut mapping = BTreeMap::new();
        mapping.insert("待定".to_string(), Category::Retouch);
        let mapped = apply_status_mapping(&parsed, &mapping);
        assert_eq!(mapped.rows[0].category, Some(Category::Retouch));
        assert!(unknown_statuses(&mapped).is_empty());
    }

    // 对应 tests/test_csv_reader.py::test_status_synonyms（参数化 10 个子场景）
    #[test]
    fn test_status_synonyms() {
        let cases: &[(&str, Category)] = &[
            ("保留", Category::Keep),
            (" KEEP ", Category::Keep),
            ("Keep", Category::Keep),
            ("精修", Category::Retouch),
            ("不保留", Category::Reject),
            ("删除", Category::Reject),
            ("-", Category::Reject),
            ("×", Category::Reject),
            ("否", Category::Reject),
            ("NO", Category::Reject),
        ];
        for (status, expected) in cases {
            let tmp = TempDir::new("synonym");
            let path = write_list(
                &tmp.path,
                "选片清单.csv",
                &default_header(),
                &[vec!["A1.JPG", status]],
                ',',
                Enc::Utf8Bom,
            );
            let parsed = parse_list(&path, None).unwrap();
            assert_eq!(parsed.rows[0].category, Some(*expected), "状态取值 {status:?}");
        }
    }

    // 对应 tests/test_csv_reader.py::test_empty_status_is_unknown
    #[test]
    fn test_empty_status_is_unknown() {
        let tmp = TempDir::new("empty-status");
        let path = write_list(
            &tmp.path,
            "选片清单.csv",
            &default_header(),
            &[vec!["A1.JPG", ""]],
            ',',
            Enc::Utf8Bom,
        );
        let parsed = parse_list(&path, None).unwrap();
        assert_eq!(parsed.rows[0].category, None);
    }

    // 对应 tests/test_csv_reader.py::test_empty_file_raises
    #[test]
    fn test_empty_file_raises() {
        let tmp = TempDir::new("empty-file");
        let path = tmp.join("empty.csv");
        fs::write(&path, "").unwrap();
        match parse_list(&path, None) {
            Err(SiungoError::CsvParse(_)) => {}
            other => panic!("期望 CsvParse 错误，得到 {other:?}"),
        }
    }

    // 对应 tests/test_csv_reader.py::test_blank_rows_are_skipped
    #[test]
    fn test_blank_rows_are_skipped() {
        let tmp = TempDir::new("blank");
        let path = write_list(
            &tmp.path,
            "选片清单.csv",
            &default_header(),
            &[
                vec!["A1.JPG", "保留"],
                vec!["", ""],
                vec!["A2.JPG", "保留"],
            ],
            ',',
            Enc::Utf8Bom,
        );
        let parsed = parse_list(&path, None).unwrap();
        assert_eq!(parsed.rows.len(), 2);
    }

    // 对应 tests/test_csv_reader.py::test_is_probable_list
    #[test]
    fn test_is_probable_list() {
        let tmp = TempDir::new("probable");
        let good = write_list(
            &tmp.path,
            "good.csv",
            &default_header(),
            &[vec!["A1.JPG", "保留"]],
            ',',
            Enc::Utf8Bom,
        );
        let bad = tmp.join("other.csv");
        fs::write(&bad, "a,b,c\n1,2,3\n").unwrap();
        assert!(is_probable_list(&good));
        assert!(!is_probable_list(&bad));
    }
}