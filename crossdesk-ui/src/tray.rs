#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TrayAction {
    Open,
    Quit,
}

#[cfg(any(windows, target_os = "macos"))]
pub struct TrayController {
    tray: tray_icon::TrayIcon,
    status_item: tray_icon::menu::MenuItem,
    open_id: tray_icon::menu::MenuId,
    quit_id: tray_icon::menu::MenuId,
}

#[cfg(any(windows, target_os = "macos"))]
impl TrayController {
    pub fn new() -> Result<Self, tray_icon::Error> {
        use tray_icon::{
            Icon, TrayIconBuilder,
            menu::{Menu, MenuItem, PredefinedMenuItem},
        };

        let menu = Menu::new();
        let status_item = MenuItem::new("状态：空闲", false, None);
        let open = MenuItem::new("打开 CrossDesk", true, None);
        let quit = MenuItem::new("退出 CrossDesk", true, None);
        menu.append(&status_item).expect("append tray status item");
        menu.append(&PredefinedMenuItem::separator())
            .expect("append tray separator");
        menu.append(&open).expect("append tray open item");
        menu.append(&PredefinedMenuItem::separator())
            .expect("append tray separator");
        menu.append(&quit).expect("append tray quit item");

        #[cfg(target_os = "macos")]
        let (pixels, icon_size) = (macos_template_pixels(), 44);
        #[cfg(not(target_os = "macos"))]
        let (pixels, icon_size) = (tray_pixels(), 32);

        let icon = Icon::from_rgba(pixels, icon_size, icon_size).expect("valid tray icon pixels");
        let builder = TrayIconBuilder::new()
            .with_tooltip("CrossDesk")
            .with_menu(Box::new(menu))
            .with_icon(icon);
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_as_template(true);
        let tray = builder.build()?;

        Ok(Self {
            tray,
            status_item,
            open_id: open.id().clone(),
            quit_id: quit.id().clone(),
        })
    }

    /// Show the current session in the tray tooltip and status menu item, so
    /// it can be read while the window is hidden.
    pub fn set_status(&self, text: &str) {
        if let Err(error) = self.tray.set_tooltip(Some(text)) {
            log::debug!("failed to update tray tooltip: {error}");
        }
        let label = format_status_menu_label(text);
        self.status_item.set_text(label);
    }

    pub fn is_active(&self) -> bool {
        true
    }

    pub fn poll(&self) -> Option<TrayAction> {
        let event = tray_icon::menu::MenuEvent::receiver().try_recv().ok()?;
        if event.id == self.open_id {
            Some(TrayAction::Open)
        } else if event.id == self.quit_id {
            Some(TrayAction::Quit)
        } else {
            None
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn format_status_menu_label(title: &str) -> String {
    match title.strip_prefix("CrossDesk · ") {
        Some(summary) if !summary.is_empty() => format!("状态：{summary}"),
        _ => "状态：空闲".to_owned(),
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub struct TrayController;

#[cfg(not(any(windows, target_os = "macos")))]
impl TrayController {
    pub fn new() -> Result<Self, std::convert::Infallible> {
        Ok(Self)
    }

    pub fn set_status(&self, _text: &str) {}

    pub fn is_active(&self) -> bool {
        false
    }

    pub fn poll(&self) -> Option<TrayAction> {
        None
    }
}

#[cfg(target_os = "macos")]
#[derive(Clone, Copy)]
struct RoundedRect {
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    radius: f32,
}

#[cfg(target_os = "macos")]
impl RoundedRect {
    fn sdf(self, px: f32, py: f32) -> f32 {
        let qx = (px - self.cx).abs() - (self.hx - self.radius);
        let qy = (py - self.cy).abs() - (self.hy - self.radius);
        let outside = qx.max(0.0).hypot(qy.max(0.0));
        let inside = qx.max(qy).min(0.0);
        outside + inside - self.radius
    }

    fn stroke_alpha(self, px: f32, py: f32, half_width: f32) -> f32 {
        let dist = self.sdf(px, py).abs() - half_width;
        (0.5 - dist).clamp(0.0, 1.0)
    }

    fn fill_alpha(self, px: f32, py: f32) -> f32 {
        (0.5 - self.sdf(px, py)).clamp(0.0, 1.0)
    }
}

#[cfg(target_os = "macos")]
fn macos_template_pixels() -> Vec<u8> {
    const SIZE: usize = 44;
    let mut pixels = vec![0u8; SIZE * SIZE * 4];

    let left_screen = RoundedRect {
        cx: 11.5,
        cy: 19.5,
        hx: 7.5,
        hy: 6.5,
        radius: 2.5,
    };
    let right_screen = RoundedRect {
        cx: 32.5,
        cy: 19.5,
        hx: 7.5,
        hy: 6.5,
        radius: 2.5,
    };
    let left_stand = RoundedRect {
        cx: 11.5,
        cy: 29.5,
        hx: 3.8,
        hy: 1.2,
        radius: 1.0,
    };
    let right_stand = RoundedRect {
        cx: 32.5,
        cy: 29.5,
        hx: 3.8,
        hy: 1.2,
        radius: 1.0,
    };
    let bridge = RoundedRect {
        cx: 22.0,
        cy: 19.5,
        hx: 3.2,
        hy: 1.35,
        radius: 1.0,
    };

    // Two crisp linked displays in monochrome black+alpha so macOS renders
    // the template icon cleanly on both light and dark menu bars.
    for y in 0..SIZE {
        for x in 0..SIZE {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            let alpha = left_screen
                .stroke_alpha(px, py, 1.35)
                .max(right_screen.stroke_alpha(px, py, 1.35))
                .max(left_stand.fill_alpha(px, py))
                .max(right_stand.fill_alpha(px, py))
                .max(bridge.fill_alpha(px, py))
                .clamp(0.0, 1.0);
            if alpha > 0.0 {
                let offset = (y * SIZE + x) * 4;
                pixels[offset + 3] = (alpha * 255.0).round() as u8;
            }
        }
    }
    pixels
}

#[cfg(windows)]
fn tray_pixels() -> Vec<u8> {
    let mut pixels = vec![0; 32 * 32 * 4];
    paint_rect(&mut pixels, 3, 5, 19, 14, [37, 99, 235, 255]);
    paint_rect(&mut pixels, 10, 13, 19, 14, [15, 23, 42, 255]);
    paint_rect(&mut pixels, 12, 15, 15, 10, [248, 250, 252, 255]);
    pixels
}

#[cfg(windows)]
fn paint_rect(pixels: &mut [u8], x: usize, y: usize, width: usize, height: usize, color: [u8; 4]) {
    for row in y..(y + height).min(32) {
        for column in x..(x + width).min(32) {
            let offset = (row * 32 + column) * 4;
            pixels[offset..offset + 4].copy_from_slice(&color);
        }
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn tray_status_menu_label_formats_idle_and_active_titles() {
        assert_eq!(format_status_menu_label("CrossDesk"), "状态：空闲");
        assert_eq!(
            format_status_menu_label("CrossDesk · 正在控制 Mac-mini-M4"),
            "状态：正在控制 Mac-mini-M4"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_template_icon_is_monochrome_retina_rgba() {
        let pixels = macos_template_pixels();
        assert_eq!(pixels.len(), 44 * 44 * 4);
        let (rgba, remainder) = pixels.as_chunks::<4>();
        assert!(remainder.is_empty());
        assert!(rgba.iter().all(|px| px[0] == 0 && px[1] == 0 && px[2] == 0));
        assert!(rgba.iter().any(|px| px[3] > 200));
    }
}
