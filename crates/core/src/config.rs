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
        }
    }
}

impl AppConfig {
    /// 读取配置；文件不存在、读不出来、不是 JSON 对象都回退默认值。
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

    /// 从 JSON 值容错读取：只认认识的键；类型不对的已知键保留默认值并记警告。
    pub fn from_json_value(value: &Value) -> AppConfig {
        let mut config = AppConfig::default();
        let Some(map) = value.as_object() else {
            return config;
        };
        if let Some(v) = map.get("last_work_dir").and_then(Value::as_str) {
            config.last_work_dir = v.to_string();
        }
        if let Some(v) = map.get("extract_videos").and_then(Value::as_bool) {
            config.extract_videos = v;
        }
        if let Some(v) = map.get("fallback_by_time").and_then(Value::as_bool) {
            config.fallback_by_time = v;
        }
        if let Some(v) = map.get("write_report").and_then(Value::as_bool) {
            config.write_report = v;
        }
        if let Some(v) = map.get("appearance").and_then(Value::as_str) {
            config.appearance = v.to_string();
        }
        if let Some(v) = map.get("window_geometry").and_then(Value::as_str) {
            config.window_geometry = v.to_string();
        }
        config.output_dir_names = names_from_json(map.get("output_dir_names"));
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
        // 字段顺序与 Python `dataclasses.asdict` 一致：last_work_dir → … → window_geometry。
        let mut state = serializer.serialize_struct("AppConfig", 7)?;
        state.serialize_field("last_work_dir", &self.last_work_dir)?;
        state.serialize_field("extract_videos", &self.extract_videos)?;
        state.serialize_field("fallback_by_time", &self.fallback_by_time)?;
        state.serialize_field("write_report", &self.write_report)?;
        state.serialize_field("appearance", &self.appearance)?;
        state.serialize_field("output_dir_names", &self.output_dir_names)?;
        state.serialize_field("window_geometry", &self.window_geometry)?;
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
}