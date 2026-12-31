//! 系统 CJK 字体回退链：只登记本机已装字体，不打包字体文件。
//!
//! Windows 下优先微软雅黑 UI；宋体作为标题衬底；Consolas / Cascadia Mono 作为等宽。
//! 任一字体缺失就跳过；某一字族一个本机字体都没登记时，保留 egui 内置默认族，
//! 不把该族覆盖成未登记字体名（否则 epaint 查字会 panic：No font data found）。

use egui::{FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;
use std::sync::Arc;

/// 字族归属：正文与标题共用、仅标题、等宽。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    /// 同时进入正文（Proportional）与标题（Name("SimSun")）回退链。
    BodyHeading,
    /// 仅进入标题回退链。
    HeadingOnly,
    /// 进入等宽（Monospace）回退链。
    Mono,
}

/// 待登记字体候选：文件名、登记族名、归属字族。顺序即回退优先级。
struct Candidate {
    file: &'static str,
    family: &'static str,
    role: Role,
}

/// 全部字体候选。Consolas 在 Windows 10/11 的真实文件名为 `consola.ttf`，
/// `consolas.ttf` 为旧称/其它候选，依次尝试；同一族名只登记一次。
const CANDIDATES: &[Candidate] = &[
    Candidate {
        file: "msyh.ttc",
        family: "Microsoft YaHei UI",
        role: Role::BodyHeading,
    },
    Candidate {
        file: "simsun.ttc",
        family: "SimSun",
        role: Role::HeadingOnly,
    },
    Candidate {
        file: "consola.ttf",
        family: "Consolas",
        role: Role::Mono,
    },
    Candidate {
        file: "consolas.ttf",
        family: "Consolas",
        role: Role::Mono,
    },
    Candidate {
        file: "cascadiamono.ttf",
        family: "Cascadia Mono",
        role: Role::Mono,
    },
];

/// 各字族收集到的本机已登记字体名（顺序即回退优先级）。
#[derive(Default, Clone, PartialEq, Eq, Debug)]
pub(crate) struct FamilyLists {
    body: Vec<String>,
    heading: Vec<String>,
    mono: Vec<String>,
}

/// 装配结果：各字族回退链 + 已登记族名对应的字体字节（生产代码写入 font_data）。
struct Assembled {
    lists: FamilyLists,
    fonts: Vec<(String, Vec<u8>)>,
}

fn assign_role(role: Role, family: &str, lists: &mut FamilyLists) {
    match role {
        Role::BodyHeading => {
            lists.body.push(family.to_string());
            lists.heading.push(family.to_string());
        }
        Role::HeadingOnly => lists.heading.push(family.to_string()),
        Role::Mono => lists.mono.push(family.to_string()),
    }
}

/// 按候选顺序、依据 `read` 取字体字节；返回 `None` 表示该文件缺失跳过。
/// 已存在且未重复登记的族名归入对应字族，字节进入待写入表。
fn assemble(candidates: &[Candidate], read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Assembled {
    let mut lists = FamilyLists::default();
    let mut fonts = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for c in candidates {
        let Some(bytes) = read(c.file) else {
            continue;
        };
        if seen.contains(&c.family) {
            continue;
        }
        seen.push(c.family);
        assign_role(c.role, c.family, &mut lists);
        fonts.push((c.family.to_string(), bytes));
    }
    Assembled { lists, fonts }
}

/// 某字族收集到本机字体时才覆盖 egui 默认族；空列表返回 `None`，
/// 保留 `FontDefinitions::default()` 的内置已登记链，不插入未登记占位名。
fn family_override(list: &[String]) -> Option<Vec<String>> {
    if list.is_empty() {
        None
    } else {
        Some(list.to_vec())
    }
}

pub fn install(ctx: &egui::Context) {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
    let fonts_dir = PathBuf::from(windir).join("Fonts");

    let mut fonts = FontDefinitions::default();
    let read = |file: &str| std::fs::read(fonts_dir.join(file)).ok();
    let assembled = assemble(CANDIDATES, &read);

    for (family, bytes) in assembled.fonts {
        fonts
            .font_data
            .insert(family, Arc::new(FontData::from_owned(bytes)));
    }

    let lists = assembled.lists;
    if let Some(body) = family_override(&lists.body) {
        fonts.families.insert(FontFamily::Proportional, body);
    }
    if let Some(heading) = family_override(&lists.heading) {
        fonts
            .families
            .insert(FontFamily::Name("SimSun".into()), heading);
    }
    if let Some(mono) = family_override(&lists.mono) {
        fonts.families.insert(FontFamily::Monospace, mono);
    }
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 注入存在性：命中的候选返回空字节（单测只校验字族归属，不关心字形）。
    fn with_present<'a>(present: &'a [&'a str]) -> impl Fn(&str) -> Option<Vec<u8>> + 'a {
        |file: &str| present.contains(&file).then(Vec::new)
    }

    #[test]
    fn mono_empty_does_not_produce_unregistered_name() {
        let assembled = assemble(CANDIDATES, &with_present(&["msyh.ttc"]));
        assert!(assembled.lists.mono.is_empty());
        assert_eq!(family_override(&assembled.lists.mono), None);
        assert!(!assembled.lists.mono.iter().any(|n| n == "Monospace"));
    }

    #[test]
    fn consola_ttf_registers_as_consolas() {
        let assembled = assemble(CANDIDATES, &with_present(&["consola.ttf"]));
        assert_eq!(assembled.lists.mono, vec!["Consolas".to_string()]);
        assert_eq!(
            family_override(&assembled.lists.mono),
            Some(vec!["Consolas".to_string()])
        );
        assert_eq!(
            assembled.fonts.iter().map(|(f, _)| f.as_str()).collect::<Vec<_>>(),
            vec!["Consolas"]
        );
    }

    #[test]
    fn consolas_legacy_name_also_registers_consolas() {
        let assembled = assemble(CANDIDATES, &with_present(&["consolas.ttf"]));
        assert_eq!(assembled.lists.mono, vec!["Consolas".to_string()]);
    }

    #[test]
    fn consola_precedence_dedupes_same_family() {
        let assembled = assemble(
            CANDIDATES,
            &with_present(&["consola.ttf", "consolas.ttf", "cascadiamono.ttf"]),
        );
        assert_eq!(
            assembled.lists.mono,
            vec!["Consolas".to_string(), "Cascadia Mono".to_string()]
        );
    }

    #[test]
    fn cascadia_mono_retained_when_present() {
        let assembled = assemble(CANDIDATES, &with_present(&["cascadiamono.ttf"]));
        assert_eq!(assembled.lists.mono, vec!["Cascadia Mono".to_string()]);
    }

    #[test]
    fn body_empty_keeps_default_family() {
        let assembled = assemble(CANDIDATES, &with_present(&["consola.ttf"]));
        assert!(assembled.lists.body.is_empty());
        assert_eq!(family_override(&assembled.lists.body), None);
        assert!(!assembled.lists.body.iter().any(|n| n == "Proportional"));
    }

    #[test]
    fn production_does_not_push_unregistered_placeholder() {
        let src = include_str!("fonts.rs");
        let prod = src
            .split("#[cfg(test)]")
            .next()
            .expect("生产代码段应存在");
        assert!(
            !prod.contains("mono.push(\"Monospace\""),
            "mono 不得回退到未登记的 Monospace 占位名"
        );
        assert!(
            !prod.contains("body.push(\"Proportional\""),
            "body 不得回退到未登记的 Proportional 占位名"
        );
    }
}
