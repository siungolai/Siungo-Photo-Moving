"""主题：品牌 JSON 的落点、写不出来时的降级，以及配色/字体是值而不是全局状态。"""

from __future__ import annotations

import json
from pathlib import Path

from siungo_photo_moving import paths, theme
from siungo_photo_moving.domain import Category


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


# ---------------------------------------------------------------- 值是值


def test_palette_is_decided_by_its_argument_not_by_global_state() -> None:
    """配色由参数决定：一次调用里要两套就得到两套，不去问「现在是白天还是晚上」。"""
    light = theme.palette("light")
    dark = theme.palette("dark")

    assert light.appearance == "light"
    assert dark.appearance == "dark"
    assert light.muted != dark.muted
    assert light.category(Category.RETOUCH) == theme.ORANGE
    assert dark.category(Category.RETOUCH) == theme.ORANGE_BRIGHT


def test_palette_gives_every_category_its_own_colour() -> None:
    palette = theme.palette("light")

    colours = {category: palette.category(category) for category in Category}

    assert len(set(colours.values())) == len(Category)
    assert colours[Category.RETOUCH] == theme.ORANGE
    assert colours[Category.KEEP] == theme.OK_LIGHT
    assert colours[Category.VIDEO] == theme.WARN_LIGHT


def test_outline_button_keeps_its_text_visible() -> None:
    """透明按钮必须显式给字色，否则日间的白卡片上会变成看不见的白字。"""
    kwargs = theme.palette("light").outline_button_kwargs()

    assert kwargs["fg_color"] == "transparent"
    assert kwargs["text_color"] == theme.ORANGE


def test_fonts_hand_back_three_families() -> None:
    fonts = theme.fonts()

    assert fonts.heading_family
    assert fonts.body_family
    assert fonts.mono_family
