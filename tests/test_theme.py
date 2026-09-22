"""主题：品牌 JSON 的落点，以及写不出来时的降级。"""

from __future__ import annotations

import json
from pathlib import Path

from siungo_photo_moving import paths, theme


def test_install_theme_writes_the_brand_file(tmp_path: Path, monkeypatch) -> None:
    monkeypatch.setenv("APPDATA", str(tmp_path))

    theme.install_theme("dark")

    written = tmp_path / "SiungoPhotoMoving" / "siungo-brand.json"
    assert written.is_file()
    data = json.loads(written.read_text(encoding="utf-8"))
    assert data["CTkButton"]["fg_color"] == [theme.ORANGE, theme.ORANGE_BRIGHT]
    assert data["CTk"]["fg_color"] == [theme.CREAM, theme.BROWN]


def test_install_theme_survives_an_unwritable_location(tmp_path: Path, monkeypatch) -> None:
    """配置目录写不了也得能启动：退回 CustomTkinter 自带主题，而不是崩在启动阶段。"""
    blocker = tmp_path / "not-a-dir"
    blocker.write_text("我是文件，不是目录", encoding="utf-8")
    monkeypatch.setenv("APPDATA", str(blocker))
    monkeypatch.setattr(paths, "executable_dir", lambda: blocker)

    theme.install_theme("light")  # 不抛异常即通过

    assert theme.current_appearance() in {"light", "dark"}
