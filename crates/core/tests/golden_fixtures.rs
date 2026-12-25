//! 黄金夹具集成测试：Rust `siungo_core` 与 Python 参考实现输出逐条对齐。
//!
//! 夹具契约见 `fixtures/README.md`。本文件只读 `fixtures/` 下的 JSON / CSV，
//! 不把夹具反序列化成内部结构体，全部用 [`serde_json::Value`] 手工解析。

#![allow(clippy::unwrap_used)]
#![allow(clippy::expect_used)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use chrono::{Duration, Local, LocalResult, NaiveDateTime, Offset, TimeZone};
use serde_json::Value;

use siungo_core::config::AppConfig;
use siungo_core::csv_reader::{
    apply_status_mapping, is_probable_list, parse_list, resolve_status, unknown_statuses,
    DELIMITER_CANDIDATES, DEFAULT_UNKNOWN_CATEGORY, ENCODING_CANDIDATES,
};
use siungo_core::domain::{
    is_media_extension, is_video_name, normalise_stem, AssetFile, Category, ListRow, MoveAction,
    MovePlan, MoveRecord, Outcome, ParsedList, StemGroup, CSV_EXTENSION, IMAGE_EXTENSIONS,
    RAW_EXTENSIONS, SIDECAR_EXTENSIONS, VIDEO_EXTENSIONS,
};
use siungo_core::executor::{execute, human_size, Cancel, CancelFlag};
use siungo_core::layout::{ScanResult, WorkLayout};
use siungo_core::matcher::{match_rows, parse_shot_time};
use siungo_core::planner::{build_plan, PlanOptions};
use siungo_core::reporter::{
    build_rows, is_report_file, issues_detail_lines, summary_lines, write_report, REPORT_HEADER,
};

// ---------------------------------------------------------------- 基础工具

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn load_fixture(name: &str) -> Value {
    let path = fixtures_dir().join(name);
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("读取 {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("解析 {}: {e}", path.display()))
}

/// 路径归一：工作根目录写作 `<ROOT>`，反斜杠换成 `/`（顺序与 Python `norm()` 一致）。
fn norm(root: &Path, text: &str) -> String {
    text.replace(&root.display().to_string(), "<ROOT>")
        .replace('\\', "/")
}

/// 相对工作根的 POSIX 相对路径；无法去前缀时按归一显示串返回。
fn rel(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(rel) => rel.display().to_string().replace('\\', "/"),
        Err(_) => path.display().to_string().replace('\\', "/"),
    }
}

/// 与 `src/clock.rs` 的 `local_to_timestamp` 同一口径：本地墙钟 → Unix 秒。
fn local_to_timestamp(naive: NaiveDateTime) -> i64 {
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

fn mtime_from_local(local: &str, frac: f64) -> f64 {
    let naive = NaiveDateTime::parse_from_str(local, "%Y-%m-%d %H:%M:%S")
        .unwrap_or_else(|e| panic!("解析 mtime 时间 {local:?}: {e}"));
    local_to_timestamp(naive) as f64 + frac
}

fn local_of_timestamp(sec: i64) -> String {
    Local
        .timestamp_opt(sec, 0)
        .unwrap()
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// 确定性、可并行的临时根：进程 id + 原子计数 + case id。
fn temp_root(case_id: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let safe: String = case_id
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    let dir = std::env::temp_dir().join(format!(
        "siungo-golden-{}-{}-{}",
        std::process::id(),
        n,
        safe
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn cleanup(base: PathBuf) {
    let _ = fs::remove_dir_all(base);
}

fn str_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap().to_string())
        .collect()
}

fn str_map(value: &Value) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    if let Some(obj) = value.as_object() {
        for (key, val) in obj {
            map.insert(
                key.clone(),
                val.as_str().unwrap_or_default().to_string(),
            );
        }
    }
    map
}

fn category_of(value: &Value) -> Option<Category> {
    value.as_str().and_then(Category::from_value)
}

fn build_asset(root: &Path, file: &Value) -> AssetFile {
    let name = file["name"].as_str().unwrap().to_string();
    let path = root.join(file["path"].as_str().unwrap());
    let mtime = mtime_from_local(
        file["mtime_local"].as_str().unwrap(),
        file["mtime_frac"].as_f64().unwrap(),
    );
    AssetFile {
        path,
        stem: normalise_stem(&name),
        ext: file["ext"].as_str().unwrap().to_string(),
        is_video: file["is_video"].as_bool().unwrap(),
        mtime,
        size: file["size"].as_u64().unwrap(),
    }
}

fn build_groups(root: &Path, groups_json: &Value) -> BTreeMap<String, StemGroup> {
    let mut map = BTreeMap::new();
    for group in groups_json.as_array().unwrap() {
        let stem = group["stem"].as_str().unwrap().to_string();
        let files = group["files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| build_asset(root, file))
            .collect();
        map.insert(stem.clone(), StemGroup { stem, files });
    }
    map
}

fn build_row(row: &Value) -> ListRow {
    ListRow {
        line_no: row["line_no"].as_u64().unwrap() as usize,
        raw_name: row["raw_name"].as_str().unwrap().to_string(),
        stem: row["stem"].as_str().unwrap().to_string(),
        status_raw: row["status_raw"].as_str().unwrap().to_string(),
        category: category_of(&row["category"]),
        shot_time: row["shot_time"].as_str().unwrap().to_string(),
        remark: row["remark"].as_str().unwrap().to_string(),
    }
}

/// 由夹具 `parsed` 段构造 [`ParsedList`]；`path` 里的 `<ROOT>` 占位还原为真实绝对路径。
fn build_parsed(root: &Path, parsed: &Value) -> ParsedList {
    let raw_path = parsed["path"].as_str().unwrap();
    let path = if let Some(rest) = raw_path.strip_prefix("<ROOT>/") {
        root.join(rest)
    } else if raw_path == "<ROOT>" {
        root.to_path_buf()
    } else {
        root.join(raw_path)
    };
    let rows = parsed["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(build_row)
        .collect();
    ParsedList {
        path,
        encoding: parsed["encoding"].as_str().unwrap().to_string(),
        delimiter: parsed["delimiter"].as_str().unwrap().to_string(),
        column_map: str_map(&parsed["column_map"]),
        rows,
    }
}

// ---------------------------------------------------------------- 1. domain

#[test]
fn golden_domain() {
    let d = load_fixture("domain.json");

    let category_order: Vec<&str> = Category::ORDER.iter().map(|c| c.value()).collect();
    assert_eq!(category_order, str_list(&d["category_order"]), "category_order");

    for entry in d["category_is_classification"].as_array().unwrap() {
        let category = Category::from_value(entry["category"].as_str().unwrap()).unwrap();
        assert_eq!(
            category.is_classification(),
            entry["expected"].as_bool().unwrap(),
            "category_is_classification {}",
            entry["category"]
        );
    }

    let outcome_order: Vec<&str> = Outcome::ORDER.iter().map(|o| o.value()).collect();
    assert_eq!(outcome_order, str_list(&d["outcome_order"]), "outcome_order");

    for entry in d["outcome_values"].as_array().unwrap() {
        let value = entry["value"].as_str().unwrap();
        let outcome = Outcome::ALL
            .iter()
            .copied()
            .find(|o| o.value() == value)
            .unwrap_or_else(|| panic!("未知 outcome {value}"));
        assert_eq!(outcome.value(), value, "outcome value {value}");
        assert_eq!(
            outcome.order(),
            entry["order"].as_u64().unwrap() as usize,
            "outcome order {value}"
        );
    }

    let mut video: Vec<String> = VIDEO_EXTENSIONS.iter().map(|s| s.to_string()).collect();
    video.sort();
    assert_eq!(video, str_list(&d["video_extensions"]), "video_extensions");

    let mut image: Vec<String> = IMAGE_EXTENSIONS.iter().map(|s| s.to_string()).collect();
    image.sort();
    assert_eq!(image, str_list(&d["image_extensions"]), "image_extensions");

    let mut raw: Vec<String> = RAW_EXTENSIONS.iter().map(|s| s.to_string()).collect();
    raw.sort();
    assert_eq!(raw, str_list(&d["raw_extensions"]), "raw_extensions");

    let mut media: Vec<String> = VIDEO_EXTENSIONS
        .iter()
        .chain(IMAGE_EXTENSIONS.iter())
        .chain(RAW_EXTENSIONS.iter())
        .map(|s| s.to_string())
        .collect();
    media.sort();
    assert_eq!(media, str_list(&d["media_extensions"]), "media_extensions");

    let mut sidecar: Vec<String> = SIDECAR_EXTENSIONS.iter().map(|s| s.to_string()).collect();
    sidecar.sort();
    assert_eq!(sidecar, str_list(&d["sidecar_extensions"]), "sidecar_extensions");

    // 正向校验：每个媒体扩展名都应被 `is_media_extension` 识别。
    for ext in &media {
        assert!(is_media_extension(ext), "is_media_extension {ext}");
    }

    assert_eq!(CSV_EXTENSION, d["csv_extension"].as_str().unwrap());

    for entry in d["normalise_stem"].as_array().unwrap() {
        let raw = entry["raw"].as_str().unwrap();
        assert_eq!(
            normalise_stem(raw),
            entry["expected"].as_str().unwrap(),
            "normalise_stem {raw:?}"
        );
    }

    for entry in d["is_video_name"].as_array().unwrap() {
        let raw = entry["raw"].as_str().unwrap();
        assert_eq!(
            is_video_name(raw),
            entry["expected"].as_bool().unwrap(),
            "is_video_name {raw:?}"
        );
    }
}

// ---------------------------------------------------------------- 2. csv_reader

#[test]
fn golden_csv_reader() {
    let d = load_fixture("csv_reader.json");

    let enc: Vec<String> = ENCODING_CANDIDATES.iter().map(|s| s.to_string()).collect();
    assert_eq!(enc, str_list(&d["encoding_candidates"]), "encoding_candidates");
    let delim: Vec<String> = DELIMITER_CANDIDATES.iter().map(|c| c.to_string()).collect();
    assert_eq!(delim, str_list(&d["delimiter_candidates"]), "delimiter_candidates");
    assert_eq!(
        DEFAULT_UNKNOWN_CATEGORY.value(),
        d["default_unknown_category"].as_str().unwrap()
    );

    for entry in d["status_lookup"].as_array().unwrap() {
        let input = entry["input"].as_str().unwrap();
        let got = resolve_status(input);
        match entry["expected"].as_str() {
            Some(expected) => assert_eq!(
                got.map(|c| c.value()),
                Some(expected),
                "status_lookup {input:?}"
            ),
            None => assert!(got.is_none(), "status_lookup {input:?}"),
        }
    }

    let fixtures = fixtures_dir();

    for case in d["column_cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let path = fixtures.join(case["file"].as_str().unwrap());
        let overrides: Option<BTreeMap<String, String>> =
            case["overrides"].as_object().map(|_| str_map(&case["overrides"]));
        let result = parse_list(&path, overrides.as_ref());

        if let Some(expected_err) = case["error"].as_str() {
            let err = result.expect_err(&format!("case {id}: 应报错"));
            assert_eq!(err.message(), expected_err, "case {id}: error message");
            continue;
        }

        let parsed = result.unwrap_or_else(|_| panic!("case {id}: 应解析成功"));
        let e = &case["expected"];
        assert_eq!(parsed.encoding, e["encoding"].as_str().unwrap(), "case {id}: encoding");
        assert_eq!(
            parsed.delimiter,
            e["delimiter"].as_str().unwrap(),
            "case {id}: delimiter"
        );
        assert_eq!(
            parsed.column_map,
            str_map(&e["column_map"]),
            "case {id}: column_map"
        );

        let rows = e["rows"].as_array().unwrap();
        assert_eq!(parsed.rows.len(), rows.len(), "case {id}: rows count");
        for (i, (got, exp)) in parsed.rows.iter().zip(rows.iter()).enumerate() {
            assert_eq!(got.line_no, exp["line_no"].as_u64().unwrap() as usize, "case {id} row {i} line_no");
            assert_eq!(got.raw_name, exp["raw_name"].as_str().unwrap(), "case {id} row {i} raw_name");
            assert_eq!(got.stem, exp["stem"].as_str().unwrap(), "case {id} row {i} stem");
            assert_eq!(got.status_raw, exp["status_raw"].as_str().unwrap(), "case {id} row {i} status_raw");
            assert_eq!(got.category, category_of(&exp["category"]), "case {id} row {i} category");
            assert_eq!(got.shot_time, exp["shot_time"].as_str().unwrap(), "case {id} row {i} shot_time");
            assert_eq!(got.remark, exp["remark"].as_str().unwrap(), "case {id} row {i} remark");
        }
        assert_eq!(
            unknown_statuses(&parsed),
            str_list(&e["unknown_statuses"]),
            "case {id}: unknown_statuses"
        );
        assert_eq!(
            parsed.unique_stems(),
            e["unique_stems"].as_u64().unwrap() as usize,
            "case {id}: unique_stems"
        );
    }

    for case in d["mapping_cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let path = fixtures.join(case["file"].as_str().unwrap());
        let parsed = parse_list(&path, None).unwrap_or_else(|_| panic!("case {id}: parse"));
        let mapping: BTreeMap<String, Category> = case["mapping"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, val)| {
                (
                    key.clone(),
                    Category::from_value(val.as_str().unwrap()).unwrap(),
                )
            })
            .collect();
        let mapped = apply_status_mapping(&parsed, &mapping);
        let expected_categories: Vec<Option<Category>> = case["expected_categories"]
            .as_array()
            .unwrap()
            .iter()
            .map(category_of)
            .collect();
        let got_categories: Vec<Option<Category>> = mapped.rows.iter().map(|r| r.category).collect();
        assert_eq!(got_categories, expected_categories, "case {id}: expected_categories");
        assert_eq!(
            unknown_statuses(&mapped),
            str_list(&case["unknown_statuses_after"]),
            "case {id}: unknown_statuses_after"
        );
    }

    for case in d["probable_cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let path = fixtures.join(case["file"].as_str().unwrap());
        assert_eq!(
            is_probable_list(&path),
            case["expected"].as_bool().unwrap(),
            "case {id}: probable"
        );
    }
}

// ---------------------------------------------------------------- 3. matcher

#[test]
fn golden_matcher() {
    let d = load_fixture("matcher.json");

    for entry in d["shot_time_cases"].as_array().unwrap() {
        let input = entry["input"].as_str().unwrap();
        let got = parse_shot_time(input);
        match entry["local"].as_str() {
            Some(expected) => assert_eq!(
                got.map(local_of_timestamp),
                Some(expected.to_string()),
                "shot_time {input:?}"
            ),
            None => assert!(got.is_none(), "shot_time {input:?}"),
        }
    }

    for case in d["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let base = temp_root(id);
        let candidates = build_groups(&base, &case["candidates"]);
        let rows: Vec<ListRow> = case["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(build_row)
            .collect();
        let parsed = ParsedList {
            path: base.join("选片清单.csv"),
            encoding: "utf-8".to_string(),
            delimiter: ",".to_string(),
            column_map: BTreeMap::new(),
            rows,
        };
        let fallback_by_time = case["fallback_by_time"].as_bool().unwrap();
        let outcome = match_rows(&parsed, &candidates, fallback_by_time);

        let e = &case["expected"];
        assert_line_map(&outcome.by_stem, &e["by_stem"], &format!("case {id} by_stem"));
        assert_line_map(
            &outcome.by_stem_suffix,
            &e["by_stem_suffix"],
            &format!("case {id} by_stem_suffix"),
        );
        assert_line_map(&outcome.by_time, &e["by_time"], &format!("case {id} by_time"));
        assert_line_map(&outcome.matched(), &e["matched"], &format!("case {id} matched"));

        let unmatched: Vec<usize> = outcome.unmatched.iter().map(|r| r.line_no).collect();
        assert_eq!(unmatched, str_u64_list(&e["unmatched"]), "case {id}: unmatched");

        let ambiguous: Vec<(usize, Vec<String>)> = outcome
            .ambiguous
            .iter()
            .map(|(row, stems)| (row.line_no, stems.clone()))
            .collect();
        let expected_ambiguous: Vec<(usize, Vec<String>)> = e["ambiguous"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                (
                    item["line_no"].as_u64().unwrap() as usize,
                    str_list(&item["stems"]),
                )
            })
            .collect();
        assert_eq!(ambiguous, expected_ambiguous, "case {id}: ambiguous");

        let mut unreadable: Vec<String> = outcome.unreadable_time_stems.iter().cloned().collect();
        unreadable.sort();
        assert_eq!(unreadable, str_list(&e["unreadable_time_stems"]), "case {id}: unreadable_time_stems");

        cleanup(base);
    }
}

fn assert_line_map(got: &BTreeMap<String, ListRow>, expected: &Value, label: &str) {
    let expected = expected.as_object().unwrap();
    assert_eq!(got.len(), expected.len(), "{label} len");
    for (key, value) in expected {
        let expected_line = value.as_u64().unwrap() as usize;
        let got_line = got.get(key).map(|row| row.line_no);
        assert_eq!(got_line, Some(expected_line), "{label} {key}");
    }
}

fn str_u64_list(value: &Value) -> Vec<usize> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_u64().unwrap() as usize)
        .collect()
}

// ---------------------------------------------------------------- 4. planner

#[test]
fn golden_planner() {
    let d = load_fixture("planner.json");

    for case in d["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let base = temp_root(id);
        let root_name = case["layout"]["root_name"].as_str().unwrap();
        let root = base.join(root_name);
        fs::create_dir_all(&root).unwrap();

        for rel_path in case["files"].as_array().unwrap() {
            let target = root.join(rel_path.as_str().unwrap());
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&target, b"").unwrap();
        }

        let layout = match case["layout"]["output_names"].as_object() {
            Some(names) => {
                let mut names_map = BTreeMap::new();
                for (key, val) in names {
                    names_map.insert(Category::from_value(key).unwrap(), val.as_str().unwrap().to_string());
                }
                WorkLayout::with_names(&root, names_map)
            }
            None => WorkLayout::new(&root),
        };
        let candidates = build_groups(&root, &case["candidates"]);
        let placed = build_groups(&root, &case["placed"]);
        let csv_candidates = case["csv_candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| root.join(item.as_str().unwrap()))
            .collect();
        let scan = ScanResult { layout, candidates, placed, csv_candidates };
        let parsed = build_parsed(&root, &case["parsed"]);
        let options = PlanOptions {
            extract_videos: case["extract_videos"].as_bool().unwrap(),
            fallback_by_time: case["fallback_by_time"].as_bool().unwrap(),
        };

        let plan = build_plan(&scan, &parsed, options);

        if let Some(expected_err) = case["expected_error"].as_str() {
            let err = plan.expect_err(&format!("case {id}: 应报错"));
            assert_eq!(err.message(), expected_err, "case {id}: error message");
            cleanup(base);
            continue;
        }

        let plan = plan.unwrap_or_else(|_| panic!("case {id}: 应成功"));
        let e = case["expected"].as_object().unwrap();

        assert_eq!(
            norm(&root, &plan.work_root.display().to_string()),
            e["work_root"].as_str().unwrap(),
            "case {id}: work_root"
        );
        assert_eq!(
            norm(&root, &plan.list_path.display().to_string()),
            e["list_path"].as_str().unwrap(),
            "case {id}: list_path"
        );

        let exp_actions = e["actions"].as_array().unwrap();
        assert_eq!(plan.actions.len(), exp_actions.len(), "case {id}: actions count");
        for (i, (got, exp)) in plan.actions.iter().zip(exp_actions.iter()).enumerate() {
            assert_eq!(got.stem, exp["stem"].as_str().unwrap(), "case {id} action {i} stem");
            assert_eq!(got.category.value(), exp["category"].as_str().unwrap(), "case {id} action {i} category");
            assert_eq!(rel(&root, &got.source), exp["source"].as_str().unwrap(), "case {id} action {i} source");
            assert_eq!(rel(&root, &got.target), exp["target"].as_str().unwrap(), "case {id} action {i} target");
            assert_eq!(got.size, exp["size"].as_u64().unwrap(), "case {id} action {i} size");
        }

        let exp_issues = e["issues"].as_array().unwrap();
        assert_eq!(plan.issues.len(), exp_issues.len(), "case {id}: issues count");
        for (i, (got, exp)) in plan.issues.iter().zip(exp_issues.iter()).enumerate() {
            assert_eq!(got.stem, exp["stem"].as_str().unwrap(), "case {id} issue {i} stem");
            assert_eq!(got.outcome.value(), exp["outcome"].as_str().unwrap(), "case {id} issue {i} outcome");
            let got_path = got.path.as_ref().map(|p| rel(&root, p));
            assert_eq!(got_path.as_deref(), exp["path"].as_str(), "case {id} issue {i} path");
            assert_eq!(norm(&root, &got.detail), exp["detail"].as_str().unwrap(), "case {id} issue {i} detail");
            let exp_line = exp["line_no"].as_u64().map(|n| n as usize);
            assert_eq!(got.line_no, exp_line, "case {id} issue {i} line_no");
        }

        assert_eq!(plan.total_files(), e["total_files"].as_u64().unwrap() as usize, "case {id}: total_files");
        assert_eq!(plan.total_bytes(), e["total_bytes"].as_u64().unwrap(), "case {id}: total_bytes");

        let exp_counts = e["counts_by_category"].as_array().unwrap();
        let counts = plan.counts_by_category();
        assert_eq!(counts.len(), exp_counts.len(), "case {id}: counts count");
        for (i, ((category, (stems, files)), exp)) in counts.iter().zip(exp_counts.iter()).enumerate() {
            assert_eq!(category.value(), exp["category"].as_str().unwrap(), "case {id} count {i} category");
            assert_eq!(*stems, exp["stems"].as_u64().unwrap() as usize, "case {id} count {i} stems");
            assert_eq!(*files, exp["files"].as_u64().unwrap() as usize, "case {id} count {i} files");
        }

        let mut covered: Vec<String> = plan.covered_stems().iter().cloned().collect();
        covered.sort();
        assert_eq!(covered, str_list(&e["covered_stems"]), "case {id}: covered_stems");

        cleanup(base);
    }
}

// ---------------------------------------------------------------- 5. executor

#[test]
fn golden_executor() {
    let d = load_fixture("executor.json");

    for entry in d["human_size"].as_array().unwrap() {
        let bytes = entry["bytes"].as_u64().unwrap();
        assert_eq!(
            human_size(bytes),
            entry["expected"].as_str().unwrap(),
            "human_size {bytes}"
        );
    }

    for case in d["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let base = temp_root(id);
        let root = base.clone();

        for (rel_path, size) in case["files"].as_object().unwrap() {
            let target = root.join(rel_path);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            let n = size.as_u64().unwrap() as usize;
            fs::write(&target, vec![b'x'; n]).unwrap();
        }

        let actions: Vec<MoveAction> = case["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|action| MoveAction {
                stem: action["stem"].as_str().unwrap().to_string(),
                category: Category::from_value(action["category"].as_str().unwrap()).unwrap(),
                source: root.join(action["source"].as_str().unwrap()),
                target: root.join(action["target"].as_str().unwrap()),
                size: 0,
            })
            .collect();
        let plan = MovePlan {
            work_root: root.clone(),
            list_path: root.join("清单.csv"),
            actions,
            issues: Vec::new(),
        };

        let cancel_after = case["cancel_after"].as_u64().map(|n| n as usize);
        let flag = CancelFlag::new();
        let mut progress: Vec<(usize, usize)> = Vec::new();
        let cancel: Option<&dyn Cancel> = cancel_after.map(|_| &flag as &dyn Cancel);

        {
            let flag_cb = flag.clone();
            let mut cb = |index: usize, total: usize, _record: &MoveRecord| {
                progress.push((index, total));
                if let Some(n) = cancel_after {
                    if index == n {
                        flag_cb.cancel();
                    }
                }
            };
            let result = execute(&plan, cancel, Some(&mut cb));

            let e = case["expected"].as_object().unwrap();
            assert_eq!(result.cancelled, e["cancelled"].as_bool().unwrap(), "case {id}: cancelled");
            assert_records(&root, &result.moved, &e["moved"], &format!("case {id} moved"));
            assert_records(&root, &result.skipped, &e["skipped"], &format!("case {id} skipped"));
            assert_records(&root, &result.failed, &e["failed"], &format!("case {id} failed"));

            let mut remaining: Vec<String> = Vec::new();
            collect_files(&root, &root, &mut remaining);
            remaining.sort();
            assert_eq!(remaining, str_list(&e["remaining_files"]), "case {id}: remaining_files");

            let expected_progress: Vec<(usize, usize)> = e["progress"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_u64().unwrap() as usize, p[1].as_u64().unwrap() as usize))
                .collect();
            assert_eq!(progress, expected_progress, "case {id}: progress");

            assert!(!result.started_at.is_empty(), "case {id}: started_at");
            assert!(!result.finished_at.is_empty(), "case {id}: finished_at");
        }

        cleanup(base);
    }
}

fn assert_records(root: &Path, got: &[MoveRecord], expected: &Value, label: &str) {
    let expected = expected.as_array().unwrap();
    assert_eq!(got.len(), expected.len(), "{label} len");
    for (i, (g, e)) in got.iter().zip(expected.iter()).enumerate() {
        assert_eq!(g.stem, e["stem"].as_str().unwrap(), "{label} {i} stem");
        assert_eq!(g.category.value(), e["category"].as_str().unwrap(), "{label} {i} category");
        assert_eq!(rel(root, &g.source), e["source"].as_str().unwrap(), "{label} {i} source");
        assert_eq!(rel(root, &g.target), e["target"].as_str().unwrap(), "{label} {i} target");
        assert_eq!(g.outcome.value(), e["outcome"].as_str().unwrap(), "{label} {i} outcome");
        assert_eq!(norm(root, &g.detail), e["detail"].as_str().unwrap(), "{label} {i} detail");
    }
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            out.push(rel(root, &path));
        } else if path.is_dir() {
            collect_files(root, &path, out);
        }
    }
}

// ---------------------------------------------------------------- 6. reporter

#[test]
fn golden_reporter() {
    let d = load_fixture("reporter.json");

    let header: Vec<&str> = REPORT_HEADER.to_vec();
    assert_eq!(header, str_list(&d["report_header"]).iter().map(|s| s.as_str()).collect::<Vec<_>>());

    for entry in d["is_report_file"].as_array().unwrap() {
        let name = entry["name"].as_str().unwrap();
        assert_eq!(
            is_report_file(Path::new(name)),
            entry["expected"].as_bool().unwrap(),
            "is_report_file {name}"
        );
    }

    for case in d["cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let base = temp_root(id);
        let root = base.join(case["layout"]["root_name"].as_str().unwrap());
        fs::create_dir_all(&root).unwrap();

        for rel_path in case["files"].as_array().unwrap() {
            let target = root.join(rel_path.as_str().unwrap());
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&target, b"").unwrap();
        }

        let layout = WorkLayout::new(&root);
        let candidates = build_groups(&root, &case["candidates"]);
        let placed = build_groups(&root, &case["placed"]);
        let csv_candidates = case["csv_candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| root.join(item.as_str().unwrap()))
            .collect();
        let scan = ScanResult { layout, candidates, placed, csv_candidates };
        let parsed = build_parsed(&root, &case["parsed"]);
        let options = PlanOptions {
            extract_videos: case["extract_videos"].as_bool().unwrap(),
            fallback_by_time: case["fallback_by_time"].as_bool().unwrap(),
        };
        let plan = build_plan(&scan, &parsed, options).unwrap_or_else(|_| panic!("case {id}: plan"));

        let result: Option<siungo_core::domain::ExecutionResult> = if case["executed"].as_bool().unwrap() {
            let flag = CancelFlag::new();
            Some(execute(&plan, Some(&flag), None))
        } else {
            None
        };

        let e = case["expected"].as_object().unwrap();

        let rows = build_rows(&plan, result.as_ref());
        let got_rows: Vec<Vec<String>> = rows
            .iter()
            .map(|row| row.iter().map(|cell| norm(&root, cell)).collect())
            .collect();
        let exp_rows: Vec<Vec<String>> = e["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| {
                row.as_array()
                    .unwrap()
                    .iter()
                    .map(|cell| cell.as_str().unwrap().to_string())
                    .collect()
            })
            .collect();
        assert_eq!(got_rows, exp_rows, "case {id}: rows");

        let summary: Vec<String> = summary_lines(&plan, result.as_ref())
            .iter()
            .map(|line| norm(&root, line))
            .collect();
        assert_eq!(summary, str_list(&e["summary_lines"]), "case {id}: summary_lines");

        let issues: Vec<String> = issues_detail_lines(&plan)
            .iter()
            .map(|line| norm(&root, line))
            .collect();
        assert_eq!(issues, str_list(&e["issues_detail_lines"]), "case {id}: issues_detail_lines");

        let report_path = root.join("golden_report.csv");
        write_report(&plan, result.as_ref(), Some(&report_path))
            .unwrap_or_else(|_| panic!("case {id}: write_report"));
        let bytes = fs::read(&report_path).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert_eq!(norm(&root, &text), e["report_csv"].as_str().unwrap(), "case {id}: report_csv");

        cleanup(base);
    }
}

// ---------------------------------------------------------------- 7. config

#[test]
fn golden_config() {
    let d = load_fixture("config.json");

    let default = AppConfig::default();
    assert_eq!(
        serde_json::to_value(&default).unwrap(),
        d["defaults"],
        "defaults"
    );

    for case in d["load_cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let base = temp_root(id);
        let path = base.join("config.json");
        match case["raw"].as_str() {
            Some(raw) => fs::write(&path, raw).unwrap(),
            None => {
                if path.exists() {
                    fs::remove_file(&path).unwrap();
                }
            }
        }
        let cfg = AppConfig::load(Some(&path));
        assert_eq!(
            serde_json::to_value(&cfg).unwrap(),
            case["expected"],
            "case {id}: load"
        );
        cleanup(base);
    }

    for case in d["save_cases"].as_array().unwrap() {
        let id = case["id"].as_str().unwrap();
        let base = temp_root(id);
        let path = base.join("config.json");
        let cfg: AppConfig = serde_json::from_value(case["config"].clone())
            .unwrap_or_else(|_| panic!("case {id}"));
        cfg.save(Some(&path));
        let text = fs::read_to_string(&path).unwrap_or_else(|_| panic!("case {id} read"));
        assert_eq!(text, case["expected_text"].as_str().unwrap(), "case {id}: save text");
        cleanup(base);
    }
}
