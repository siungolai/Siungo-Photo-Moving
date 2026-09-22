"""测试公共夹具：用合成数据搭出各种工作目录，绝不碰真实素材。"""

from __future__ import annotations

import os
import pathlib
from collections.abc import Callable
from pathlib import Path

import pytest

from siungo_photo_moving.config import AppConfig
from siungo_photo_moving.domain import INBOX_DIR_NAME


@pytest.fixture
def job(tmp_path: Path) -> Path:
    """一个工作根目录（已建好「待分类」）。"""
    root = tmp_path / "某次拍摄"
    (root / INBOX_DIR_NAME).mkdir(parents=True)
    return root


@pytest.fixture
def write_files(job: Path) -> Callable[..., list[Path]]:
    """在指定位置造文件。

    ``folder`` 省略 = 待分类；``folder=""`` = 工作根目录；其余按名字建子文件夹。
    """

    def _write(*names: str, folder: str | None = None, content: bytes = b"data") -> list[Path]:
        base = job / (INBOX_DIR_NAME if folder is None else folder)
        base.mkdir(parents=True, exist_ok=True)
        paths: list[Path] = []
        for name in names:
            path = base / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(content)
            paths.append(path)
        return paths

    return _write


@pytest.fixture
def write_sidecar(job: Path) -> Callable[..., list[Path]]:
    """在工作根目录（不是待分类）造文件。"""

    def _write(*names: str) -> list[Path]:
        paths: list[Path] = []
        for name in names:
            path = job / name
            path.write_bytes(b"sidecar")
            paths.append(path)
        return paths

    return _write


@pytest.fixture
def make_list(job: Path) -> Callable[..., Path]:
    """写一份选片清单，默认放工作根目录。

    每行传一个元组（文件名, 状态[, 留言, 拍摄时间]），不足的列自动补空。
    """

    def _make(
        rows: list[tuple[str, ...]],
        *,
        header: tuple[str, ...] = ("文件名", "状态", "留言", "拍摄时间"),
        encoding: str = "utf-8-sig",
        delimiter: str = ",",
        name: str = "选片清单.csv",
        folder: str | None = None,
    ) -> Path:
        lines = [delimiter.join(header)]
        for row in rows:
            cells = list(row)
            while len(cells) < len(header):
                cells.append("")
            lines.append(delimiter.join(cells))
        base = job if folder is None else job / folder
        base.mkdir(parents=True, exist_ok=True)
        target = base / name
        target.write_text("\n".join(lines) + "\n", encoding=encoding)
        return target

    return _make


@pytest.fixture
def config() -> AppConfig:
    return AppConfig()


@pytest.fixture
def deep_path() -> Callable[..., Path]:
    """造一条超过 Windows 传统上限（260）的路径。"""

    def _deep(base: Path, minimum: int = 240) -> Path:
        target = base
        while len(str(target)) < minimum:
            target = target / ("d" * 30)
        return target

    return _deep


@pytest.fixture
def deny_long_plain_paths(monkeypatch) -> None:
    """模拟一台**没开长路径支持**的机器。

    这类机器上，超过 240 字符又没加 ``\\\\?\\`` 前缀的路径会直接失败。
    程序里每一处文件系统访问都必须走 ``paths.as_long_path``，否则会露馅：
    无论走 ``os.*`` 还是 ``pathlib.Path`` 的方法，这里都拦得住。
    """

    def _guard(path) -> None:
        text = str(path)
        if len(text) > 240 and not text.startswith("\\\\?\\"):
            raise OSError(206, f"模拟：该机器不支持超长路径：{text[:60]}…")

    def _wrap_os(name: str) -> None:
        real = getattr(os, name)
        if not callable(real):
            return
        monkeypatch.setattr(os, name, _guard_first(_guard, real))

    def _wrap_os_path(name: str) -> None:
        real = getattr(os.path, name)
        monkeypatch.setattr(os.path, name, _guard_first(_guard, real))

    def _wrap_path_method(name: str) -> None:
        real = getattr(pathlib.Path, name)

        def wrapper(self, *args, **kwargs):
            _guard(self)
            return real(self, *args, **kwargs)

        monkeypatch.setattr(pathlib.Path, name, wrapper)

    for name in ("stat", "makedirs", "scandir", "mkdir", "remove"):
        _wrap_os(name)
    for name in ("exists", "isdir", "isfile"):
        _wrap_os_path(name)
    for name in ("exists", "is_dir", "is_file", "stat", "mkdir", "iterdir"):
        _wrap_path_method(name)


def _guard_first(guard, func):
    def wrapper(path, *args, **kwargs):
        guard(path)
        return func(path, *args, **kwargs)

    return wrapper


def set_mtime(path: Path, timestamp: float) -> None:
    os.utime(path, (timestamp, timestamp))
