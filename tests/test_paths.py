"""路径工具：Windows 长路径形式、配置目录落点。"""

from __future__ import annotations

import os
from pathlib import Path

from siungo_photo_moving import paths


def test_short_path_comes_back_absolute_without_prefix(tmp_path: Path) -> None:
    result = paths.as_long_path(tmp_path / "photo.jpg")
    assert result == os.path.abspath(str(tmp_path / "photo.jpg"))
    assert not result.startswith("\\\\?\\")


def test_long_path_gets_the_prefix(tmp_path: Path, deep_path) -> None:
    target = deep_path(tmp_path) / "photo.jpg"
    assert len(str(target)) >= 240

    result = paths.as_long_path(target)

    assert result.startswith("\\\\?\\")
    assert result.endswith("photo.jpg")
    assert len(result) > len(str(target))


def test_unc_path_uses_the_unc_form() -> None:
    long_unc = "\\\\server\\share\\" + ("d" * 40 + "\\") * 8 + "photo.jpg"
    assert len(long_unc) >= 240

    result = paths.as_long_path(long_unc)

    assert result.startswith("\\\\?\\UNC\\server\\share\\")


def test_prefix_is_never_added_twice(tmp_path: Path, deep_path) -> None:
    once = paths.as_long_path(deep_path(tmp_path))
    assert paths.as_long_path(once) == once


def test_path_exists_sees_files_behind_a_long_path(tmp_path: Path, deep_path) -> None:
    target = deep_path(tmp_path) / "photo.jpg"

    assert paths.path_exists(target) is False
    paths.ensure_parent_dir(target)
    assert paths.path_exists(target.parent) is True

    Path(paths.as_long_path(target)).write_bytes(b"x")
    assert paths.path_exists(target) is True


def test_ensure_parent_dir_is_idempotent(tmp_path: Path, deep_path) -> None:
    target = deep_path(tmp_path) / "photo.jpg"
    paths.ensure_parent_dir(target)
    paths.ensure_parent_dir(target)
    assert paths.path_exists(target.parent) is True


def test_app_data_dir_uses_appdata_when_writable(tmp_path: Path, monkeypatch) -> None:
    monkeypatch.setenv("APPDATA", str(tmp_path))
    result = paths.app_data_dir()
    assert result == tmp_path / "SiungoPhotoMoving"
    assert result.is_dir()


def test_app_data_dir_falls_back_beside_the_exe(tmp_path: Path, monkeypatch) -> None:
    """%APPDATA% 不可用时退回程序目录。"""
    blocker = tmp_path / "not-a-dir"
    blocker.write_text("我是文件，不是目录", encoding="utf-8")
    beside_exe = tmp_path / "程序目录"
    monkeypatch.setenv("APPDATA", str(blocker))
    monkeypatch.setattr(paths, "executable_dir", lambda: beside_exe)

    result = paths.app_data_dir()

    assert result == beside_exe / ".SiungoPhotoMoving"
    assert result.is_dir()


def test_app_data_dir_never_raises_when_nothing_is_writable(
    tmp_path: Path, monkeypatch
) -> None:
    """两处都写不了时也要把路径交出来，不抛异常——否则程序根本起不来。"""
    blocker = tmp_path / "not-a-dir"
    blocker.write_text("我是文件，不是目录", encoding="utf-8")
    monkeypatch.setenv("APPDATA", str(blocker))
    monkeypatch.setattr(paths, "executable_dir", lambda: blocker)

    result = paths.app_data_dir()

    assert result.name == ".SiungoPhotoMoving"
