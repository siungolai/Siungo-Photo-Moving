//! 运行配置：存在 `%APPDATA%\SiungoPhotoMoving\config.json`。
//!
//! 逐模块对齐 Python `config.py`。这里也是**唯一**做「字符串 ↔ Category」适配的地方：
//! `config.json` 的键只能是字符串，代码里一律用 `Category` 当键。

use crate::domain::Category;
use crate::layout::{default_output_dir_names, WorkLayout};
use crate::paths::{app_data_dir, path_exists};
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const CONFIG_FILE_NAME: &str = "config.json";

/// 跨次运行记住的东西。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppConfig {
    pub last_work_dir: String,
    pub extract_videos: bool,
    pub fallback_by_time: bool,
    pub write_report: bool,
    /// light | dark | system
    pub appearance: String,
    /// 分类 -> 输出文件夹名（始终包含四个分类；缺的用默认）。
    pub output_dir_names: BTreeMap<Category, String>,
    pub window_geometry: String,
    /// 是否自动检查更新（默认开启；2026-12-27 #56 真机 E2E 产生 EVIDENCE 行后转正为 on，
    /// 依据 `evidence/2026-12-27-56-release-v2.1.0/SUMMARY.md`，PIPE-FLAG-002；开关引入 issue #53，
    /// 原到期日 2027-02-24；保留为用户设置项，可在界面显式关闭）。
    pub auto_update: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            last_work_dir: String::new(),
            extract_videos: true,
            fallback_by_time: true,
            write_report: false,
            appearance: "light".to_string(),
            output_dir_names: default_output_dir_names(),
            window_geometry: String::new(),
            auto_update: true,
        }
    }
}

impl AppConfig {
    /// 读取配置；文件不存在、读不出来、不是 JSON 对象都回退默认值。
    ///
    /// 与 Python `config.py: AppConfig.load` 的边界对照：
    /// - 文件不存在 → 默认值；`OSError` / 坏 JSON → 警告 + 默认值（与 Python 相同）。
    /// - 非 UTF-8 字节：Python 的 `read_text(encoding="utf-8")` 抛 `UnicodeDecodeError`
    ///   （不被 `except (OSError, json.JSONDecodeError)` 捕获，向上抛出）。这里不复制崩溃，
    ///   按“读不出来”警告 + 默认值（见 issue #24）。
    pub fn load(path: Option<&Path>) -> AppConfig {
        let target = path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| app_data_dir().join(CONFIG_FILE_NAME));
        if !path_exists(&target) {
            return AppConfig::default();
        }
        let raw = match fs::read_to_string(&target) {
            Ok(text) => text,
            Err(exc) => {
                log::warn!("配置文件无法读取，改用默认配置：{exc}");
                return AppConfig::default();
            }
        };
        match serde_json::from_str::<Value>(&raw) {
            Ok(value) => AppConfig::from_json_value(&value),
            Err(exc) => {
                log::warn!("配置文件无法读取，改用默认配置：{exc}");
                AppConfig::default()
            }
        }
    }

    /// 从 JSON 值读取配置，取值语义对齐 Python `config.py: AppConfig.load`。
    ///
    /// Python 用 `cls(**data)` 把认识的键原样存进 dataclass，读取处自己解释类型：
    /// - 三个布尔开关（`extract_videos` / `fallback_by_time` / `write_report`）在 Python 里
    ///   一律按真值使用（`if not extract_videos:`、`if self.settings.write_report:`），
    ///   所以手改 JSON 里的任意值（`"no"`、`0`、`""`、`[]`、`null`…）都按 Python `bool(value)`
    ///   的真值语义归一成 `bool`。`save()` 写回的是归一后的 `true`/`false`（Python 把原始值
    ///   原样写回：读取处行为一致，落盘文本不同）。
    /// - `appearance` / `last_work_dir` / `window_geometry`：字符串原样保留；不是字符串时
    ///   Python 会保留原值并在界面层抛异常（`install_theme(123)` → `AttributeError`、
    ///   `Path(123)` → `TypeError`、`geometry(123)` → Tcl 报错）。这里不复制崩溃，回退该字段
    ///   默认值并记警告（见 issue #24）。
    /// - `output_dir_names`：`_names_from_json` 的规则不变（只认「认识的分类名 + 非空字符串」）。
    pub fn from_json_value(value: &Value) -> AppConfig {
        let mut config = AppConfig::default();
        let Some(map) = value.as_object() else {
            return config;
        };
        if let Some(v) = map.get("extract_videos") {
            config.extract_videos = python_truthy(v);
        }
        if let Some(v) = map.get("fallback_by_time") {
            config.fallback_by_time = python_truthy(v);
        }
        if let Some(v) = map.get("write_report") {
            config.write_report = python_truthy(v);
        }
        if let Some(v) = map.get("last_work_dir") {
            config.last_work_dir = string_or_default(v, "last_work_dir", "");
        }
        if let Some(v) = map.get("appearance") {
            config.appearance = string_or_default(v, "appearance", "light");
        }
        if let Some(v) = map.get("window_geometry") {
            config.window_geometry = string_or_default(v, "window_geometry", "");
        }
        config.output_dir_names = names_from_json(map.get("output_dir_names"));
        // `auto_update` 是新键，无 Python 真值历史包袱：严格只认 JSON 布尔；
        // 缺键取默认 true（默认开启，依据 2026-12-27 #56 EVIDENCE 行 `evidence/2026-12-27-56-release-v2.1.0/SUMMARY.md`，
        // PIPE-FLAG-002；原到期日 2027-02-24），字符串/数字/null/数组/对象一律警告并回退 true。
        if let Some(v) = map.get("auto_update") {
            config.auto_update = match v.as_bool() {
                Some(flag) => flag,
                None => {
                    log::warn!("配置里的 auto_update 不是布尔值，改用默认值 true：{v}");
                    true
                }
            };
        }
        config
    }

    /// 保存配置；写不出来只记警告（配置丢了可以再设，程序不能崩）。
    pub fn save(&self, path: Option<&Path>) {
        let target = path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| app_data_dir().join(CONFIG_FILE_NAME));
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                if let Err(exc) = fs::create_dir_all(parent) {
                    log::warn!("配置无法保存：{exc}");
                    return;
                }
            }
        }
        let text = match serde_json::to_string_pretty(self) {
            Ok(text) => text,
            Err(exc) => {
                log::warn!("配置无法保存：{exc}");
                return;
            }
        };
        if let Err(exc) = fs::write(&target, text) {
            log::warn!("配置无法保存：{exc}");
        }
    }

    /// 按当前设置描述一个工作目录（只提供文件夹名）。
    pub fn layout_for(&self, root: impl Into<PathBuf>) -> WorkLayout {
        WorkLayout::with_names(root, self.output_dir_names.clone())
    }
}

/// Python `bool(value)` 的真值语义：`None` / `False` / `0` / `0.0` / 空串 / 空列表 / 空对象为假，
/// 其余为真（含非空字符串 `"false"`、`"0"` 与非空对象）。
fn python_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => match number.as_f64() {
            Some(f) => f != 0.0,
            None => true,
        },
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// 字符串字段：JSON 字符串原样取用；其他类型回退字段默认值并警告
/// （Python 保留原值、稍后在界面层崩溃，见 issue #24）。
fn string_or_default(value: &Value, field: &str, default: &str) -> String {
    match value.as_str() {
        Some(text) => text.to_string(),
        None => {
            log::warn!("配置里的 {field} 不是字符串，改用默认值：{value}");
            default.to_string()
        }
    }
}

/// 把 config.json 里的输出目录名读成 `Category` 键的字典。
///
/// config.json 是人可以手改的，改坏了不能把程序打挂：只认「认识的分类名 + 非空字符串」，
/// 其余一律回退默认。
fn names_from_json(raw: Option<&Value>) -> BTreeMap<Category, String> {
    let mut names = default_output_dir_names();
    match raw {
        None | Some(Value::Null) => {}
        Some(Value::Object(map)) => {
            for (key, value) in map {
                let Some(name) = value.as_str() else {
                    continue;
                };
                if name.is_empty() {
                    continue;
                }
                match Category::from_value(key) {
                    Some(category) => {
                        names.insert(category, name.to_string());
                    }
                    None => log::warn!("配置里的输出目录名有未知分类，忽略：{key:?}"),
                }
            }
        }
        Some(other) => {
            // 空串与 None / {} 一样静默回退默认；其余才告警（与 Python 的 `raw not in (None, {}, "")` 对齐）。
            let quiet = other.as_str().is_some_and(str::is_empty);
            if !quiet {
                log::warn!("配置里的输出目录名不是字典，改用默认值：{other}");
            }
        }
    }
    names
}

impl Serialize for AppConfig {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // 字段顺序与 Python `dataclasses.asdict` 一致：last_work_dir → … → window_geometry → auto_update。
        let mut state = serializer.serialize_struct("AppConfig", 8)?;
        state.serialize_field("last_work_dir", &self.last_work_dir)?;
        state.serialize_field("extract_videos", &self.extract_videos)?;
        state.serialize_field("fallback_by_time", &self.fallback_by_time)?;
        state.serialize_field("write_report", &self.write_report)?;
        state.serialize_field("appearance", &self.appearance)?;
        state.serialize_field("output_dir_names", &self.output_dir_names)?;
        state.serialize_field("window_geometry", &self.window_geometry)?;
        state.serialize_field("auto_update", &self.auto_update)?;
        state.end()
    }
}

impl<'de> Deserialize<'de> for AppConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(AppConfig::from_json_value(&value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn test_temp_dir(tag: &str) -> PathBuf {
        let pid = std::process::id();
        let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("siungo_config_{tag}_{pid}_{n}"));
        fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    fn clean_up(dir: &std::path::Path) {
        let _ = fs::remove_dir_all(dir);
    }

    fn write_raw(path: &std::path::Path, text: &str) {
        fs::write(path, text).expect("写配置文件");
    }

    /// 对应 tests/test_config.py::test_defaults_when_there_is_no_file
    #[test]
    fn test_defaults_when_there_is_no_file() {
        let root = test_temp_dir("defaults");
        let config = AppConfig::load(Some(&root.join("还不存在.json")));

        assert!(config.extract_videos);
        assert!(config.fallback_by_time);
        assert!(!config.write_report);
        assert_eq!(config.appearance, "light");
        assert_eq!(config.output_dir_names[&Category::Retouch], "精修");
        clean_up(&root);
    }

    /// 对应 tests/test_config.py::test_roundtrip
    #[test]
    fn test_roundtrip() {
        let root = test_temp_dir("roundtrip");
        let path = root.join("config.json");
        let mut config = AppConfig::load(Some(&path));
        config.last_work_dir = "W:/某次拍摄".to_string();
        config.appearance = "dark".to_string();
        config.write_report = true;
        config.window_geometry = "1040x780+10+10".to_string();

        config.save(Some(&path));
        let again = AppConfig::load(Some(&path));

        assert_eq!(again.last_work_dir, "W:/某次拍摄");
        assert_eq!(again.appearance, "dark");
        assert!(again.write_report);
        assert_eq!(again.window_geometry, "1040x780+10+10");
        clean_up(&root);
    }

    /// 对应 tests/test_config.py::test_broken_json_falls_back_to_defaults
    #[test]
    fn test_broken_json_falls_back_to_defaults() {
        let root = test_temp_dir("broken");
        let path = root.join("config.json");
        write_raw(&path, "{这不是 JSON");

        assert_eq!(AppConfig::load(Some(&path)).appearance, "light");
        clean_up(&root);
    }

    /// 对应 tests/test_config.py::test_non_object_json_falls_back_to_defaults
    #[test]
    fn test_non_object_json_falls_back_to_defaults() {
        let root = test_temp_dir("non_object");
        let path = root.join("config.json");
        write_raw(&path, r#"["不该是这样"]"#);

        assert_eq!(AppConfig::load(Some(&path)).appearance, "light");
        clean_up(&root);
    }

    /// 对应 tests/test_config.py::test_keys_from_older_versions_are_ignored
    #[test]
    fn test_keys_from_older_versions_are_ignored() {
        let root = test_temp_dir("old_keys");
        let path = root.join("config.json");
        write_raw(&path, r#"{"appearance": "dark", "上个版本留下的键": 1}"#);

        let config = AppConfig::load(Some(&path));
        assert_eq!(config.appearance, "dark");
        clean_up(&root);
    }

    /// 对应 tests/test_config.py::test_output_dir_names_merge_with_defaults
    #[test]
    fn test_output_dir_names_merge_with_defaults() {
        let root = test_temp_dir("merge");
        let path = root.join("config.json");
        write_raw(
            &path,
            r#"{"output_dir_names": {"精修": "01_精修", "保留": ""}}"#,
        );

        let config = AppConfig::load(Some(&path));

        assert_eq!(config.output_dir_names[&Category::Retouch], "01_精修");
        assert_eq!(config.output_dir_names[&Category::Keep], "保留");
        assert_eq!(config.output_dir_names[&Category::Video], "视频");
        clean_up(&root);
    }

    /// 对应 tests/test_config.py::test_unknown_category_name_in_config_is_ignored
    #[test]
    fn test_unknown_category_name_in_config_is_ignored() {
        let root = test_temp_dir("unknown");
        let path = root.join("config.json");
        write_raw(
            &path,
            r#"{"output_dir_names": {"上个版本的分类": "X", "精修": "01_精修"}}"#,
        );

        let config = AppConfig::load(Some(&path));

        assert_eq!(config.output_dir_names[&Category::Retouch], "01_精修");
        assert_eq!(config.output_dir_names.len(), 4);
        clean_up(&root);
    }

    /// 对应 tests/test_config.py::test_broken_output_dir_names_does_not_crash
    #[test]
    fn test_broken_output_dir_names_does_not_crash() {
        let root = test_temp_dir("broken_names");
        let path = root.join("config.json");
        write_raw(&path, r#"{"output_dir_names": "坏了"}"#);

        let config = AppConfig::load(Some(&path));

        assert_eq!(config.output_dir_names[&Category::Retouch], "精修");
        clean_up(&root);
    }

    // ------------------------------------------------ auto_update 开关（#53）

    #[test]
    fn test_auto_update_defaults_to_true() {
        let config = AppConfig::default();
        assert!(config.auto_update);
    }

    #[test]
    fn test_auto_update_missing_key_falls_back_to_true() {
        let root = test_temp_dir("auto_missing");
        let path = root.join("config.json");
        write_raw(&path, r#"{"appearance": "dark"}"#);

        let config = AppConfig::load(Some(&path));
        assert!(config.auto_update);
        clean_up(&root);
    }

    #[test]
    fn test_auto_update_explicit_true_persists() {
        let root = test_temp_dir("auto_true");
        let path = root.join("config.json");
        write_raw(&path, r#"{"auto_update": true}"#);

        let config = AppConfig::load(Some(&path));
        assert!(config.auto_update);
        clean_up(&root);
    }

    #[test]
    fn test_auto_update_explicit_false_persists() {
        let root = test_temp_dir("auto_false");
        let path = root.join("config.json");
        write_raw(&path, r#"{"auto_update": false}"#);

        let config = AppConfig::load(Some(&path));
        assert!(!config.auto_update);
        clean_up(&root);
    }

    #[test]
    fn test_auto_update_non_bool_values_fall_back_to_true() {
        for raw in [r#""no""#, r#"0"#, r#"null"#, r#"[]"#, r#"{"a": 1}"#] {
            let value: Value = serde_json::from_str(raw).expect("解析测试值");
            let config =
                AppConfig::from_json_value(&serde_json::json!({ "auto_update": value }));
            assert!(config.auto_update, "非布尔 {raw} 应回退 true");
        }
    }

    #[test]
    fn test_auto_update_survives_roundtrip() {
        let root = test_temp_dir("auto_roundtrip");
        let path = root.join("config.json");
        let config = AppConfig {
            auto_update: true,
            ..AppConfig::default()
        };

        config.save(Some(&path));
        let again = AppConfig::load(Some(&path));

        assert!(again.auto_update);
        clean_up(&root);
    }

    /// 对应 tests/test_config.py::test_saved_json_uses_plain_string_keys
    #[test]
    fn test_saved_json_uses_plain_string_keys() {
        let root = test_temp_dir("plain_keys");
        let path = root.join("config.json");
        let mut config = AppConfig::default();
        config
            .output_dir_names
            .insert(Category::Retouch, "01_精修".to_string());

        config.save(Some(&path));

        let raw = fs::read_to_string(&path).expect("读配置");
        let written: Value = serde_json::from_str(&raw).expect("解析 JSON");
        let names = written["output_dir_names"].as_object().expect("输出目录名是对象");
        let expected: BTreeMap<&str, &str> = [
            ("精修", "01_精修"),
            ("保留", "保留"),
            ("不保留", "不保留"),
            ("视频", "视频"),
        ]
        .into_iter()
        .collect();
        assert_eq!(names.len(), expected.len());
        for (key, value) in &expected {
            assert_eq!(names[*key].as_str(), Some(*value));
        }
        clean_up(&root);
    }

    /// 对应 tests/test_config.py::test_output_dir_names_survive_a_roundtrip
    #[test]
    fn test_output_dir_names_survive_a_roundtrip() {
        let root = test_temp_dir("name_roundtrip");
        let path = root.join("config.json");
        let mut config = AppConfig::default();
        config.output_dir_names.insert(Category::Keep, "Keep".to_string());

        config.save(Some(&path));
        let again = AppConfig::load(Some(&path));

        assert_eq!(again.output_dir_names[&Category::Keep], "Keep");
        assert_eq!(again.layout_for(&root).output_name(Category::Keep), "Keep");
        clean_up(&root);
    }

    /// 对应 tests/test_config.py::test_save_failure_is_swallowed
    #[test]
    fn test_save_failure_is_swallowed() {
        let root = test_temp_dir("save_fail");
        let blocker = root.join("是个文件");
        fs::write(&blocker, "x").expect("写阻塞文件");

        AppConfig::default().save(Some(&blocker.join("config.json")));

        assert_eq!(fs::read_to_string(&blocker).expect("读阻塞文件"), "x");
        clean_up(&root);
    }

    // ------------------------------------------------ 布尔开关的非布尔值（Python 真值语义）

    /// 对应 fixtures/config.json `truthy_non_bool_switches` 与 Python `config.py: cls(**data)` +
    /// 读取处真值判断：`"no"`、`"false"` 是非空字符串（真值），非空对象也是真值。
    #[test]
    fn test_truthy_non_bool_switches_follow_python_truthiness() {
        let root = test_temp_dir("truthy_switches");
        let path = root.join("config.json");
        write_raw(
            &path,
            r#"{"write_report": "no", "extract_videos": "false", "fallback_by_time": {"a": 1}}"#,
        );

        let config = AppConfig::load(Some(&path));

        assert!(config.write_report);
        assert!(config.extract_videos);
        assert!(config.fallback_by_time);
        clean_up(&root);
    }

    /// 对应 fixtures/config.json `falsy_non_bool_switches`：空串、`0`、空数组都是假值——
    /// 不能因为“类型不是 bool”就保留默认的 `true`。
    #[test]
    fn test_falsy_non_bool_switches_follow_python_truthiness() {
        let root = test_temp_dir("falsy_switches");
        let path = root.join("config.json");
        write_raw(
            &path,
            r#"{"write_report": "", "extract_videos": 0, "fallback_by_time": []}"#,
        );

        let config = AppConfig::load(Some(&path));

        assert!(!config.write_report);
        assert!(!config.extract_videos);
        assert!(!config.fallback_by_time);
        clean_up(&root);
    }

    /// 对应 fixtures/config.json `falsy_null_and_float_switches`：`null`、`0.0`、`-0.0` 都是假值。
    #[test]
    fn test_null_and_zero_float_switches_are_falsy() {
        let root = test_temp_dir("null_float_switches");
        let path = root.join("config.json");
        write_raw(
            &path,
            r#"{"write_report": -0.0, "extract_videos": null, "fallback_by_time": 0.0}"#,
        );

        let config = AppConfig::load(Some(&path));

        assert!(!config.write_report);
        assert!(!config.extract_videos);
        assert!(!config.fallback_by_time);
        clean_up(&root);
    }

    /// 对应 fixtures/config.json `truthy_string_number_switches`：字符串 `"0"` 与 `"false"` 都是真值。
    #[test]
    fn test_string_zero_and_false_text_are_truthy_switches() {
        let root = test_temp_dir("string_truthy_switches");
        let path = root.join("config.json");
        write_raw(&path, r#"{"extract_videos": "0", "write_report": "false"}"#);

        let config = AppConfig::load(Some(&path));

        assert!(config.extract_videos);
        assert!(config.write_report);
        assert!(config.fallback_by_time);
        clean_up(&root);
    }

    // ------------------------------------------------ 已登记的 Python 崩溃边界（issue #24）

    /// 非 UTF-8 的 config.json：Python `read_text(encoding="utf-8")` 抛 `UnicodeDecodeError`
    /// 且不被 `except (OSError, json.JSONDecodeError)` 捕获（崩溃，见 issue #24）。
    /// Rust 不复制崩溃：警告 + 回退默认。
    #[test]
    fn test_non_utf8_config_falls_back_to_defaults_without_panicking() {
        let root = test_temp_dir("non_utf8");
        let path = root.join("config.json");
        fs::write(&path, [b'{', 0xff, 0xfe, b'}']).expect("写非 UTF-8 字节");

        let config = AppConfig::load(Some(&path));

        assert_eq!(config, AppConfig::default());
        clean_up(&root);
    }

    /// 字符串字段给了非字符串：Python load 原样保留，随后界面层 `install_theme(123)` /
    /// `Path(123)` / `geometry(123)` 抛异常（崩溃，见 issue #24）。
    /// Rust 不复制崩溃：回退该字段默认值并警告。
    #[test]
    fn test_non_string_string_fields_fall_back_to_defaults() {
        let root = test_temp_dir("non_string_fields");
        let path = root.join("config.json");
        write_raw(
            &path,
            r#"{"appearance": 123, "last_work_dir": 123, "window_geometry": true}"#,
        );

        let config = AppConfig::load(Some(&path));

        assert_eq!(config.appearance, "light");
        assert_eq!(config.last_work_dir, "");
        assert_eq!(config.window_geometry, "");
        assert!(config.extract_videos);
        assert!(config.fallback_by_time);
        assert!(!config.write_report);
        clean_up(&root);
    }
}