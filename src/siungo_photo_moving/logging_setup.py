"""日志：每次运行写一份独立文件到 %APPDATA%\\SiungoPhotoMoving\\logs。"""

from __future__ import annotations

import logging
import sys
from datetime import datetime
from pathlib import Path

from .paths import log_dir

_FORMAT = "%(asctime)s [%(levelname)s] %(name)s: %(message)s"
_configured = False


def setup_logging(verbose: bool = False, also_console: bool = False) -> Path | None:
    """配置根 logger，返回本次运行的日志文件路径（失败时返回 None）。"""
    global _configured
    if _configured:
        return getattr(setup_logging, "_path", None)

    root = logging.getLogger()
    root.setLevel(logging.DEBUG if verbose else logging.INFO)
    formatter = logging.Formatter(_FORMAT)

    log_path: Path | None = None
    try:
        stamp = datetime.now().strftime("%Y%m%d_%H%M%S")
        log_path = log_dir() / f"{stamp}.log"
        handler = logging.FileHandler(log_path, encoding="utf-8")
        handler.setFormatter(formatter)
        handler.setLevel(logging.DEBUG if verbose else logging.INFO)
        root.addHandler(handler)
    except OSError:
        log_path = None

    # 打包成 windowed exe 时 sys.stderr 是 None，不能挂 StreamHandler。
    if (also_console or log_path is None) and sys.stderr is not None:
        console = logging.StreamHandler(sys.stderr)
        console.setFormatter(formatter)
        root.addHandler(console)

    _configured = True
    setup_logging._path = log_path  # type: ignore[attr-defined]
    return log_path
