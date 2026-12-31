//! 路径工具：配置目录、Windows 长路径。
//!
//! 逐模块对齐 Python `paths.py`（PyInstaller 的 `is_frozen` 不属于核心规则，未搬）。

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 应用名（`%APPDATA%\SiungoPhotoMoving`）。
pub const APP_NAME: &str = "SiungoPhotoMoving";

/// Windows 上超过这个长度的路径需要 `\\?\` 前缀才稳。
pub const LONG_PATH_THRESHOLD: usize = 240;

/// 词法归一：去掉 `.`、折叠 `..`（不碰磁盘、不解析符号链接）。
fn normalize_lexically(path: &Path) -> PathBuf {
    let mut parts: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match parts.last() {
                Some(Component::Normal(_)) => {
                    parts.pop();
                }
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                _ => parts.push(component),
            },
            other => parts.push(other),
        }
    }
    let mut result = PathBuf::new();
    for component in parts {
        result.push(component.as_os_str());
    }
    result
}

/// 绝对路径（等价 Python `os.path.abspath` 的词法部分：不解析符号链接）。
pub fn absolute(path: &Path) -> PathBuf {
    if path.is_absolute() {
        normalize_lexically(path)
    } else {
        let cwd = env::current_dir().unwrap_or_default();
        normalize_lexically(&cwd.join(path))
    }
}

/// 把路径转成 Windows 长路径形式，规避 MAX_PATH 限制。
///
/// 非 Windows 原样返回字符串；Windows 上先取绝对路径，超过阈值时按 UNC / 本地两种前缀加
/// `\\?\`；已有前缀不重复加。
pub fn as_long_path(path: impl AsRef<Path>) -> String {
    let path = path.as_ref();
    let text = path.display().to_string();
    if !cfg!(windows) {
        return text;
    }
    let absolute_text = absolute(path).display().to_string().replace('/', "\\");
    if absolute_text.starts_with("\\\\?\\") {
        return absolute_text;
    }
    if absolute_text.chars().count() < LONG_PATH_THRESHOLD {
        return absolute_text;
    }
    if absolute_text.starts_with("\\\\") {
        return format!("\\\\?\\UNC\\{}", absolute_text.trim_start_matches('\\'));
    }
    format!("\\\\?\\{absolute_text}")
}

/// `Path::exists` 的长路径版：程序里凡是判断文件在不在，都走这里。
pub fn path_exists(path: impl AsRef<Path>) -> bool {
    fs::metadata(as_long_path(path)).is_ok()
}

/// `Path::is_dir` 的长路径版。
pub fn path_is_dir(path: impl AsRef<Path>) -> bool {
    fs::metadata(as_long_path(path))
        .map(|meta| meta.is_dir())
        .unwrap_or(false)
}

/// 确保 `path` 的父目录存在（超长路径同样可用）。
pub fn ensure_parent_dir(path: impl AsRef<Path>) -> std::io::Result<()> {
    let path = path.as_ref();
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    let parent_long = as_long_path(parent);
    if !path_is_dir(&parent_long) {
        fs::create_dir_all(&parent_long)?;
    }
    Ok(())
}

/// exe 所在目录（未打包时即当前可执行文件所在目录）。
pub fn executable_dir() -> PathBuf {
    match env::current_exe() {
        Ok(exe) => exe
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from(".")),
        Err(_) => PathBuf::from("."),
    }
}

/// 探测文件名：pid + 进程内原子计数，避免同进程多线程并发探测同名碰撞（#102）。
fn probe_file_name() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(".write-probe-{}-{}", std::process::id(), n)
}

/// 探测目录可写：在目录内创建唯一名临时探测文件，写入一行后关闭并删除；任一环节失败返回 `false`。
fn dir_is_writable(path: &Path) -> bool {
    let probe = path.join(probe_file_name());
    let mut file = match fs::File::create(&probe) {
        Ok(file) => file,
        Err(_) => return false,
    };
    let written = file.write_all(b"probe").is_ok();
    let _ = file.sync_all();
    drop(file);
    let _ = fs::remove_file(&probe);
    written
}

/// 配置与日志落点的候选筛选（探测闭包可注入，便于单测模拟不可写场景）。
///
/// 候选顺序固定：`%APPDATA%\SiungoPhotoMoving` 优先，程序目录隐藏文件夹 `.<APP_NAME>` 兜底；
/// 每个候选除建目录外还需通过可写探测；全部不可写时仍把最后一个候选交出去，由调用方容忍
/// 写失败——绝不抛异常。
fn app_data_dir_with_probe(
    appdata: Option<&OsStr>,
    exe_dir: &Path,
    writable: &dyn Fn(&Path) -> bool,
) -> PathBuf {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(base) = appdata {
        if !base.is_empty() {
            candidates.push(Path::new(base).join(APP_NAME));
        }
    }
    candidates.push(exe_dir.join(format!(".{APP_NAME}")));
    for candidate in &candidates {
        if fs::create_dir_all(candidate).is_ok() && writable(candidate) {
            return candidate.clone();
        }
    }
    candidates.last().cloned().unwrap_or_default()
}

/// 配置与日志的落点：`%APPDATA%\SiungoPhotoMoving`。
///
/// 目录不可写时退回程序目录的隐藏文件夹 `.<APP_NAME>`；两处都建不出来时仍然把路径交出去，
/// 由调用方容忍写失败——绝不抛异常。
pub fn app_data_dir_with(appdata: Option<&OsStr>, exe_dir: &Path) -> PathBuf {
    app_data_dir_with_probe(appdata, exe_dir, &dir_is_writable)
}

/// 配置与日志的落点（读当前进程环境）。
pub fn app_data_dir() -> PathBuf {
    let appdata = env::var_os("APPDATA");
    app_data_dir_with(appdata.as_deref(), &executable_dir())
}

/// 日志目录候选解析（探测闭包可注入，便于单测模拟 logs 不可写场景，#101）。
///
/// 候选顺序与 [`app_data_dir_with_probe`] 一致：APPDATA `SiungoPhotoMoving\logs` 优先，
/// exe 旁隐藏目录 `.<APP_NAME>\logs` 兜底；主候选 logs 子目录不可写时回退兜底；
/// 两处都不可写仍交出最后一个（兜底）候选路径，由调用方容忍写失败——绝不抛异常。
fn log_dir_with_probe(
    appdata: Option<&OsStr>,
    exe_dir: &Path,
    writable: &dyn Fn(&Path) -> bool,
) -> PathBuf {
    let primary = appdata.and_then(|base| {
        if base.is_empty() {
            None
        } else {
            Some(Path::new(base).join(APP_NAME).join("logs"))
        }
    });
    let fallback = exe_dir.join(format!(".{APP_NAME}")).join("logs");
    let candidates: Vec<PathBuf> = primary
        .iter()
        .cloned()
        .chain(std::iter::once(fallback.clone()))
        .collect();
    for candidate in &candidates {
        if fs::create_dir_all(candidate).is_ok() && writable(candidate) {
            return candidate.clone();
        }
    }
    candidates.last().cloned().unwrap_or(fallback)
}

/// 日志目录：`<app_data_dir>/logs`（创建失败时不抛，路径照样交出去）。
///
/// 与配置落点分离：这里只探测日志 `logs` 子目录可写性；APPDATA 父目录可写但 logs
/// 子目录被拒写时，回退 exe 旁隐藏目录 `.<APP_NAME>\logs`（#101）。
pub fn log_dir() -> PathBuf {
    log_dir_with_probe(env::var_os("APPDATA").as_deref(), &executable_dir(), &dir_is_writable)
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
        let dir = std::env::temp_dir().join(format!("siungo_paths_{tag}_{pid}_{n}"));
        fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    fn clean_up(dir: &std::path::Path) {
        let _ = fs::remove_dir_all(dir);
    }

    /// 造一条超过 Windows 传统上限（260）的路径（对应 conftest.py 的 `deep_path`）。
    fn deep_path(base: &std::path::Path) -> PathBuf {
        let mut target = base.to_path_buf();
        while target.display().to_string().len() < 240 {
            target = target.join("d".repeat(30));
        }
        target
    }

    /// 对应 tests/test_paths.py::test_short_path_comes_back_absolute_without_prefix
    #[test]
    fn test_short_path_comes_back_absolute_without_prefix() {
        let root = test_temp_dir("short");
        let target = root.join("photo.jpg");

        let result = as_long_path(&target);

        assert_eq!(PathBuf::from(&result), absolute(&target));
        assert!(!result.starts_with("\\\\?\\"));
        clean_up(&root);
    }

    /// 对应 tests/test_paths.py::test_long_path_gets_the_prefix
    #[test]
    fn test_long_path_gets_the_prefix() {
        let root = test_temp_dir("long");
        let target = deep_path(&root).join("photo.jpg");
        assert!(target.display().to_string().len() >= 240);

        let result = as_long_path(&target);

        assert!(result.ends_with("photo.jpg"));
        if cfg!(windows) {
            assert!(result.starts_with("\\\\?\\"));
            assert!(result.len() > target.display().to_string().len());
        }
        clean_up(&root);
    }

    /// 对应 tests/test_paths.py::test_unc_path_uses_the_unc_form
    #[test]
    fn test_unc_path_uses_the_unc_form() {
        let mut long_unc = "\\\\server\\share\\".to_string();
        for _ in 0..8 {
            long_unc.push_str(&"d".repeat(40));
            long_unc.push('\\');
        }
        long_unc.push_str("photo.jpg");
        assert!(long_unc.len() >= 240);

        let result = as_long_path(&long_unc);

        if cfg!(windows) {
            assert!(result.starts_with("\\\\?\\UNC\\server\\share\\"));
        }
    }

    /// 对应 tests/test_paths.py::test_prefix_is_never_added_twice
    #[test]
    fn test_prefix_is_never_added_twice() {
        let root = test_temp_dir("twice");
        let once = as_long_path(deep_path(&root));

        assert_eq!(as_long_path(&once), once);
        clean_up(&root);
    }

    /// 对应 tests/test_paths.py::test_path_exists_sees_files_behind_a_long_path
    #[test]
    fn test_path_exists_sees_files_behind_a_long_path() {
        let root = test_temp_dir("exists");
        let target = deep_path(&root).join("photo.jpg");

        assert!(!path_exists(&target));
        ensure_parent_dir(&target).expect("建父目录");
        assert!(path_is_dir(target.parent().unwrap()));

        fs::write(&target, b"x").expect("写文件");
        assert!(path_exists(&target));
        clean_up(&root);
    }

    /// 对应 tests/test_paths.py::test_ensure_parent_dir_is_idempotent
    #[test]
    fn test_ensure_parent_dir_is_idempotent() {
        let root = test_temp_dir("idempotent");
        let target = deep_path(&root).join("photo.jpg");

        ensure_parent_dir(&target).expect("建父目录");
        ensure_parent_dir(&target).expect("再建父目录");
        assert!(path_is_dir(target.parent().unwrap()));
        clean_up(&root);
    }

    /// 对应 tests/test_paths.py::test_app_data_dir_uses_appdata_when_writable
    #[test]
    fn test_app_data_dir_uses_appdata_when_writable() {
        let root = test_temp_dir("appdata");
        let appdata = root.join("appdata");
        let exe_dir = root.join("exe");
        fs::create_dir_all(&exe_dir).expect("建 exe 目录");

        let result = app_data_dir_with(Some(appdata.as_os_str()), &exe_dir);

        assert_eq!(result, appdata.join(APP_NAME));
        assert!(path_is_dir(&result));
        clean_up(&root);
    }

    /// 对应 tests/test_paths.py::test_app_data_dir_falls_back_beside_the_exe
    #[test]
    fn test_app_data_dir_falls_back_beside_the_exe() {
        let root = test_temp_dir("fallback");
        let blocker = root.join("not-a-dir");
        fs::write(&blocker, "我是文件，不是目录").expect("写阻塞文件");
        let beside_exe = root.join("程序目录");
        fs::create_dir_all(&beside_exe).expect("建 exe 目录");

        let result = app_data_dir_with(Some(blocker.as_os_str()), &beside_exe);

        assert_eq!(result, beside_exe.join(format!(".{APP_NAME}")));
        assert!(path_is_dir(&result));
        clean_up(&root);
    }

    /// 对应 tests/test_paths.py::test_app_data_dir_never_raises_when_nothing_is_writable
    #[test]
    fn test_app_data_dir_never_raises_when_nothing_is_writable() {
        let root = test_temp_dir("nowhere");
        let blocker = root.join("not-a-dir");
        fs::write(&blocker, "我是文件，不是目录").expect("写阻塞文件");

        let result = app_data_dir_with(Some(blocker.as_os_str()), &blocker);

        assert_eq!(
            result.file_name().unwrap().to_string_lossy(),
            format!(".{APP_NAME}")
        );
        clean_up(&root);
    }

    /// 探测失败（目录存在但不可写）时回退 exe 目录的 `.SiungoPhotoMoving`。
    #[test]
    fn test_app_data_dir_falls_back_when_appdata_probe_fails() {
        let root = test_temp_dir("probe-fail");
        let appdata = root.join("appdata");
        let exe_dir = root.join("exe");
        fs::create_dir_all(&appdata).expect("建 appdata 目录");
        fs::create_dir_all(&exe_dir).expect("建 exe 目录");

        // 注入探测：仅隐藏兜底候选视为可写，APPDATA 候选探测失败。
        let result = app_data_dir_with_probe(Some(appdata.as_os_str()), &exe_dir, &|p: &Path| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with('.'))
                .unwrap_or(false)
        });

        assert_eq!(result, exe_dir.join(format!(".{APP_NAME}")));
        assert!(path_is_dir(&result));
        clean_up(&root);
    }

    /// 两个候选探测均失败时不抛异常，仍返回最后一个候选（保留既有兜底语义）。
    #[test]
    fn test_app_data_dir_never_raises_when_probe_fails_everywhere() {
        let root = test_temp_dir("probe-nowhere");
        let appdata = root.join("appdata");
        let exe_dir = root.join("exe");
        fs::create_dir_all(&appdata).expect("建 appdata 目录");
        fs::create_dir_all(&exe_dir).expect("建 exe 目录");

        let result = app_data_dir_with_probe(Some(appdata.as_os_str()), &exe_dir, &|_| false);

        assert_eq!(
            result.file_name().unwrap().to_string_lossy(),
            format!(".{APP_NAME}")
        );
        clean_up(&root);
    }

    /// 真实探测函数：全新临时目录判定为可写。
    #[test]
    fn test_dir_is_writable_returns_true_on_fresh_temp_dir() {
        let root = test_temp_dir("probe-real");
        assert!(dir_is_writable(&root));
        clean_up(&root);
    }

    /// 探测文件名：带 pid 前缀与进程内计数，连续两次互不相同（#102）。
    #[test]
    fn test_probe_file_name_prefixed_and_unique() {
        let pid = std::process::id();
        let expected_prefix = format!(".write-probe-{}-", pid);
        let first = probe_file_name();
        let second = probe_file_name();
        assert!(
            first.starts_with(&expected_prefix),
            "first: {first} 前缀应为 {expected_prefix}"
        );
        assert!(
            second.starts_with(&expected_prefix),
            "second: {second} 前缀应为 {expected_prefix}"
        );
        assert_ne!(first, second, "同进程连续探测名不得相同");
    }

    /// 并发探测：多线程对同一新目录调用，全部判定可写且不留探测临时文件（#102）。
    #[test]
    fn test_dir_is_writable_concurrent_probes_no_collision() {
        let root = test_temp_dir("probe-concurrent");
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let root = root.clone();
                std::thread::spawn(move || dir_is_writable(&root))
            })
            .collect();
        let results: Vec<bool> = handles
            .into_iter()
            .map(|h| h.join().expect("线程应正常结束"))
            .collect();
        assert!(results.iter().all(|&w| w), "全新临时目录应判定可写：{results:?}");

        let leftovers = fs::read_dir(&root)
            .expect("列出临时目录")
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".write-probe-")
            })
            .count();
        assert_eq!(leftovers, 0, "探测临时文件应已删除，残留 {leftovers} 个");
        clean_up(&root);
    }

    /// APPDATA 父目录可写、仅 logs 子目录不可写时，回退 exe 旁 `.SiungoPhotoMoving\logs`（#101）。
    #[test]
    fn test_log_dir_falls_back_when_appdata_logs_probe_fails() {
        let root = test_temp_dir("log-fallback");
        let appdata = root.join("appdata");
        let exe_dir = root.join("exe");
        fs::create_dir_all(appdata.join(APP_NAME).join("logs")).expect("建 appdata logs");
        fs::create_dir_all(&exe_dir).expect("建 exe 目录");

        // 注入探测：主候选（appdata 下）不可写；兜底隐藏目录可写。
        let result = log_dir_with_probe(Some(appdata.as_os_str()), &exe_dir, &|p: &Path| {
            !p.starts_with(&appdata)
        });

        assert_eq!(result, exe_dir.join(format!(".{APP_NAME}")).join("logs"));
        assert!(path_is_dir(&result));
        clean_up(&root);
    }

    /// 正常可写环境：logs 子目录探测通过，仍选 APPDATA `logs`。
    #[test]
    fn test_log_dir_uses_appdata_when_logs_writable() {
        let root = test_temp_dir("log-ok");
        let appdata = root.join("appdata");
        let exe_dir = root.join("exe");
        fs::create_dir_all(&exe_dir).expect("建 exe 目录");

        let result = log_dir_with_probe(Some(appdata.as_os_str()), &exe_dir, &|_| true);

        assert_eq!(result, appdata.join(APP_NAME).join("logs"));
        assert!(path_is_dir(&result));
        clean_up(&root);
    }

    /// 两个 logs 候选探测均失败时不抛异常，仍交出最后候选路径（保留既有兜底语义）。
    #[test]
    fn test_log_dir_never_raises_when_probe_fails_everywhere() {
        let root = test_temp_dir("log-nowhere");
        let appdata = root.join("appdata");
        let exe_dir = root.join("exe");
        fs::create_dir_all(&appdata).expect("建 appdata");
        fs::create_dir_all(&exe_dir).expect("建 exe");

        let result = log_dir_with_probe(Some(appdata.as_os_str()), &exe_dir, &|_| false);

        assert_eq!(result, exe_dir.join(format!(".{APP_NAME}")).join("logs"));
        clean_up(&root);
    }
}
