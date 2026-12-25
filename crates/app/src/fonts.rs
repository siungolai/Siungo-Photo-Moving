//! 系统 CJK 字体回退链：只登记本机已装字体，不打包字体文件。
//!
//! Windows 下优先微软雅黑 UI；宋体作为标题衬底；Consolas / Cascadia Mono 作为等宽。
//! 任一字体缺失就跳过，回退到 egui 内置默认字体。

use egui::{FontData, FontDefinitions, FontFamily};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn register(
    path: &Path,
    family: &str,
    fonts: &mut FontDefinitions,
    body: &mut Vec<String>,
    heading: &mut Vec<String>,
    mono: &mut Vec<String>,
) {
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    fonts
        .font_data
        .insert(family.to_string(), Arc::new(FontData::from_owned(bytes)));
    match family {
        "Consolas" | "Cascadia Mono" => mono.push(family.to_string()),
        "SimSun" => heading.push(family.to_string()),
        _ => {
            body.push(family.to_string());
            heading.push(family.to_string());
        }
    }
}

pub fn install(ctx: &egui::Context) {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
    let fonts_dir = PathBuf::from(windir).join("Fonts");

    let mut fonts = FontDefinitions::default();
    let mut body: Vec<String> = Vec::new();
    let mut heading: Vec<String> = Vec::new();
    let mut mono: Vec<String> = Vec::new();

    register(
        &fonts_dir.join("msyh.ttc"),
        "Microsoft YaHei UI",
        &mut fonts,
        &mut body,
        &mut heading,
        &mut mono,
    );
    register(
        &fonts_dir.join("simsun.ttc"),
        "SimSun",
        &mut fonts,
        &mut body,
        &mut heading,
        &mut mono,
    );
    register(
        &fonts_dir.join("consolas.ttf"),
        "Consolas",
        &mut fonts,
        &mut body,
        &mut heading,
        &mut mono,
    );
    register(
        &fonts_dir.join("cascadiamono.ttf"),
        "Cascadia Mono",
        &mut fonts,
        &mut body,
        &mut heading,
        &mut mono,
    );

    if body.is_empty() {
        body.push("Proportional".to_string());
    }
    if heading.is_empty() {
        heading.push("Proportional".to_string());
    }
    if mono.is_empty() {
        mono.push("Monospace".to_string());
    }

    fonts.families.insert(FontFamily::Proportional, body);
    fonts
        .families
        .insert(FontFamily::Name("SimSun".into()), heading);
    fonts.families.insert(FontFamily::Monospace, mono);
    ctx.set_fonts(fonts);
}
