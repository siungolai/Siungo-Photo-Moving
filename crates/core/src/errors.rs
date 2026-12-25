//! 异常类型：凡是能被人看懂并需要人处理的失败。
//!
//! 对齐 Python `errors.py`。界面直接把 [`SiungoError::message`] 显示给人看。

use std::fmt;

/// 本程序所有可预期错误的统一载体（Python `SiungoError` 及其子类）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiungoError {
    /// 选片清单无法解析（Python `CsvParseError`）。
    CsvParse(String),
    /// 选片清单里出现了未识别的状态取值，必须先由人指定归属（Python `StatusMappingRequired`）。
    StatusMappingRequired { unknown: Vec<String> },
    /// 表头存在但必需列（文件名 / 状态）无法识别，需要人手工指定列映射；
    /// `headers` 为实际表头列表，`message` 保留原有缺列报错文案。
    NeedColumnMapping {
        headers: Vec<String>,
        message: String,
    },
    /// 工作目录不合法（Python `WorkRootError`）。
    WorkRoot(String),
    /// 没找到可用的选片清单（Python `ListNotFoundError`）。
    ListNotFound {
        searched: Vec<String>,
        found: Vec<String>,
    },
    /// 其它本程序可预期错误（基类 `SiungoError` 直接抛出的消息）。
    Other(String),
}

impl SiungoError {
    /// 给人看的完整消息（与 Python `str(exc)` 同口径）。
    pub fn message(&self) -> String {
        match self {
            SiungoError::CsvParse(text) | SiungoError::WorkRoot(text) | SiungoError::Other(text) => {
                text.clone()
            }
            SiungoError::StatusMappingRequired { unknown } => {
                format!("选片清单中存在未识别的状态取值：{}", unknown.join("、"))
            }
            SiungoError::NeedColumnMapping { message, .. } => message.clone(),
            SiungoError::ListNotFound { searched, found } => {
                if !found.is_empty() {
                    format!(
                        "工作目录下找到多份选片清单，请手动指定一份：\n{}",
                        found.join("\n")
                    )
                } else {
                    format!(
                        "在以下位置没有找到选片清单（.csv）：\n{}",
                        searched.join("\n")
                    )
                }
            }
        }
    }

    /// 选片清单里未识别的状态取值（仅 `StatusMappingRequired` 有）。
    pub fn unknown_statuses(&self) -> Option<&[String]> {
        match self {
            SiungoError::StatusMappingRequired { unknown } => Some(unknown),
            _ => None,
        }
    }

    /// 需要手工列映射时，实际表头列表（仅 `NeedColumnMapping` 有）。
    pub fn column_headers(&self) -> Option<&[String]> {
        match self {
            SiungoError::NeedColumnMapping { headers, .. } => Some(headers),
            _ => None,
        }
    }

    /// 没找到选片清单时，被搜索的位置与被找到的多份候选。
    pub fn list_not_found(&self) -> Option<(&[String], &[String])> {
        match self {
            SiungoError::ListNotFound { searched, found } => Some((searched, found)),
            _ => None,
        }
    }
}

impl fmt::Display for SiungoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for SiungoError {}

#[cfg(test)]
mod tests {
    //! 错误消息与 Python `errors.py` 逐字对齐：`message()` 即 `str(exc)`，
    //! `Display` 委托给同一口径。

    use super::*;

    // 对应 Python errors.py::StatusMappingRequired（单条未识别）
    #[test]
    fn test_status_mapping_required_message_single() {
        let err = SiungoError::StatusMappingRequired {
            unknown: vec!["待定".to_string()],
        };

        assert_eq!(
            err.message(),
            "选片清单中存在未识别的状态取值：待定"
        );
        assert_eq!(format!("{err}"), err.message());
        assert_eq!(
            err.unknown_statuses(),
            Some(["待定".to_string()].as_slice())
        );
    }

    // 对应 Python errors.py::StatusMappingRequired（多条未识别，按出现顺序顿号连接）
    #[test]
    fn test_status_mapping_required_message_multiple() {
        let err = SiungoError::StatusMappingRequired {
            unknown: vec!["待定".to_string(), "再看看".to_string()],
        };

        assert_eq!(
            err.message(),
            "选片清单中存在未识别的状态取值：待定、再看看"
        );
    }

    // 对应 Python errors.py::ListNotFoundError（没找到清单：列出被搜索的位置）
    #[test]
    fn test_list_not_found_none_found_message() {
        let err = SiungoError::ListNotFound {
            searched: vec!["/job".to_string(), "/job/待分类".to_string()],
            found: vec![],
        };

        assert_eq!(
            err.message(),
            "在以下位置没有找到选片清单（.csv）：\n/job\n/job/待分类"
        );
        let (searched, found) = err.list_not_found().unwrap();
        assert_eq!(searched, ["/job", "/job/待分类"]);
        assert!(found.is_empty());
    }

    // 对应 Python errors.py::ListNotFoundError（多份候选：请手动指定一份）
    #[test]
    fn test_list_not_found_many_found_message() {
        let err = SiungoError::ListNotFound {
            searched: vec![],
            found: vec!["a.csv".to_string(), "b.csv".to_string()],
        };

        assert_eq!(
            err.message(),
            "工作目录下找到多份选片清单，请手动指定一份：\na.csv\nb.csv"
        );
    }

    // 对应 Python errors.py：CsvParseError / WorkRootError / 基类 SiungoError 直接透传消息
    #[test]
    fn test_plain_messages_pass_through() {
        assert_eq!(
            SiungoError::CsvParse("清单无法解析".to_string()).message(),
            "清单无法解析"
        );
        assert_eq!(
            SiungoError::WorkRoot("工作目录不合法".to_string()).message(),
            "工作目录不合法"
        );
        assert_eq!(
            SiungoError::Other("请先选择工作目录和选片清单。".to_string()).message(),
            "请先选择工作目录和选片清单。"
        );
    }

    // 对应 Python errors.py：只有对应变体才带附带字段，其余变体返回空。
    #[test]
    fn test_accessors_return_none_for_other_variants() {
        let err = SiungoError::Other("x".to_string());
        assert!(err.unknown_statuses().is_none());
        assert!(err.list_not_found().is_none());
    }
}