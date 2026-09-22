"""路径工具：exe 定位、配置目录、Windows 长路径。"""

from __future__ import annotations

import os
import sys
from pathlib import Path

from . import APP_NAME

#: Windows 上超过这个长度的路径需要 ``\\?\`` 前缀才稳。
_LONG_PATH_THRESHOLD = 240


def is_frozen() -> bool:
    """是否运行在 PyInstaller 打出来的 exe 里。"""
    return bool(getattr(sys, "frozen", False))


def executable_dir() -> Path:
    """exe 所在目录；未打包时退回项目根目录。"""
    if is_frozen():
        return Path(sys.executable).resolve().parent
    return Path(__file__).resolve().parents[2]


def app_data_dir() -> Path:
    """配置与日志的落点：%%APPDATA%%\\SiungoPhotoMoving。

    目录不可写时退回 exe 同目录；两处都建不出来时仍然把路径交出去，
    由调用方容忍写失败（日志、配置、主题都做了兜底）——绝不在这里抛异常，
    否则程序连启动都做不到。
    """
    candidates: list[Path] = []
    base = os.environ.get("APPDATA")
    if base:
        candidates.append(Path(base) / APP_NAME)
    candidates.append(executable_dir() / f".{APP_NAME}")
    for candidate in candidates:
        try:
            candidate.mkdir(parents=True, exist_ok=True)
            return candidate
        except OSError:
            continue
    return candidates[-1]


def log_dir() -> Path:
    path = app_data_dir() / "logs"
    path.mkdir(parents=True, exist_ok=True)
    return path


def as_long_path(path: str | Path) -> str:
    """把路径转成 Windows 长路径形式，规避 MAX_PATH 限制。"""
    text = str(path)
    if os.name != "nt":
        return text
    absolute = os.path.abspath(text)
    if absolute.startswith("\\\\?\\"):
        return absolute
    if len(absolute) < _LONG_PATH_THRESHOLD:
        return absolute
    if absolute.startswith("\\\\"):
        return "\\\\?\\UNC\\" + absolute.lstrip("\\")
    return "\\\\?\\" + absolute


def path_exists(path: str | Path) -> bool:
    """``Path.exists()`` 的长路径版。

    程序里凡是判断文件在不在，都该走这里：超长路径必须先加 ``\\\\?\\`` 前缀，
    否则在没开长路径支持的机器上会直接失败。
    """
    return os.path.exists(as_long_path(path))


def path_is_dir(path: str | Path) -> bool:
    """``Path.is_dir()`` 的长路径版。"""
    return os.path.isdir(as_long_path(path))


def ensure_parent_dir(path: str | Path) -> None:
    """确保 ``path`` 的父目录存在（超长路径同样可用）。"""
    parent = as_long_path(Path(path).parent)
    if not os.path.isdir(parent):
        os.makedirs(parent, exist_ok=True)
