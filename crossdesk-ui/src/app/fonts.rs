//! Font installation, including native macOS/Windows system fonts and CJK fallback.

use eframe::egui::{self, FontData, FontDefinitions, FontFamily};
use iconflow::fonts;

pub(crate) fn install_fonts(ctx: &egui::Context) {
    let mut definitions = FontDefinitions::default();
    let fallback_fonts = definitions.font_data.keys().cloned().collect::<Vec<_>>();
    for font in fonts() {
        definitions.font_data.insert(
            font.family.to_owned(),
            std::sync::Arc::new(FontData::from_static(font.bytes)),
        );
        let family = definitions
            .families
            .entry(FontFamily::Name(font.family.into()))
            .or_default();
        family.push(font.family.to_owned());
        family.extend(fallback_fonts.iter().cloned());
    }

    #[cfg(target_os = "macos")]
    install_macos_latin_fonts(&mut definitions);
    #[cfg(windows)]
    install_windows_latin_fonts(&mut definitions);

    if let Some(bytes) = load_cjk_font() {
        definitions.font_data.insert(
            "crossdesk-cjk".into(),
            std::sync::Arc::new(FontData::from_owned(bytes)),
        );
        let proportional = definitions
            .families
            .entry(FontFamily::Proportional)
            .or_default();
        // On macOS and Windows keep the native UI sans font (SF Pro / Segoe UI)
        // first for crisp Latin/numeric metrics and let CJK handle Chinese
        // glyphs; on Linux keep CJK first to avoid mixed-baseline fallbacks.
        #[cfg(any(target_os = "macos", windows))]
        {
            let insert_at = usize::from(proportional.first().is_some_and(|name| {
                name == "crossdesk-macos-sans" || name == "crossdesk-windows-sans"
            }));
            proportional.insert(insert_at, "crossdesk-cjk".into());
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        proportional.insert(0, "crossdesk-cjk".into());

        // Keep Monospace ASCII/digits in a true monospace font (SF Mono / Menlo /
        // Cascadia Mono / Consolas / Hack) and only fall back to the CJK font
        // for non-ASCII glyphs.
        definitions
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("crossdesk-cjk".into());
    } else {
        log::warn!("no supported CJK system font found");
    }
    ctx.set_fonts(definitions);
}

#[cfg(target_os = "macos")]
fn install_macos_latin_fonts(definitions: &mut FontDefinitions) {
    if let Some(bytes) = load_first_existing(&[
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/HelveticaNeue.ttc",
    ]) {
        let mut font = FontData::from_owned(bytes);
        // Align SF Pro's Latin/numeric baseline with macOS CJK fonts in mixed lines.
        font.tweak.y_offset_factor = -0.08;
        definitions
            .font_data
            .insert("crossdesk-macos-sans".into(), std::sync::Arc::new(font));
        definitions
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "crossdesk-macos-sans".into());
    }

    if let Some(bytes) = load_first_existing(&[
        "/System/Library/Fonts/SFNSMono.ttf",
        "/System/Library/Fonts/Menlo.ttc",
    ]) {
        definitions.font_data.insert(
            "crossdesk-macos-mono".into(),
            std::sync::Arc::new(FontData::from_owned(bytes)),
        );
        definitions
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "crossdesk-macos-mono".into());
    }
}

#[cfg(windows)]
fn install_windows_latin_fonts(definitions: &mut FontDefinitions) {
    let fonts_dir = windows_fonts_dir();
    let sans_candidates = [
        format!("{fonts_dir}\\SegUIVar.ttf"),
        format!("{fonts_dir}\\segoeui.ttf"),
    ];
    if let Some(bytes) = load_first_existing_owned(&sans_candidates) {
        definitions.font_data.insert(
            "crossdesk-windows-sans".into(),
            std::sync::Arc::new(FontData::from_owned(bytes)),
        );
        definitions
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "crossdesk-windows-sans".into());
    }

    let mono_candidates = [
        format!("{fonts_dir}\\CascadiaMono.ttf"),
        format!("{fonts_dir}\\consola.ttf"),
    ];
    if let Some(bytes) = load_first_existing_owned(&mono_candidates) {
        definitions.font_data.insert(
            "crossdesk-windows-mono".into(),
            std::sync::Arc::new(FontData::from_owned(bytes)),
        );
        definitions
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "crossdesk-windows-mono".into());
    }
}

#[cfg(windows)]
fn windows_fonts_dir() -> String {
    let windows_root = std::env::var("WINDIR")
        .or_else(|_| std::env::var("SystemRoot"))
        .unwrap_or_else(|_| r"C:\Windows".to_owned());
    format!("{windows_root}\\Fonts")
}

#[cfg(target_os = "macos")]
fn load_first_existing(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|path| std::fs::read(path).ok())
}

#[cfg(windows)]
fn load_first_existing_owned(paths: &[String]) -> Option<Vec<u8>> {
    paths.iter().find_map(|path| std::fs::read(path).ok())
}

pub(crate) fn load_cjk_font() -> Option<Vec<u8>> {
    #[cfg(windows)]
    let candidates = {
        let fonts_dir = windows_fonts_dir();
        [
            Some(format!("{fonts_dir}\\msyh.ttc")),
            Some(format!("{fonts_dir}\\msyhbd.ttc")),
            Some(format!("{fonts_dir}\\simhei.ttf")),
        ]
    };
    #[cfg(target_os = "macos")]
    let candidates = [
        Some("/System/Library/Fonts/PingFang.ttc".to_owned()),
        Some("/System/Library/Fonts/Hiragino Sans GB.ttc".to_owned()),
        Some("/System/Library/Fonts/STHeiti Medium.ttc".to_owned()),
    ];
    #[cfg(not(any(windows, target_os = "macos")))]
    let candidates = [
        Some("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".to_owned()),
        Some("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc".to_owned()),
    ];

    candidates
        .into_iter()
        .flatten()
        .find_map(|path| std::fs::read(path).ok())
}
