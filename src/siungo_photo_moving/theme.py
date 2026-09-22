"""烧鹅品牌视觉：暖橙 / 米白 / 暗棕，日间与夜间双主题。

配色取自品牌设计稿 v1.1。夜间模式用更亮的橙，保证按钮文字对比度仍达 WCAG AA。
"""

from __future__ import annotations

import contextlib
import json
import logging
import tkinter.font as tkfont
from pathlib import Path

import customtkinter as ctk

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

MUTED_LIGHT = "#7A6C63"
MUTED_DARK = "#B5A79C"

OK_LIGHT = "#2F7D53"
OK_DARK = "#6EE7A8"
WARN_LIGHT = "#B45309"
WARN_DARK = "#FBBF24"
DANGER_LIGHT = "#B91C1C"
DANGER_DARK = "#F87171"

#: 表格（ttk.Treeview）用的颜色，跟随主题切换。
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

#: 分类对应的强调色（浅色主题, 深色主题）。
CATEGORY_COLORS = {
    "精修": (ORANGE, ORANGE_BRIGHT),
    "保留": (OK_LIGHT, OK_DARK),
    "不保留": (MUTED_LIGHT, MUTED_DARK),
    "视频": (WARN_LIGHT, WARN_DARK),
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


def current_appearance() -> str:
    """'light' 或 'dark'（把 system 解析成实际值）。"""
    return "dark" if ctk.get_appearance_mode().lower() == "dark" else "light"


def pick_font(candidates: tuple[str, ...], fallback: str = "TkDefaultFont") -> str:
    """从候选里挑一个系统上真实存在的字体。"""
    try:
        available = {name.lower() for name in tkfont.families()}
    except Exception:  # noqa: BLE001 - 字体枚举失败不该让程序起不来
        return fallback
    for name in candidates:
        if name.lower() in available:
            return name
    return fallback


def heading_font(size: int = 22, weight: str = "bold") -> ctk.CTkFont:
    return ctk.CTkFont(family=pick_font(HEADING_FONT_CANDIDATES), size=size, weight=weight)


def body_font(size: int = 13, weight: str = "normal") -> ctk.CTkFont:
    return ctk.CTkFont(family=pick_font(BODY_FONT_CANDIDATES), size=size, weight=weight)


def mono_font(size: int = 12) -> ctk.CTkFont:
    return ctk.CTkFont(family=pick_font(MONO_FONT_CANDIDATES), size=size)


def style_treeview(widget, appearance: str | None = None) -> None:
    """给 ttk.Treeview 套上当前主题的颜色。"""
    from tkinter import ttk

    mode = appearance or current_appearance()
    colors = TREE_COLORS.get(mode, TREE_COLORS["light"])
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
        font=(pick_font(BODY_FONT_CANDIDATES), 10),
    )
    style.configure(
        "Siungo.Treeview.Heading",
        background=colors["heading_background"],
        foreground=colors["heading_foreground"],
        relief="flat",
        font=(pick_font(BODY_FONT_CANDIDATES), 10, "bold"),
    )
    style.map(
        "Siungo.Treeview",
        background=[("selected", colors["selected"])],
        foreground=[("selected", colors["selected_foreground"])],
    )
    style.map("Siungo.Treeview.Heading", background=[("active", colors["heading_background"])])


def outline_button_kwargs() -> dict:
    """次要按钮（描边、无填充）的配色。

    必须显式给 text_color：CTk 的透明按钮仍会继承主题的米白字色，
    在日间的白卡片上会变成看不见的白字。
    """
    return {
        "fg_color": "transparent",
        "border_width": 1,
        "border_color": (LINE_LIGHT, BROWN_LINE),
        "text_color": (ORANGE, ORANGE_BRIGHT),
        "hover_color": ("#F3E7DC", "#2E2825"),
    }


def category_color(category: str) -> str:
    light, dark = CATEGORY_COLORS.get(category, (BROWN, CREAM))
    return dark if current_appearance() == "dark" else light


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
