//! 品牌色与 light/dark 调色板。
//!
//! 色值对齐 Python `theme.py`：橙 `#C2410C`、米白 `#FAF8F4`、深棕 `#1A1715`。
//! 品牌色与文案语义不改，只把同一份颜色映射到 egui 的 Visuals。

use egui::{Color32, Stroke, Visuals};
use siungo_core::domain::Category;

fn h(hex: &str) -> Color32 {
    Color32::from_hex(hex).expect("品牌色 hex 合法")
}

fn orange() -> Color32 {
    h("#C2410C")
}
fn orange_hover() -> Color32 {
    h("#9A3412")
}
fn orange_bright() -> Color32 {
    h("#E8703A")
}
fn orange_bright_hover() -> Color32 {
    h("#D2602C")
}
fn cream() -> Color32 {
    h("#FAF8F4")
}
fn brown() -> Color32 {
    h("#1A1715")
}
fn brown_soft() -> Color32 {
    h("#241F1C")
}
fn brown_line() -> Color32 {
    h("#3A322D")
}
fn line_light() -> Color32 {
    h("#E6DED4")
}
fn muted_light() -> Color32 {
    h("#7A6C63")
}
fn muted_dark() -> Color32 {
    h("#B5A79C")
}
fn ok_light() -> Color32 {
    h("#2F7D53")
}
fn ok_dark() -> Color32 {
    h("#6EE7A8")
}
fn warn_light() -> Color32 {
    h("#B45309")
}
fn warn_dark() -> Color32 {
    h("#FBBF24")
}

/// 当前外观下的取色集合。
#[derive(Clone, Debug)]
pub struct Palette {
    pub dark: bool,
    pub brand: Color32,
    pub brand_hover: Color32,
    pub muted: Color32,
    pub ink: Color32,
    pub ok: Color32,
    pub warn: Color32,
}

impl Palette {
    /// `appearance` 取值 `light` / `dark` / `system`；`system_dark` 来自系统主题探测。
    pub fn for_appearance(appearance: &str, system_dark: bool) -> Self {
        let dark = match appearance {
            "dark" => true,
            "light" => false,
            _ => system_dark,
        };
        Self {
            dark,
            brand: if dark { orange_bright() } else { orange() },
            brand_hover: if dark { orange_bright_hover() } else { orange_hover() },
            muted: if dark { muted_dark() } else { muted_light() },
            ink: if dark { cream() } else { brown() },
            ok: if dark { ok_dark() } else { ok_light() },
            warn: if dark { warn_dark() } else { warn_light() },
        }
    }

    /// 分类取色：精修=品牌橙，保留=绿，不保留=灰，视频=琥珀。
    pub fn category_color(&self, category: Category) -> Color32 {
        match category {
            Category::Retouch => self.brand,
            Category::Keep => self.ok,
            Category::Reject => self.muted,
            Category::Video => self.warn,
        }
    }

    pub fn visuals(&self) -> Visuals {
        let mut visuals = if self.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        visuals.extreme_bg_color = if self.dark { brown() } else { cream() };
        visuals.panel_fill = if self.dark { brown_soft() } else { Color32::WHITE };
        visuals.window_fill = if self.dark { brown_soft() } else { Color32::WHITE };
        visuals.window_stroke = Stroke::new(1.0f32, if self.dark { brown_line() } else { line_light() });
        visuals.override_text_color = Some(self.ink);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0f32, self.ink);
        visuals.widgets.noninteractive.bg_stroke =
            Stroke::new(1.0f32, if self.dark { brown_line() } else { line_light() });
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0f32, self.brand_hover);
        visuals
    }
}
