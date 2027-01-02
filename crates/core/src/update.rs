//! 更新规则模块：版本比较、Release 响应解析、网络检查、流式下载校验与替换脚本生成。
//!
//! 规则归 core 所有（ADR-0003「界面不拥有规则」）：本模块不做线程编排、进程启动与
//! 界面弹窗（子单 B），只提供可脱离 GUI 单测的纯规则与 blocking HTTP 入口。
//! 测试中的 HTTP 用例只连 `127.0.0.1` 临时端口，不访问外网。

use semver::Version;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use ureq::tls::{TlsConfig, TlsProvider};

/// 默认更新源（GitHub Releases latest）。调用方可传入覆盖 URL 注入本地 mock。
pub const DEFAULT_FEED_URL: &str =
    "https://api.github.com/repos/siungolai/Siungo-Photo-Moving/releases/latest";
/// Release 资产精确匹配的文件名。
pub const ASSET_NAME: &str = "SiungoPhotoMoving.exe";

/// 检查更新：连接超时 5 秒、总上限 10 秒。
const CHECK_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const CHECK_TOTAL_TIMEOUT: Duration = Duration::from_secs(10);

/// 下载：连接 10 秒、读空闲 30 秒、总上限 120 秒。
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const DOWNLOAD_TOTAL_TIMEOUT: Duration = Duration::from_secs(120);

/// 更新检查与下载共用 TLS 配置：`Cargo.toml` 关闭 ureq 默认 feature 并启用
/// `native-tls`，而 ureq 的默认 provider 仍是 `Rustls`，便捷入口不会自动选用
/// `native-tls`，必须显式指定（Windows 走系统 SChannel）。
fn update_tls_config() -> TlsConfig {
    TlsConfig::builder().provider(TlsProvider::NativeTls).build()
}

/// 更新检查失败原因；文案可直接给人看。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    /// 网络层失败（连接失败、DNS、TLS、未知传输错误等）。
    Network(String),
    /// 命中连接 / 读 / 总超时。
    Timeout(String),
    /// HTTP 响应非 2xx。
    HttpStatus(u16, String),
    /// Release 响应不是合法 JSON。
    MalformedJson(String),
    /// tag 非法（缺 `v`、非三段、非法预发布 / 构建元数据）。
    InvalidTag(String),
    /// draft / prerelease 为 true，不作为可更新版本。
    PreRelease(String),
    /// 缺少目标资产（资产数组缺失、文件名不匹配、下载链接缺失）。
    AssetMissing(String),
    /// 资产摘要缺失。
    DigestMissing(String),
    /// 摘要格式非法（非 `sha256:<64 位十六进制>`）。
    DigestInvalid(String),
    /// 下载文件的 SHA-256 与摘要不一致。
    ChecksumMismatch(String),
    /// 写盘 / 临时文件落盘失败。
    WriteFailure(String),
}

impl UpdateError {
    fn message(&self) -> String {
        match self {
            UpdateError::Network(detail) => format!("更新检查网络失败：{detail}"),
            UpdateError::Timeout(detail) => format!("更新检查超时：{detail}"),
            UpdateError::HttpStatus(code, detail) => {
                format!("更新检查返回 HTTP {code}：{detail}")
            }
            UpdateError::MalformedJson(detail) => format!("Release 响应不是合法 JSON：{detail}"),
            UpdateError::InvalidTag(detail) => format!("版本号非法：{detail}"),
            UpdateError::PreRelease(detail) => format!("该版本为预发布 / 草稿，跳过：{detail}"),
            UpdateError::AssetMissing(detail) => format!("Release 缺少可用资产：{detail}"),
            UpdateError::DigestMissing(detail) => format!("资产缺少摘要：{detail}"),
            UpdateError::DigestInvalid(detail) => format!("资产摘要格式非法：{detail}"),
            UpdateError::ChecksumMismatch(detail) => format!("下载文件校验失败：{detail}"),
            UpdateError::WriteFailure(detail) => format!("下载落盘失败：{detail}"),
        }
    }
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for UpdateError {}

/// 可更新版本的资产信息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    /// 解析后的语义化版本号（不带 `v`，如 `2.1.0`）。
    pub version: String,
    /// Release 原始 tag（如 `v2.1.0`）。
    pub tag: String,
    /// Release 正文（更新说明，可能为空）。
    pub notes: String,
    /// 资产下载地址。
    pub asset_url: String,
    /// 资产字节数。
    pub asset_size: u64,
    /// 资产 SHA-256（小写十六进制，64 位）。
    pub sha256_hex: String,
}

/// 检查结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheck {
    /// 已是最新（`latest` 为远端 tag）。
    UpToDate { latest: String },
    /// 有可用更新。
    Available(UpdateInfo),
}

/// 解析 `vX.Y.Z` 正式版 tag：必须带 `v` 前缀，剩余部分是合法 semver 正式版，
/// 拒绝预发布与构建元数据。
pub fn parse_tag(tag: &str) -> Result<Version, UpdateError> {
    let Some(rest) = tag.strip_prefix('v') else {
        return Err(UpdateError::InvalidTag(format!("tag 缺少 v 前缀：{tag}")));
    };
    let version = Version::parse(rest)
        .map_err(|exc| UpdateError::InvalidTag(format!("{tag} 不是合法语义化版本：{exc}")))?;
    if !version.pre.is_empty() {
        return Err(UpdateError::InvalidTag(format!("拒绝预发布版本：{tag}")));
    }
    if !version.build.as_str().is_empty() {
        return Err(UpdateError::InvalidTag(format!("拒绝带构建元数据的版本：{tag}")));
    }
    Ok(version)
}

/// 远端 tag 是否比当前版本新。当前版本按 `X.Y.Z` 正式版解析；
/// tag 非法 / 同版本 / 低版本都返回 `false`（不提示更新）。
pub fn is_newer(current: &str, tag: &str) -> bool {
    let Ok(current) = Version::parse(current) else {
        return false;
    };
    let Ok(latest) = parse_tag(tag) else {
        return false;
    };
    latest > current
}

/// 解析 GitHub Releases latest 响应 JSON。
///
/// 校验：`draft` / `prerelease` 不为 true；资产数组中精确匹配 [`ASSET_NAME`]；
/// `digest` 必须是 `sha256:<64 位十六进制>`（大小写不敏感，统一小写）；
/// 下载链接与大小必须存在。
pub fn parse_release(value: &Value) -> Result<UpdateInfo, UpdateError> {
    let obj = value
        .as_object()
        .ok_or_else(|| UpdateError::MalformedJson("响应不是 JSON 对象".to_string()))?;

    let tag = obj
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or_else(|| UpdateError::MalformedJson("缺少 tag_name 字段".to_string()))?;
    let version = parse_tag(tag)?;

    let draft = obj.get("draft").and_then(Value::as_bool).unwrap_or(false);
    let prerelease = obj.get("prerelease").and_then(Value::as_bool).unwrap_or(false);
    if draft || prerelease {
        return Err(UpdateError::PreRelease(format!("{tag}（draft={draft}, prerelease={prerelease}）")));
    }

    let notes = obj.get("body").and_then(Value::as_str).unwrap_or_default().to_string();

    let assets = obj
        .get("assets")
        .and_then(Value::as_array)
        .ok_or_else(|| UpdateError::AssetMissing("缺少 assets 数组".to_string()))?;

    let asset = assets
        .iter()
        .find(|item| item.get("name").and_then(Value::as_str) == Some(ASSET_NAME))
        .ok_or_else(|| {
            UpdateError::AssetMissing(format!("未找到资产 {ASSET_NAME}"))
        })?;

    let asset_url = asset
        .get("browser_download_url")
        .and_then(Value::as_str)
        .ok_or_else(|| UpdateError::AssetMissing("资产缺少 browser_download_url".to_string()))?
        .to_string();
    let asset_size = asset
        .get("size")
        .and_then(Value::as_u64)
        .ok_or_else(|| UpdateError::AssetMissing("资产缺少 size".to_string()))?;

    let raw_digest = asset
        .get("digest")
        .and_then(Value::as_str)
        .ok_or_else(|| UpdateError::DigestMissing(format!("资产 {ASSET_NAME} 缺少 digest")))?;
    let sha256_hex = parse_digest(raw_digest)?;

    Ok(UpdateInfo {
        version: version.to_string(),
        tag: tag.to_string(),
        notes,
        asset_url,
        asset_size,
        sha256_hex,
    })
}

/// 校验并归一化 `sha256:<64 位十六进制>` 摘要，返回小写十六进制部分。
fn parse_digest(raw: &str) -> Result<String, UpdateError> {
    let Some(hex) = raw.strip_prefix("sha256:") else {
        return Err(UpdateError::DigestInvalid(format!("摘要不是 sha256: 前缀：{raw}")));
    };
    if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(UpdateError::DigestInvalid(format!("摘要不是 64 位十六进制：{raw}")));
    }
    Ok(hex.to_lowercase())
}

/// 检查更新（默认超时：连接 5 秒、总上限 10 秒）。
///
/// `feed_url` 传 [`DEFAULT_FEED_URL`] 即走默认源；真机测试可注入本地 mock 地址。
pub fn check_update(current_version: &str, feed_url: &str) -> Result<UpdateCheck, UpdateError> {
    check_update_with_timeouts(
        current_version,
        feed_url,
        CHECK_CONNECT_TIMEOUT,
        CHECK_TOTAL_TIMEOUT,
    )
}

fn check_update_with_timeouts(
    current_version: &str,
    feed_url: &str,
    connect_timeout: Duration,
    total_timeout: Duration,
) -> Result<UpdateCheck, UpdateError> {
    let request = ureq::get(feed_url)
        .config()
        .tls_config(update_tls_config())
        .timeout_connect(Some(connect_timeout))
        .timeout_per_call(Some(total_timeout))
        .build();
    let response = request.call().map_err(map_ureq_error)?;

    let status = response.status().as_u16();
    if status != 200 {
        return Err(UpdateError::HttpStatus(status, format!("源返回状态码 {status}")));
    }

    let mut reader = response.into_body().into_reader();
    let mut text = String::new();
    reader
        .read_to_string(&mut text)
        .map_err(|exc| UpdateError::Network(format!("读取响应失败：{exc}")))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|exc| UpdateError::MalformedJson(exc.to_string()))?;
    let info = parse_release(&value)?;

    if is_newer(current_version, &info.tag) {
        Ok(UpdateCheck::Available(info))
    } else {
        Ok(UpdateCheck::UpToDate { latest: info.tag })
    }
}

/// 流式下载资产并校验 SHA-256（默认超时：连接 10 秒、读空闲 30 秒、总上限 120 秒）。
///
/// 先写到 `dest` 旁的临时文件，实时计算哈希；摘要不一致 / 校验失败时删除临时文件并报错，
/// 不留下半截目标文件。
pub fn download_and_verify(
    asset_url: &str,
    expected_sha256_hex: &str,
    dest: &Path,
) -> Result<(), UpdateError> {
    download_and_verify_with_timeouts(
        asset_url,
        expected_sha256_hex,
        dest,
        DOWNLOAD_CONNECT_TIMEOUT,
        DOWNLOAD_IDLE_TIMEOUT,
        DOWNLOAD_TOTAL_TIMEOUT,
    )
}

#[allow(clippy::too_many_arguments)]
fn download_and_verify_with_timeouts(
    asset_url: &str,
    expected_sha256_hex: &str,
    dest: &Path,
    connect_timeout: Duration,
    idle_timeout: Duration,
    total_timeout: Duration,
) -> Result<(), UpdateError> {
    let raw_expected = expected_sha256_hex.trim();
    let expected = raw_expected
        .strip_prefix("sha256:")
        .unwrap_or(raw_expected)
        .to_lowercase();
    if expected.is_empty() {
        return Err(UpdateError::DigestMissing("未提供预期 SHA-256 摘要".to_string()));
    }

    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|exc| UpdateError::WriteFailure(format!("创建目录失败：{exc}")))?;
        }
    }
    let tmp = temp_sibling(dest);

    let result = (|| -> Result<(), UpdateError> {
        let request = ureq::get(asset_url)
            .config()
            .tls_config(update_tls_config())
            .timeout_connect(Some(connect_timeout))
            .timeout_per_read(Some(idle_timeout))
            .timeout_per_call(Some(total_timeout))
            .build();
        let response = request.call().map_err(map_ureq_error)?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(UpdateError::HttpStatus(status, format!("下载源返回状态码 {status}")));
        }

        let mut reader = response.into_body().into_reader();
        let mut file = File::create(&tmp)
            .map_err(|exc| UpdateError::WriteFailure(format!("创建临时文件失败：{exc}")))?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 8192];
        loop {
            let n = reader
                .read(&mut buffer)
                .map_err(|exc| UpdateError::Network(format!("读取下载内容失败：{exc}")))?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n]);
            file.write_all(&buffer[..n])
                .map_err(|exc| UpdateError::WriteFailure(format!("写入临时文件失败：{exc}")))?;
        }
        file.flush()
            .map_err(|exc| UpdateError::WriteFailure(format!("刷新临时文件失败：{exc}")))?;

        let actual = format!("{:x}", hasher.finalize());
        if actual != expected {
            return Err(UpdateError::ChecksumMismatch(format!(
                "摘要不一致：期望 {expected}，实际 {actual}"
            )));
        }
        Ok(())
    })();

    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return result;
    }

    std::fs::rename(&tmp, dest)
        .map_err(|exc| UpdateError::WriteFailure(format!("替换目标文件失败：{exc}")))?;
    Ok(())
}

/// `dest` 旁的临时文件名（隐藏文件 + `.tmp` 后缀）。
fn temp_sibling(dest: &Path) -> PathBuf {
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("asset");
    dest.parent()
        .unwrap_or(Path::new("."))
        .join(format!(".{name}.tmp"))
}

/// 生成 VBScript 替换脚本（纯文本，由 app 落盘为 UTF-16 LE BOM 的 `.vbs` 并由 wscript 执行）。
///
/// 流程：等旧进程退出 → 旧 exe 改名备份 → 新 exe 换入 → 可见启动新 exe；
/// 任一步失败回滚备份并以退出码区分错误。路径按 VBS 双引号字符串转义（内部 `"` 翻倍）。
///
/// 选 wscript/VBS 而非 powershell：wscript.exe 是 Windows GUI 子系统脚本宿主，不挂 conhost
/// 控制台进程（#86 真机复验确认）；powershell 是控制台子进程，即便 `CREATE_NO_WINDOW` 仍会
/// 派生隐藏 conhost。
///
/// `wait_pid` 为 `Some(pid)` 时先等待该进程退出；`None` 不等待。
pub fn build_replace_script(
    old_exe: &str,
    new_exe: &str,
    backup_exe: &str,
    wait_pid: Option<u32>,
) -> String {
    let old = vbs_double_quoted(old_exe);
    let new = vbs_double_quoted(new_exe);
    let backup = vbs_double_quoted(backup_exe);
    let wait_pid = wait_pid.unwrap_or(0);

    format!(
        "' 由 siungo-core 生成：替换正在运行的旧 exe（app 落盘为 UTF-16 LE BOM 的 .vbs）。\r\n\
Option Explicit\r\n\
Dim oldPath, newPath, backupPath, waitPid, fso, wmi, proc, shell\r\n\
oldPath = {old}\r\n\
newPath = {new}\r\n\
backupPath = {backup}\r\n\
waitPid = {wait_pid}\r\n\
Set fso = CreateObject(\"Scripting.FileSystemObject\")\r\n\
If waitPid > 0 Then\r\n\
    Set wmi = GetObject(\"winmgmts:\")\r\n\
    Do\r\n\
        Set proc = wmi.ExecQuery(\"SELECT ProcessId FROM Win32_Process WHERE ProcessId=\" & waitPid)\r\n\
        If proc.Count = 0 Then Exit Do\r\n\
        WScript.Sleep 200\r\n\
    Loop\r\n\
    Set proc = Nothing\r\n\
    Set wmi = Nothing\r\n\
End If\r\n\
On Error Resume Next\r\n\
If fso.FileExists(oldPath) Then\r\n\
    If fso.FileExists(backupPath) Then fso.DeleteFile backupPath\r\n\
    fso.MoveFile oldPath, backupPath\r\n\
End If\r\n\
If Err.Number <> 0 Then WScript.Quit 2\r\n\
fso.MoveFile newPath, oldPath\r\n\
If Err.Number <> 0 Then\r\n\
    If fso.FileExists(backupPath) Then fso.MoveFile backupPath, oldPath\r\n\
    WScript.Quit 3\r\n\
End If\r\n\
On Error Goto 0\r\n\
Set shell = CreateObject(\"WScript.Shell\")\r\n\
shell.Run \"\"\"\" & oldPath & \"\"\"\", 1, False\r\n\
WScript.Quit 0\r\n"
    )
}

/// 把路径转成 VBS 双引号字符串：内部双引号翻倍转义；反斜杠与单引号原样保留。
fn vbs_double_quoted(path: &str) -> String {
    format!("\"{}\"", path.replace('"', "\"\""))
}

/// 把 ureq 错误归一成 [`UpdateError`]。
fn map_ureq_error(err: ureq::Error) -> UpdateError {
    match err {
        ureq::Error::Timeout(_) => UpdateError::Timeout("请求超时".to_string()),
        ureq::Error::StatusCode(code) => {
            UpdateError::HttpStatus(code, format!("HTTP 状态码 {code}"))
        }
        ureq::Error::Tls(msg) => UpdateError::Network(format!("TLS 错误：{msg}")),
        ureq::Error::Io(io) => UpdateError::Network(format!("IO 错误：{io}")),
        ureq::Error::HostNotFound => UpdateError::Network("主机名解析失败".to_string()),
        ureq::Error::ConnectionFailed => UpdateError::Network("连接失败".to_string()),
        ureq::Error::BadUri(uri) => UpdateError::Network(format!("URL 非法：{uri}")),
        other => UpdateError::Network(format!("请求失败：{other}")),
    }
}

#[cfg(test)]
mod tests {
    //! 离线测试矩阵：版本比较、Release 解析、127.0.0.1 假 HTTP、替换脚本快照。
    //! 所有网络用例只连临时回环端口，不访问外网。

    use super::*;
    use std::net::TcpListener;
    use std::sync::Mutex;

    fn release_json(tag: &str, digest: &str, size: u64, prerelease: bool, draft: bool) -> Value {
        serde_json::json!({
            "tag_name": tag,
            "body": "更新说明",
            "draft": draft,
            "prerelease": prerelease,
            "assets": [{
                "name": ASSET_NAME,
                "browser_download_url": format!("https://example.com/{ASSET_NAME}"),
                "size": size,
                "digest": digest,
            }],
        })
    }

    const VALID_DIGEST: &str =
        "sha256:b995e3fc63745dce1e2942f099f3eb3379470a7708e0a5ac9868f53f1f9bed57";

    #[test]
    fn update_tls_config_selects_native_tls() {
        let config = ureq::config::Config::builder()
            .tls_config(update_tls_config())
            .build();
        assert_eq!(
            config.tls_config().provider(),
            ureq::tls::TlsProvider::NativeTls
        );
    }

    // ------------------------------------------------ 版本比较矩阵

    #[test]
    fn is_newer_matrix() {
        let cases = [
            ("2.0.0", "v2.1.0", true),
            ("2.0.0", "v2.0.1", true),
            ("2.0.0", "v2.0.0", false),
            ("2.0.0", "v1.9.9", false),
            ("2.1.0", "v2.0.0", false),
            ("2.1.0", "v2.1.1", true),
            ("2.1.1", "v2.1.0", false),
            ("2.1.1", "v2.1.1", false),
            ("2.1.1", "v2.1.2", true),
            ("2.1.2", "v2.1.1", false),
            ("2.1.2", "v2.1.2", false),
            ("2.1.2", "v2.1.3", true),
            ("2.1.3", "v2.1.2", false),
            ("2.1.3", "v2.1.3", false),
            ("2.0.0", "v3.0.0", true),
            ("2.0.0", "v2.0.0-rc.1", false),
            ("2.0.0", "2.0.0", false),
            ("2.0.0", "vabc", false),
            ("2.0.0", "v2.0.0+build.1", false),
            ("bad-current", "v2.1.0", false),
        ];
        for (current, tag, expected) in cases {
            assert_eq!(is_newer(current, tag), expected, "{current} vs {tag}");
        }
    }

    #[test]
    fn parse_tag_rejects_invalid() {
        assert!(parse_tag("v2.1.0").is_ok());
        assert!(matches!(
            parse_tag("2.1.0"),
            Err(UpdateError::InvalidTag(_))
        ));
        assert!(matches!(
            parse_tag("v2.1.0-rc.1"),
            Err(UpdateError::InvalidTag(_))
        ));
        assert!(matches!(
            parse_tag("v2.1.0+build"),
            Err(UpdateError::InvalidTag(_))
        ));
        assert!(matches!(
            parse_tag("vfoo"),
            Err(UpdateError::InvalidTag(_))
        ));
    }

    // ------------------------------------------------ Release 解析矩阵

    #[test]
    fn parse_release_accepts_valid_sample() {
        let value = release_json("v2.1.0", VALID_DIGEST, 15563686, false, false);
        let info = parse_release(&value).expect("合法 Release 应解析成功");
        assert_eq!(info.version, "2.1.0");
        assert_eq!(info.tag, "v2.1.0");
        assert_eq!(info.notes, "更新说明");
        assert_eq!(info.asset_size, 15563686);
        assert_eq!(info.sha256_hex, VALID_DIGEST.trim_start_matches("sha256:"));
        assert!(info.asset_url.contains(ASSET_NAME));
    }

    #[test]
    fn parse_release_normalizes_uppercase_digest() {
        let upper = "sha256:B995E3FC63745DCE1E2942F099F3EB3379470A7708E0A5AC9868F53F1F9BED57";
        let value = release_json("v2.1.0", upper, 10, false, false);
        let info = parse_release(&value).expect("大写摘要应归一化");
        assert_eq!(info.sha256_hex, "b995e3fc63745dce1e2942f099f3eb3379470a7708e0a5ac9868f53f1f9bed57");
    }

    #[test]
    fn parse_release_matrix_rejections() {
        // 缺 tag_name
        let mut v = release_json("v2.1.0", VALID_DIGEST, 10, false, false);
        v.as_object_mut().unwrap().remove("tag_name");
        assert!(matches!(parse_release(&v), Err(UpdateError::MalformedJson(_))));

        // draft
        let v = release_json("v2.1.0", VALID_DIGEST, 10, false, true);
        assert!(matches!(parse_release(&v), Err(UpdateError::PreRelease(_))));

        // prerelease
        let v = release_json("v2.1.0", VALID_DIGEST, 10, true, false);
        assert!(matches!(parse_release(&v), Err(UpdateError::PreRelease(_))));

        // 缺 assets
        let mut v = release_json("v2.1.0", VALID_DIGEST, 10, false, false);
        v.as_object_mut().unwrap().remove("assets");
        assert!(matches!(parse_release(&v), Err(UpdateError::AssetMissing(_))));

        // 资产名不匹配
        let mut v = release_json("v2.1.0", VALID_DIGEST, 10, false, false);
        v["assets"][0]["name"] = Value::String("Other.exe".to_string());
        assert!(matches!(parse_release(&v), Err(UpdateError::AssetMissing(_))));

        // 缺 digest
        let mut v = release_json("v2.1.0", VALID_DIGEST, 10, false, false);
        v["assets"][0].as_object_mut().unwrap().remove("digest");
        assert!(matches!(parse_release(&v), Err(UpdateError::DigestMissing(_))));

        // 坏前缀
        let v = release_json("v2.1.0", "sha256-abc", 10, false, false);
        assert!(matches!(parse_release(&v), Err(UpdateError::DigestInvalid(_))));

        // 非十六进制 / 长度不对
        let v = release_json("v2.1.0", "sha256:xyz123", 10, false, false);
        assert!(matches!(parse_release(&v), Err(UpdateError::DigestInvalid(_))));

        // 缺下载链接
        let mut v = release_json("v2.1.0", VALID_DIGEST, 10, false, false);
        v["assets"][0].as_object_mut().unwrap().remove("browser_download_url");
        assert!(matches!(parse_release(&v), Err(UpdateError::AssetMissing(_))));
    }

    // ------------------------------------------------ 127.0.0.1 假 HTTP

    /// 起一个只回固定响应的回环服务，返回 URL。
    /// `delay` 为 `Some` 时在返回响应前先 sleep（用于超时用例）。
    fn serve(
        status: u16,
        body: &[u8],
        content_type: &str,
        delay: Option<Duration>,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("绑定回环端口");
        let port = listener.local_addr().expect("取本地地址").port();
        let body = body.to_vec();
        let ctype = content_type.to_string();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                // 先读完请求头，避免写完响应直接断连触发 RST（os error 10053）。
                let mut buf = [0u8; 1024];
                let mut head = Vec::new();
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            head.extend_from_slice(&buf[..n]);
                            if head.windows(4).any(|w| w == b"\r\n\r\n") {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                if let Some(delay) = delay {
                    std::thread::sleep(delay);
                }
                let reason = if status == 200 { "OK" } else { "Not Found" };
                let head = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
                let _ = stream.shutdown(std::net::Shutdown::Write);
                // 排空剩余请求后再断连。
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                }
            }
        });
        format!("http://127.0.0.1:{port}/releases/latest")
    }

    #[test]
    fn check_update_available_from_local_server() {
        let value = release_json("v2.1.0", VALID_DIGEST, 15563686, false, false);
        let body = serde_json::to_vec(&value).unwrap();
        let url = serve(200, &body, "application/json", None);

        match check_update("2.0.0", &url).expect("本地假服务应检查成功") {
            UpdateCheck::Available(info) => {
                assert_eq!(info.tag, "v2.1.0");
                assert_eq!(info.sha256_hex, "b995e3fc63745dce1e2942f099f3eb3379470a7708e0a5ac9868f53f1f9bed57");
            }
            other => panic!("预期 Available，得到 {other:?}"),
        }
    }

    #[test]
    fn check_update_up_to_date_from_local_server() {
        let value = release_json("v2.0.0", VALID_DIGEST, 10, false, false);
        let body = serde_json::to_vec(&value).unwrap();
        let url = serve(200, &body, "application/json", None);

        match check_update("2.1.0", &url).expect("本地假服务应检查成功") {
            UpdateCheck::UpToDate { latest } => assert_eq!(latest, "v2.0.0"),
            other => panic!("预期 UpToDate，得到 {other:?}"),
        }
    }

    #[test]
    fn check_update_404_is_http_status_error() {
        let url = serve(404, b"not found", "text/plain", None);
        let err = check_update("2.0.0", &url).expect_err("404 应报错");
        assert!(matches!(err, UpdateError::HttpStatus(404, _)));
    }

    #[test]
    fn check_update_timeout_on_held_connection() {
        let url = serve(200, b"{}", "application/json", Some(Duration::from_secs(2)));
        let err = check_update_with_timeouts(
            "2.0.0",
            &url,
            Duration::from_millis(100),
            Duration::from_millis(150),
        )
        .expect_err("挂起连接应超时");
        assert!(matches!(err, UpdateError::Timeout(_)), "得到 {err:?}");
    }

    #[test]
    fn download_and_verify_success() {
        let payload = b"SiungoPhotoMoving binary payload";
        let digest = format!("sha256:{}", hex_of(payload));
        let url = serve(200, payload, "application/octet-stream", None);

        let dir = temp_dir("dl-ok");
        let dest = dir.join(ASSET_NAME);
        download_and_verify(&url, &digest, &dest).expect("下载校验应成功");
        let bytes = std::fs::read(&dest).expect("读回下载文件");
        assert_eq!(bytes, payload);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_and_verify_rejects_mismatch_and_cleans_tmp() {
        let payload = b"different payload than expected";
        let url = serve(200, payload, "application/octet-stream", None);

        let dir = temp_dir("dl-mismatch");
        let dest = dir.join(ASSET_NAME);
        let err = download_and_verify(&url, VALID_DIGEST, &dest).expect_err("摘要不一致应报错");
        assert!(matches!(err, UpdateError::ChecksumMismatch(_)));
        assert!(!dest.exists(), "目标文件不应生成");
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .expect("列目录")
            .filter_map(|e| e.ok())
            .collect();
        assert!(leftovers.is_empty(), "临时文件应清理：{leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_and_verify_404_is_http_status_error() {
        let url = serve(404, b"missing", "text/plain", None);
        let dir = temp_dir("dl-404");
        let dest = dir.join(ASSET_NAME);
        let err = download_and_verify(&url, VALID_DIGEST, &dest).expect_err("404 应报错");
        assert!(matches!(err, UpdateError::HttpStatus(404, _)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_missing_digest_reports_digest_missing() {
        let dir = temp_dir("dl-no-digest");
        let dest = dir.join(ASSET_NAME);
        let err = download_and_verify("http://127.0.0.1:1/x", "", &dest).expect_err("缺摘要应报错");
        assert!(matches!(err, UpdateError::DigestMissing(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ------------------------------------------------ 替换脚本快照

    #[test]
    fn replace_script_snapshot_plain_paths() {
        let script = build_replace_script(
            "C:\\Program Files\\Siungo\\SiungoPhotoMoving.exe",
            "C:\\Temp\\SiungoPhotoMoving-new.exe",
            "C:\\Program Files\\Siungo\\SiungoPhotoMoving.exe.old",
            Some(12345),
        );
        assert!(script.contains("oldPath = \"C:\\Program Files\\Siungo\\SiungoPhotoMoving.exe\""));
        assert!(script.contains("newPath = \"C:\\Temp\\SiungoPhotoMoving-new.exe\""));
        assert!(script.contains("backupPath = \"C:\\Program Files\\Siungo\\SiungoPhotoMoving.exe.old\""));
        assert!(script.contains("waitPid = 12345"));
        assert!(script.contains("Win32_Process WHERE ProcessId="));
        assert!(script.contains("fso.MoveFile oldPath, backupPath"));
        assert!(script.contains("fso.MoveFile newPath, oldPath"));
        assert!(script.contains("fso.MoveFile backupPath, oldPath"));
        assert!(script.contains("shell.Run"));
    }

    #[test]
    fn replace_script_escapes_chinese_spaces_and_quote() {
        let old = "D:\\照片 整理\\O'Brien\".exe";
        let script = build_replace_script(old, "D:\\新.exe", "D:\\备份.old", None);
        // VBS 双引号翻倍；单引号、中文与空格原样保留在双引号字符串内。
        assert!(script.contains("oldPath = \"D:\\照片 整理\\O'Brien\"\".exe\""));
        assert!(script.contains("waitPid = 0"));
        assert!(script.contains("On Error Resume Next"));
    }

    #[test]
    fn replace_script_uses_crlf_line_endings() {
        let script = build_replace_script("A.exe", "B.exe", "B.old", None);
        assert!(!script.contains("\n\r"));
        assert!(script.lines().count() >= 10);
    }

    // ------------------------------------------------ 测试辅助

    static TEMP_COUNTER: Mutex<u64> = Mutex::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let mut counter = TEMP_COUNTER.lock().unwrap();
        *counter += 1;
        let dir = std::env::temp_dir().join(format!(
            "siungo_update_{}_{}_{}",
            std::process::id(),
            counter,
            tag
        ));
        std::fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    fn hex_of(data: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(data);
        format!("{:x}", hasher.finalize())
    }

    #[test]
    fn hex_helper_matches_sha256() {
        let h = hex_of(b"abc");
        assert_eq!(h.len(), 64);
        assert_eq!(
            h,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
