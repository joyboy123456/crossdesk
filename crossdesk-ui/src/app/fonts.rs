//! Font installation, including native macOS system fonts and CJK fallback.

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

    if let Some(bytes) = load_cjk_font() {
        definitions.font_data.insert(
            "crossdesk-cjk".into(),
            std::sync::Arc::new(FontData::from_owned(bytes)),
        );
        let proportional = definitions
            .families
            .entry(FontFamily::Proportional)
            .or_default();
        // On macOS keep SF Pro first for crisp Latin/numeric metrics and let
        // CJK handle Chinese glyphs; on other platforms keep CJK first so the
        // Chinese UI avoids mixed-baseline Latin fallbacks.
        #[cfg(target_os = "macos")]
        {
            let insert_at = usize::from(
                proportional
                    .first()
                    .is_some_and(|name| name == "crossdesk-macos-sans"),
            );
            proportional.insert(insert_at, "crossdesk-cjk".into());
        }
        #[cfg(not(target_os = "macos"))]
        proportional.insert(0, "crossdesk-cjk".into());

        // Keep Monospace ASCII/digits in a true monospace font (SF Mono / Menlo /
        // Hack) and only fall back to the CJK font for non-ASCII glyphs.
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

#[cfg(target_os = "macos")]
fn load_first_existing(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|path| std::fs::read(path).ok())
}

pub(crate) fn load_cjk_font() -> Option<Vec<u8>> {
    #[cfg(windows)]
    let candidates = {
        let windows_root = std::env::var("WINDIR")
            .or_else(|_| std::env::var("SystemRoot"))
            .unwrap_or_else(|_| r"C:\Windows".to_owned());
        [
            Some(format!("{windows_root}\\Fonts\\msyh.ttc")),
            Some(format!("{windows_root}\\Fonts\\msyhbd.ttc")),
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
