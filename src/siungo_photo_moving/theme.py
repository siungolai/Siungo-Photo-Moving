"""烧鹅品牌视觉：暖橙 / 米白 / 暗棕，日间与夜间双主题。

配色与字体都是**值**：由 ``appearance`` 参数决定，调用方拿着值走。
不读全局状态，是因为一旦颜色藏在全局里，切换主题就只能靠调用方把每一样东西
再手工刷一遍（见 ``App._apply_tree_colors``）。

``install_theme`` 里那一次写文件是 CustomTkinter 逼的——它的主题 API 只收文件路径
或内置名（``ThemeManager.load_theme`` 内部直接 ``open()``），传不了 dict。
那一步是实现细节，不属于这个 module 的 interface。
"""

from __future__ import annotations

import contextlib
import json
import logging
import tkinter.font as tkfont
from collections.abc import Mapping
from dataclasses import dataclass, field
from pathlib import Path

import customtkinter as ctk

from .domain import Category
from .paths import app_data_dir

log = logging.getLogger(__name__)

# ---------------------------------------------------------------- 品牌色

ORANGE = "#C2410C"        # 烤鹅暖橙，主色
ORANGE_HOVER = "#9A3412"
ORANGE_BRIGHT = "#E8703A"  # 夜间模式的主色（在暗棕上仍够亮）
ORANGE_BRIGHT_HOVER = "#D2602C"
CREAM = "#FAF8F4"          # 米白
BROWN = "#1A1715"          # 暗棕
BROWN_SOFT = "#241F1C"
BROWN_LINE = "#3A322D"
LINE_LIGHT = "#E6DED4"
WHITE = "#FFFFFF"

#: 次要文字色（浅色主题, 深色主题）。
MUTED = (MUTED_LIGHT, MUTED_DARK) = ("#7A6C63", "#B5A79C")

OK = (OK_LIGHT, OK_DARK) = ("#2F7D53", "#6EE7A8")
WARN = (WARN_LIGHT, WARN_DARK) = ("#B45309", "#FBBF24")
DANGER = (DANGER_LIGHT, DANGER_DARK) = ("#B91C1C", "#F87171")

#: 分类 -> 强调色（浅色主题, 深色主题）。
CATEGORY_COLORS: dict[Category, tuple[str, str]] = {
    Category.RETOUCH: (ORANGE, ORANGE_BRIGHT),
    Category.KEEP: (OK_LIGHT, OK_DARK),
    Category.REJECT: (MUTED_LIGHT, MUTED_DARK),
    Category.VIDEO: (WARN_LIGHT, WARN_DARK),
}

#: 表格（ttk.Treeview）用的颜色。
TREE_COLORS = {
    "light": {
        "background": WHITE,
        "foreground": BROWN,
        "fieldbackground": WHITE,
        "heading_background": LINE_LIGHT,
        "heading_foreground": BROWN,
        "selected": "#F2E2D6",
        "selected_foreground": BROWN,
    },
    "dark": {
        "background": BROWN_SOFT,
        "foreground": CREAM,
        "fieldbackground": BROWN_SOFT,
        "heading_background": BROWN_LINE,
        "heading_foreground": CREAM,
        "selected": "#4A3A31",
        "selected_foreground": CREAM,
    },
}

HEADING_FONT_CANDIDATES = (
    "Noto Serif SC",
    "Source Han Serif SC",
    "Source Han Serif CN",
    "思源宋体",
    "Noto Serif CJK SC",
    "宋体",
    "SimSun",
    "Microsoft YaHei UI",
    "Microsoft YaHei",
)

BODY_FONT_CANDIDATES = (
    "Microsoft YaHei UI",
    "Microsoft YaHei",
    "微软雅黑",
    "Noto Sans SC",
    "Segoe UI",
    "SimSun",
)

MONO_FONT_CANDIDATES = ("Cascadia Mono", "Consolas", "Courier New")

_THEME_FILE_NAME = "siungo-brand.json"

#: 品牌色在浅色/深色主题下各自的取值。
_TWO_TONE = {
    "brand": (ORANGE, ORANGE_BRIGHT),
    "brand_hover": (ORANGE_HOVER, ORANGE_BRIGHT_HOVER),
    "muted": (MUTED_LIGHT, MUTED_DARK),
    "ok": (OK_LIGHT, OK_DARK),
    "warn": (WARN_LIGHT, WARN_DARK),
    "danger": (DANGER_LIGHT, DANGER_DARK),
}


# ---------------------------------------------------------------- 值对象


@dataclass(frozen=True)
class Palette:
    """一套配色。拿着它就不用再去问「现在是白天还是晚上」。"""

    appearance: str
    brand: str
    brand_hover: str
    muted: str
    ink: str
    ok: str
    warn: str
    danger: str
    tree: Mapping[str, str]
    categories: Mapping[Category, str]

    def category(self, category: Category) -> str:
        """某个分类在表格与按钮上的强调色。"""
        return self.categories.get(category, self.ink)

    def outline_button_kwargs(self) -> dict:
        """次要按钮（描边、无填充）的配色。

        必须显式给 text_color：CTk 的透明按钮仍会继承主题的米白字色，
        在日间的白卡片上会变成看不见的白字。
        """
        background = BROWN_SOFT if self.appearance == "dark" else "#F3E7DC"
        border = BROWN_LINE if self.appearance == "dark" else LINE_LIGHT
        return {
            "fg_color": "transparent",
            "border_width": 1,
            "border_color": border,
            "text_color": self.brand,
            "hover_color": background,
        }


@dataclass(frozen=True)
class Fonts:
    """三套字体。字体族只查一次，之后每处直接用。"""

    heading_family: str = field(default="TkDefaultFont")
    body_family: str = field(default="TkDefaultFont")
    mono_family: str = field(default="TkDefaultFont")

    def heading(self, size: int = 22, weight: str = "bold") -> ctk.CTkFont:
        return ctk.CTkFont(family=self.heading_family, size=size, weight=weight)

    def body(self, size: int = 13, weight: str = "normal") -> ctk.CTkFont:
        return ctk.CTkFont(family=self.body_family, size=size, weight=weight)

    def mono(self, size: int = 12) -> ctk.CTkFont:
        return ctk.CTkFont(family=self.mono_family, size=size)


def _pick_font(candidates: tuple[str, ...], fallback: str = "TkDefaultFont") -> str:
    """从候选里挑一个系统上真实存在的字体。"""
    try:
        available = {name.lower() for name in tkfont.families()}
    except Exception:  # noqa: BLE001 - 字体枚举失败不该让程序起不来
        return fallback
    for name in candidates:
        if name.lower() in available:
            return name
    return fallback


def fonts() -> Fonts:
    """当前系统上可用的三套字体。"""
    return Fonts(
        heading_family=_pick_font(HEADING_FONT_CANDIDATES),
        body_family=_pick_font(BODY_FONT_CANDIDATES),
        mono_family=_pick_font(MONO_FONT_CANDIDATES),
    )


def current_appearance() -> str:
    """'light' 或 'dark'（把 CTk 里的 system 解析成实际值）。"""
    return "dark" if ctk.get_appearance_mode().lower() == "dark" else "light"


def palette(appearance: str | None = None) -> Palette:
    """某个主题下的配色。``appearance`` 省略或给 ``system`` 时看当前实际外观。"""
    mode = appearance if appearance in ("light", "dark") else current_appearance()
    index = 1 if mode == "dark" else 0
    colors = {
        name: tones[index] for name, tones in _TWO_TONE.items()
    }
    ink = CREAM if mode == "dark" else BROWN
    return Palette(
        appearance=mode,
        ink=ink,
        tree=TREE_COLORS[mode],
        categories={
            category: tones[index] for category, tones in CATEGORY_COLORS.items()
        },
        **colors,
    )


# ---------------------------------------------------------------- 主题安装


def _theme_dict() -> dict:
    return {
        "CTk": {"fg_color": [CREAM, BROWN]},
        "CTkToplevel": {"fg_color": [CREAM, BROWN]},
        "CTkFrame": {
            "corner_radius": 10,
            "border_width": 0,
            "fg_color": [WHITE, BROWN_SOFT],
            "top_fg_color": [LINE_LIGHT, BROWN_LINE],
            "border_color": [LINE_LIGHT, BROWN_LINE],
        },
        "CTkButton": {
            "corner_radius": 8,
            "border_width": 0,
            "fg_color": [ORANGE, ORANGE_BRIGHT],
            "hover_color": [ORANGE_HOVER, ORANGE_BRIGHT_HOVER],
            "border_color": [LINE_LIGHT, BROWN_LINE],
            "text_color": [CREAM, BROWN],
            "text_color_disabled": ["#BFB3A8", "#6E6259"],
        },
        "CTkLabel": {
            "corner_radius": 0,
            "border_width": 0,
            "fg_color": "transparent",
            "border_color": [LINE_LIGHT, BROWN_LINE],
            "text_color": [BROWN, CREAM],
        },
        "CTkEntry": {
            "corner_radius": 8,
            "border_width": 1,
            "fg_color": [CREAM, BROWN],
            "border_color": [LINE_LIGHT, BROWN_LINE],
            "text_color": [BROWN, CREAM],
            "placeholder_text_color": [MUTED_LIGHT, MUTED_DARK],
        },
        "CTkCheckBox": {
            "corner_radius": 6,
            "border_width": 2,
            "fg_color": [ORANGE, ORANGE_BRIGHT],
            "border_color": [MUTED_LIGHT, MUTED_DARK],
            "hover_color": [ORANGE_HOVER, ORANGE_BRIGHT_HOVER],
            "checkmark_color": [CREAM, BROWN],
            "text_color": [BROWN, CREAM],
            "text_color_disabled": [MUTED_LIGHT, MUTED_DARK],
        },
        "CTkSwitch": {
            "corner_radius": 1000,
            "border_width": 3,
            "button_length": 0,
            "fg_color": ["#CFC5BA", BROWN_LINE],
            "progress_color": [ORANGE, ORANGE_BRIGHT],
            "button_color": [WHITE, "#D5C9BE"],
            "button_hover_color": [CREAM, CREAM],
            "text_color": [BROWN, CREAM],
            "text_color_disabled": [MUTED_LIGHT, MUTED_DARK],
        },
        "CTkRadioButton": {
            "corner_radius": 1000,
            "border_width_checked": 6,
            "border_width_unchecked": 3,
            "fg_color": [ORANGE, ORANGE_BRIGHT],
            "border_color": [MUTED_LIGHT, MUTED_DARK],
            "hover_color": [ORANGE_HOVER, ORANGE_BRIGHT_HOVER],
            "text_color": [BROWN, CREAM],
            "text_color_disabled": [MUTED_LIGHT, MUTED_DARK],
        },
        "CTkProgressBar": {
            "corner_radius": 1000,
            "border_width": 0,
            "fg_color": [LINE_LIGHT, BROWN_LINE],
            "progress_color": [ORANGE, ORANGE_BRIGHT],
            "border_color": [LINE_LIGHT, BROWN_LINE],
        },
        "CTkSlider": {
            "corner_radius": 1000,
            "button_corner_radius": 1000,
            "border_width": 6,
            "button_length": 0,
            "fg_color": [LINE_LIGHT, BROWN_LINE],
            "progress_color": [MUTED_LIGHT, MUTED_DARK],
            "button_color": [ORANGE, ORANGE_BRIGHT],
            "button_hover_color": [ORANGE_HOVER, ORANGE_BRIGHT_HOVER],
        },
        "CTkOptionMenu": {
            "corner_radius": 8,
            "fg_color": [ORANGE, ORANGE_BRIGHT],
            "button_color": [ORANGE_HOVER, ORANGE_BRIGHT_HOVER],
            "button_hover_color": ["#7C2D12", "#B85526"],
            "text_color": [CREAM, BROWN],
            "text_color_disabled": [MUTED_LIGHT, MUTED_DARK],
        },
        "CTkComboBox": {
            "corner_radius": 8,
            "border_width": 1,
            "fg_color": [CREAM, BROWN],
            "border_color": [LINE_LIGHT, BROWN_LINE],
            "button_color": [MUTED_LIGHT, BROWN_LINE],
            "button_hover_color": [BROWN_LINE, MUTED_DARK],
            "text_color": [BROWN, CREAM],
            "text_color_disabled": [MUTED_LIGHT, MUTED_DARK],
        },
        "CTkScrollbar": {
            "corner_radius": 1000,
            "border_spacing": 4,
            "fg_color": "transparent",
            "button_color": ["#CFC5BA", BROWN_LINE],
            "button_hover_color": [MUTED_LIGHT, MUTED_DARK],
        },
        "CTkSegmentedButton": {
            "corner_radius": 8,
            "border_width": 2,
            "fg_color": [LINE_LIGHT, BROWN_LINE],
            "selected_color": [ORANGE, ORANGE_BRIGHT],
            "selected_hover_color": [ORANGE_HOVER, ORANGE_BRIGHT_HOVER],
            "unselected_color": [LINE_LIGHT, BROWN_LINE],
            "unselected_hover_color": ["#D8CDBF", "#4A403A"],
            "text_color": [BROWN, CREAM],
            "text_color_disabled": [MUTED_LIGHT, MUTED_DARK],
        },
        "CTkTextbox": {
            "corner_radius": 8,
            "border_width": 1,
            "fg_color": [CREAM, BROWN],
            "border_color": [LINE_LIGHT, BROWN_LINE],
            "text_color": [BROWN, CREAM],
            "scrollbar_button_color": ["#CFC5BA", BROWN_LINE],
            "scrollbar_button_hover_color": [MUTED_LIGHT, MUTED_DARK],
        },
        "CTkScrollableFrame": {"label_fg_color": [LINE_LIGHT, BROWN_LINE]},
        "DropdownMenu": {
            "fg_color": [WHITE, "#2E2825"],
            "hover_color": ["#F1E8DD", BROWN_LINE],
            "text_color": [BROWN, CREAM],
        },
        "CTkFont": {
            "macOS": {"family": "PingFang SC", "size": 13, "weight": "normal"},
            "Windows": {"family": "Microsoft YaHei UI", "size": 13, "weight": "normal"},
            "Linux": {"family": "Noto Sans CJK SC", "size": 13, "weight": "normal"},
        },
    }


def install_theme(appearance: str = "light") -> None:
    """把品牌主题写成 JSON 并加载。必须在创建 CTk 窗口之前调用。

    写不出来（目录只读、盘满等）就退回 CustomTkinter 自带主题：
    宁可少一点品牌色，也不能让程序起不来。
    """
    try:
        path = app_data_dir() / _THEME_FILE_NAME
        path.write_text(
            json.dumps(_theme_dict(), ensure_ascii=False, indent=2), encoding="utf-8"
        )
    except OSError as exc:
        log.warning("品牌主题写不出来，改用 CustomTkinter 默认主题：%s", exc)
    else:
        ctk.set_default_color_theme(str(path))
    ctk.set_appearance_mode(appearance)


def apply_appearance(appearance: str) -> None:
    ctk.set_appearance_mode(appearance)


def style_treeview(widget, palette_value: Palette, fonts_value: Fonts) -> None:
    """给 ttk.Treeview 套上给定配色与字体。"""
    from tkinter import ttk

    colors = palette_value.tree
    style = ttk.Style(widget)
    # 个别 Tk 主题包不认 clam，套不上就用系统默认的，不该因此崩溃。
    with contextlib.suppress(Exception):
        style.theme_use("clam")
    style.configure(
        "Siungo.Treeview",
        background=colors["background"],
        fieldbackground=colors["fieldbackground"],
        foreground=colors["foreground"],
        rowheight=26,
        borderwidth=0,
        font=(fonts_value.body_family, 10),
    )
    style.configure(
        "Siungo.Treeview.Heading",
        background=colors["heading_background"],
        foreground=colors["heading_foreground"],
        relief="flat",
        font=(fonts_value.body_family, 10, "bold"),
    )
    style.map(
        "Siungo.Treeview",
        background=[("selected", colors["selected"])],
        foreground=[("selected", colors["selected_foreground"])],
    )
    style.map("Siungo.Treeview.Heading", background=[("active", colors["heading_background"])])


def icon_path() -> Path | None:
    """打包好的图标（存在才返回）。"""
    from .paths import executable_dir

    candidates = [
        Path(__file__).resolve().parent / "assets" / "icon.ico",
        executable_dir() / "assets" / "icon.ico",
    ]
    for candidate in candidates:
        if candidate.exists():
            return candidate
    return None
