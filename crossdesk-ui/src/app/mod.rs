//! The CrossDesk desktop window.
//!
//! [`CrossDeskApp`] holds the whole UI state and the bridge to the service;
//! the submodules render it. Pages live in [`pages`], reusable drawing
//! helpers in [`widgets`], the modal dialogs in [`dialogs`], and the pure
//! geometry behind the screen-layout editor in [`geometry`] where it can be
//! tested on its own.

mod dialogs;
mod fonts;
mod geometry;
mod pages;
mod session;
mod widgets;

#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use eframe::egui::{
    self, Align, CornerRadius, Frame, Id, Layout, RichText, Sense, Stroke, UiBuilder, Vec2,
};
use lan_mouse_ipc::{ClientHandle, FrontendEvent, FrontendRequest};

#[cfg(target_os = "macos")]
use crate::macos_privacy::{self, PermissionState};
#[cfg(windows)]
use crate::windows_system;
use crate::{
    bridge::{Bridge, BridgeEvent},
    model::{UiState, position_label},
    theme,
    tray::{TrayAction, TrayController},
};

const SIDEBAR_WIDTH: f32 = 216.0;
/// Space reserved at the top of the window for the native macOS traffic lights
/// when full-size content view is enabled.
#[cfg(target_os = "macos")]
const MACOS_TITLEBAR_INSET: f32 = 28.0;
#[cfg(not(target_os = "macos"))]
const MACOS_TITLEBAR_INSET: f32 = 0.0;
/// Height of the integrated Windows 11-style caption bar when frameless chrome is active.
const WINDOWS_TITLEBAR_HEIGHT: f32 = 32.0;
/// Width of each Windows 11 caption button (Minimize / Maximize / Close).
const WINDOWS_CAPTION_BUTTON_WIDTH: f32 = 46.0;
/// Edge hit-test thickness for resizing a frameless Windows window.
const WINDOWS_RESIZE_BORDER: f32 = 5.0;
/// Windows 11 close-button hover red (#C42B1C).
const WINDOWS_CLOSE_HOVER: egui::Color32 = egui::Color32::from_rgb(196, 43, 28);
/// Windows 11 close-button pressed red (#B22719).
const WINDOWS_CLOSE_PRESSED: egui::Color32 = egui::Color32::from_rgb(178, 39, 25);
/// caption size for the densest sidebar text
const CAPTION_SIZE_SMALL: f32 = 10.5;
const THEME_STORAGE_KEY: &str = "crossdesk_theme";
const UPDATE_STORAGE_KEY: &str = "crossdesk_auto_update_check";

use dialogs::{Editor, Notice, PendingPosition, ScanDialog};
use fonts::install_fonts;
use widgets::nav_item;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Page {
    Devices,
    Authorization,
    Settings,
}

pub struct CrossDeskApp {
    bridge: Bridge,
    state: UiState,
    page: Page,
    last_page: Page,
    selected: Option<ClientHandle>,
    editor: Option<Editor>,
    editor_dialog_open: bool,
    scan: Option<ScanDialog>,
    scan_dialog_open: bool,
    delete_confirmation: Option<ClientHandle>,
    delete_dialog_open: bool,
    pending_positions: HashMap<ClientHandle, PendingPosition>,
    connected: bool,
    connection_detail: String,
    notice: Option<Notice>,
    local_hostname: String,
    local_port: String,
    auth_description: String,
    auth_fingerprint: String,
    local_commit: [u8; 8],
    updates: crate::updates::Updates,
    tray: Option<TrayController>,
    owns_service: bool,
    quit_requested: bool,
    selected_theme: egui::Theme,
    /// Whether to render the frameless Windows 11 integrated titlebar chrome.
    windows_chrome: bool,
    /// the session shown right now, and since when
    session_since: Option<(crate::model::Session, Instant)>,
    #[cfg(target_os = "macos")]
    macos_permissions: PermissionState,
    #[cfg(target_os = "macos")]
    initial_macos_permissions: PermissionState,
    #[cfg(target_os = "macos")]
    last_macos_permission_poll: Instant,
    #[cfg(target_os = "macos")]
    macos_restart_required: bool,
    #[cfg(windows)]
    windows_autostart: bool,
    #[cfg(windows)]
    windows_elevated: bool,
}

impl CrossDeskApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        local_commit: [u8; 8],
        owns_service: bool,
        version: &str,
    ) -> Self {
        let tray = match TrayController::new() {
            Ok(tray) => Some(tray),
            Err(error) => {
                log::warn!("failed to create tray icon: {error}");
                None
            }
        };

        let app = Self::from_parts(
            cc,
            local_commit,
            owns_service,
            Bridge::start(cc.egui_ctx.clone()),
            tray,
            version,
        );
        #[cfg(target_os = "macos")]
        macos_privacy::fire_initial_prompts();
        app
    }

    fn from_parts(
        cc: &eframe::CreationContext<'_>,
        local_commit: [u8; 8],
        owns_service: bool,
        bridge: Bridge,
        tray: Option<TrayController>,
        version: &str,
    ) -> Self {
        install_fonts(&cc.egui_ctx);
        theme::configure_style(&cc.egui_ctx);
        let selected_theme = cc
            .storage
            .and_then(|storage| storage.get_string(THEME_STORAGE_KEY))
            .as_deref()
            .and_then(parse_theme)
            .unwrap_or_else(|| cc.egui_ctx.theme());
        cc.egui_ctx.set_theme(selected_theme);

        #[cfg(target_os = "macos")]
        let macos_permissions = macos_privacy::permission_state();

        Self {
            bridge,
            state: UiState::new(),
            page: Page::Devices,
            last_page: Page::Devices,
            selected: None,
            editor: None,
            editor_dialog_open: false,
            scan: None,
            scan_dialog_open: false,
            delete_confirmation: None,
            delete_dialog_open: false,
            pending_positions: HashMap::new(),
            connected: false,
            connection_detail: "正在连接后台服务".into(),
            notice: None,
            local_hostname: hostname::get()
                .ok()
                .and_then(|name| name.into_string().ok())
                .unwrap_or_else(|| "本机".into()),
            local_port: lan_mouse_ipc::DEFAULT_PORT.to_string(),
            auth_description: String::new(),
            auth_fingerprint: String::new(),
            local_commit,
            updates: crate::updates::Updates::new(
                version,
                local_commit,
                cc.storage
                    .and_then(|s| s.get_string(UPDATE_STORAGE_KEY))
                    .as_deref()
                    != Some("false"),
            ),
            tray,
            owns_service,
            quit_requested: false,
            selected_theme,
            windows_chrome: cfg!(windows),
            session_since: None,
            #[cfg(target_os = "macos")]
            macos_permissions,
            #[cfg(target_os = "macos")]
            initial_macos_permissions: macos_permissions,
            #[cfg(target_os = "macos")]
            last_macos_permission_poll: Instant::now(),
            #[cfg(target_os = "macos")]
            macos_restart_required: false,
            #[cfg(windows)]
            windows_autostart: windows_system::is_autostart_enabled(),
            #[cfg(windows)]
            windows_elevated: windows_system::is_elevated(),
        }
    }

    #[cfg(test)]
    fn for_test(cc: &eframe::CreationContext<'_>) -> Self {
        let mut app = Self::from_parts(cc, *b"test0000", false, Bridge::for_test(), None, "0.11.0");
        app.updates.automatic = false;
        app.connected = true;
        app.connection_detail = "后台服务已连接".into();
        #[cfg(target_os = "macos")]
        {
            let granted = PermissionState {
                accessibility: true,
                input_monitoring: true,
                post_events: true,
            };
            app.macos_permissions = granted;
            app.initial_macos_permissions = granted;
        }
        app
    }

    fn drain_bridge(&mut self) {
        while let Some(event) = self.bridge.try_event() {
            match event {
                BridgeEvent::Connected => {
                    self.connected = true;
                    self.connection_detail = "后台服务已连接".into();
                }
                BridgeEvent::Disconnected(detail) => {
                    self.connected = false;
                    self.state.controllers.clear();
                    self.state.control_state = Default::default();
                    self.connection_detail = detail;
                    if !self.pending_positions.is_empty() {
                        self.pending_positions.clear();
                        self.show_notice("服务连接中断，未确认的方向更改已恢复", true);
                    }
                }
                BridgeEvent::Frontend(event) => self.apply_frontend_event(event),
            }
        }

        if self.bridge.resync_if_overflowed() {
            self.show_notice("界面状态已重新同步", false);
        }

        let expired = self
            .pending_positions
            .iter()
            .filter_map(|(handle, pending)| pending.expired().then_some(*handle))
            .collect::<Vec<_>>();
        if !expired.is_empty() {
            for handle in expired {
                self.pending_positions.remove(&handle);
            }
            let _ = self.bridge.request(FrontendRequest::Sync);
            self.show_notice("方向更新超时，已恢复服务端状态", true);
        }
    }

    fn apply_frontend_event(&mut self, event: FrontendEvent) {
        match &event {
            FrontendEvent::State(handle, config, _) => {
                if self
                    .pending_positions
                    .get(handle)
                    .is_some_and(|pending| pending.target == config.pos)
                {
                    self.pending_positions.remove(handle);
                    self.show_notice("屏幕方向已保存", false);
                }
            }
            FrontendEvent::Deleted(handle) | FrontendEvent::NoSuchClient(handle) => {
                if self.selected == Some(*handle) {
                    self.selected = None;
                }
                self.pending_positions.remove(handle);
            }
            FrontendEvent::PortChanged(port, message) => {
                self.local_port = port.to_string();
                if let Some(message) = message {
                    self.show_notice(message.clone(), true);
                }
            }
            FrontendEvent::Error(message) => self.show_notice(message.clone(), true),
            FrontendEvent::ConnectionAttempt { fingerprint }
                if !self.state.pending_authorizations.contains(fingerprint) =>
            {
                self.page = Page::Authorization;
                self.show_notice("收到新的设备授权请求", false);
            }
            FrontendEvent::ControlMode(lan_mouse_ipc::ControlMode::ReceiveOnly) => {
                self.scan = None;
                self.editor = None;
                self.delete_confirmation = None;
            }
            FrontendEvent::DeviceConnected { addr, .. }
                if !self.state.controllers.contains_key(addr) =>
            {
                self.show_notice(format!("设备已连接：{addr}"), false)
            }
            FrontendEvent::DeviceEntered { addr, pos, .. } => {
                self.show_notice(format!("设备从{}进入：{addr}", position_label(*pos)), false)
            }
            FrontendEvent::IncomingDisconnected(addr) => {
                self.show_notice(format!("设备已断开：{addr}"), true)
            }
            _ => {}
        }

        self.state.apply(event);
        if self.selected.is_none() {
            self.selected = self.state.clients.keys().next().copied();
        }
    }

    fn show_notice(&mut self, text: impl Into<String>, error: bool) {
        self.notice = Some(Notice {
            text: text.into(),
            error,
            created: Instant::now(),
        });
    }

    fn send(&mut self, request: FrontendRequest) -> bool {
        if !self.connected {
            self.show_notice("后台服务尚未连接，请稍后重试", true);
            return false;
        }

        match self.bridge.request(request) {
            Ok(()) => true,
            Err(error) => {
                self.show_notice(error, true);
                false
            }
        }
    }

    fn side_nav(&mut self, ui: &mut egui::Ui, height: f32) {
        let palette = theme::palette(ui);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(SIDEBAR_WIDTH, height), Sense::hover());
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, palette.bg_canvas);
        ui.painter().vline(
            rect.right() - 0.5,
            rect.y_range(),
            Stroke::new(1.0, palette.border),
        );

        let inner = egui::Rect::from_min_max(
            egui::Pos2::new(rect.left() + 14.0, rect.top() + 20.0 + MACOS_TITLEBAR_INSET),
            egui::Pos2::new(rect.right() - 14.0, rect.bottom() - 20.0),
        );
        let mut nav = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::top_down(Align::LEFT)),
        );
        nav.spacing_mut().item_spacing = Vec2::new(8.0, 3.0);

        // Brand mark: gradient tile + wordmark + tagline.
        nav.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            widgets::icon_tile(ui, "arrow-left-right", 34.0, palette.accent, true);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.add_space(1.0);
                ui.label(
                    RichText::new("CrossDesk")
                        .size(16.0)
                        .strong()
                        .color(palette.text)
                        .extra_letter_spacing(0.2),
                );
                ui.label(
                    RichText::new("一套键鼠 · 多台电脑")
                        .size(CAPTION_SIZE_SMALL)
                        .color(palette.text_muted),
                );
            });
        });
        nav.add_space(26.0);
        nav.label(theme::caption_text("导航").color(palette.text_muted));
        nav.add_space(4.0);

        let pending = self.state.pending_authorizations.len();
        let settings_badge = self
            .macos_settings_badge()
            .or_else(|| self.updates.available.as_ref().map(|_| (1, false)));
        for (page, icon_name, label, badge) in [
            (
                Page::Devices,
                "monitor",
                "设备",
                Some((self.state.clients.len(), false)),
            ),
            (
                Page::Authorization,
                "shield-check",
                "授权",
                Some((pending, true)),
            ),
            (Page::Settings, "settings-2", "设置", settings_badge),
        ] {
            if nav_item(&mut nav, self.page, page, icon_name, label, badge) {
                self.page = page;
            }
        }

        // Footer: this machine, service state and the theme switch.
        const FOOTER_HEIGHT: f32 = 128.0;
        const SESSION_CARD_HEIGHT: f32 = 58.0 + 10.0;
        let show_session = self.state.session() != crate::model::Session::Idle;
        let reserved = FOOTER_HEIGHT
            + if show_session {
                SESSION_CARD_HEIGHT
            } else {
                0.0
            };
        let remaining = nav.available_height() - reserved;
        if remaining > 0.0 {
            nav.add_space(remaining);
        }
        if show_session {
            self.sidebar_session_card(&mut nav);
            nav.add_space(10.0);
        }
        let (color, text) = if self.connected {
            (palette.success, "服务已连接")
        } else {
            (palette.warning, "正在重连")
        };
        theme::full_card(
            &mut nav,
            Frame::new()
                .fill(palette.surface)
                .stroke(Stroke::new(1.0, palette.border))
                .corner_radius(CornerRadius::same(theme::CARD_RADIUS))
                .inner_margin(egui::Margin::same(10)),
            |ui| {
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    widgets::icon_tile(ui, "laptop", 28.0, palette.accent, false);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add(
                            egui::Label::new(
                                RichText::new(&self.local_hostname)
                                    .size(theme::BODY_SIZE - 0.5)
                                    .strong()
                                    .color(palette.text),
                            )
                            .truncate(),
                        );
                        ui.label(
                            theme::mono_text(format!(":{}", self.local_port), CAPTION_SIZE_SMALL)
                                .color(palette.text_muted),
                        );
                    });
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    theme::status_dot(ui, color);
                    ui.label(
                        RichText::new(text)
                            .size(theme::CAPTION_SIZE)
                            .color(palette.text_secondary),
                    );
                })
                .response
                .on_hover_text(&self.connection_detail);
                let dark = ui.ctx().theme() == egui::Theme::Dark;
                if let Some(index) = widgets::segmented_icons(
                    ui,
                    [
                        ("sun-medium", "切换到亮色主题", !dark),
                        ("moon", "切换到暗色主题", dark),
                    ],
                ) {
                    let next = if index == 0 {
                        egui::Theme::Light
                    } else {
                        egui::Theme::Dark
                    };
                    self.selected_theme = next;
                    ui.ctx().set_theme(next);
                }
            },
        );
    }

    fn page_header(&mut self, ui: &mut egui::Ui) {
        let palette = theme::palette(ui);
        let (caption, title, subtitle) = match self.page {
            Page::Devices if self.state.control_mode == lan_mouse_ipc::ControlMode::ReceiveOnly => {
                (
                    "工作区",
                    "本机是被控端",
                    "本机只接收已授权设备的键鼠输入，不能反向控制",
                )
            }
            Page::Devices if self.state.control_mode == lan_mouse_ipc::ControlMode::SendOnly => (
                "工作区",
                "本机是主控端",
                "本机键鼠 → 被控设备，拖动屏幕调整方向",
            ),
            Page::Devices => ("工作区", "屏幕布局", "拖动屏幕到四个方向，调整设备相对位置"),
            Page::Authorization => ("信任", "设备授权", "管理证书指纹，审批待授权设备"),
            Page::Settings => ("系统", "本机设置", "端口、输入服务、剪贴板与控制方式"),
        };
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(theme::caption_text(caption).color(palette.accent));
                ui.label(theme::title_text(title).color(palette.text));
                ui.label(
                    RichText::new(subtitle)
                        .size(theme::BODY_SIZE)
                        .color(palette.text_muted),
                );
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.page == Page::Devices
                    && self.state.control_mode != lan_mouse_ipc::ControlMode::ReceiveOnly
                    && widgets::primary_button(ui, Some("plus"), "添加设备").clicked()
                {
                    self.open_scanner(ui.ctx());
                }
            });
        });
    }

    fn handle_window_lifecycle(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "macos")]
        self.poll_macos_permissions(ctx);

        self.handle_shortcuts(ctx);

        if let Some(action) = self.tray.as_ref().and_then(TrayController::poll) {
            match action {
                TrayAction::Open => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                TrayAction::Quit => self.request_quit(ctx),
            }
        }

        if ctx.input(|input| input.viewport().close_requested()) && !self.quit_requested {
            self.close_or_hide_window(ctx, true);
        }
    }

    fn close_or_hide_window(&mut self, ctx: &egui::Context, from_close_request: bool) {
        if self.tray.as_ref().is_some_and(TrayController::is_active) {
            if from_close_request {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        } else {
            self.request_quit(ctx);
        }
    }

    fn macos_settings_badge(&self) -> Option<(usize, bool)> {
        #[cfg(target_os = "macos")]
        {
            if self.macos_restart_required {
                return Some((1, true));
            }
            let missing = usize::from(!self.macos_permissions.accessibility)
                + usize::from(!self.macos_permissions.input_monitoring);
            if missing > 0 {
                return Some((missing, true));
            }
        }
        None
    }

    fn has_open_modal(&self) -> bool {
        self.scan.is_some() || self.editor.is_some() || self.delete_confirmation.is_some()
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            if self.delete_confirmation.is_some() {
                self.delete_confirmation = None;
            } else if self.editor.is_some() {
                self.editor = None;
            } else if self.scan.is_some() {
                self.scan = None;
            }
            return;
        }

        let command_only = egui::Modifiers::COMMAND;
        if ctx.input_mut(|input| input.consume_key(command_only, egui::Key::Q)) {
            self.request_quit(ctx);
            return;
        }
        if self.tray.as_ref().is_some_and(TrayController::is_active)
            && ctx.input_mut(|input| input.consume_key(command_only, egui::Key::W))
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            return;
        }

        if self.has_open_modal() {
            return;
        }

        if ctx.input_mut(|input| input.consume_key(command_only, egui::Key::Num1)) {
            self.page = Page::Devices;
        } else if ctx.input_mut(|input| input.consume_key(command_only, egui::Key::Num2)) {
            self.page = Page::Authorization;
        } else if ctx.input_mut(|input| input.consume_key(command_only, egui::Key::Num3))
            || ctx.input_mut(|input| input.consume_key(command_only, egui::Key::Comma))
        {
            self.page = Page::Settings;
        } else if ctx.input_mut(|input| input.consume_key(command_only, egui::Key::N)) {
            self.page = Page::Devices;
            self.open_scanner(ctx);
        }
    }

    #[cfg(target_os = "macos")]
    fn macos_titlebar_drag_strip(ui: &mut egui::Ui, window_rect: egui::Rect) {
        // Reserve x < 78.0 for the native macOS traffic-light buttons.
        let drag_rect = egui::Rect::from_min_max(
            egui::Pos2::new(
                (window_rect.left() + 78.0).min(window_rect.right()),
                window_rect.top(),
            ),
            egui::Pos2::new(
                window_rect.right(),
                window_rect.top() + MACOS_TITLEBAR_INSET,
            ),
        );
        if drag_rect.width() <= 0.0 {
            return;
        }
        let response = ui.interact(
            drag_rect,
            Id::new("macos-titlebar-drag"),
            Sense::click_and_drag(),
        );
        if response.double_clicked() {
            let maximized = ui
                .ctx()
                .input(|input| input.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        } else if response.is_pointer_button_down_on()
            && ui.ctx().input(|input| input.pointer.primary_pressed())
        {
            // AppKit's performWindowDragWithEvent requires the initial mouse-down event.
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    fn windows_titlebar(&mut self, ui: &mut egui::Ui, window_rect: egui::Rect) {
        let ctx = ui.ctx().clone();
        let maximized = ctx.input(|input| input.viewport().maximized.unwrap_or(false));
        if !maximized {
            self.handle_windows_resize(&ctx, window_rect);
        }
        let buttons_width = WINDOWS_CAPTION_BUTTON_WIDTH * 3.0;
        let caption_left = (window_rect.right() - buttons_width).max(window_rect.left());
        let resize_inset = if maximized {
            0.0
        } else {
            WINDOWS_RESIZE_BORDER
        };

        let drag_rect = egui::Rect::from_min_max(
            egui::Pos2::new(
                window_rect.left() + resize_inset,
                window_rect.top() + resize_inset,
            ),
            egui::Pos2::new(caption_left, window_rect.top() + WINDOWS_TITLEBAR_HEIGHT),
        );
        if drag_rect.width() > 0.0 && drag_rect.height() > 0.0 {
            let drag = ui.interact(
                drag_rect,
                Id::new("windows-titlebar-drag"),
                Sense::click_and_drag(),
            );
            if drag.double_clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
            } else if drag.is_pointer_button_down_on()
                && ctx.input(|input| input.pointer.primary_pressed())
            {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }
        }

        let palette = theme::palette(ui);
        let painter = ui.painter();
        let top = window_rect.top();
        let hit_top = top + resize_inset;
        let bottom = top + WINDOWS_TITLEBAR_HEIGHT;

        // Minimize button
        let min_rect = egui::Rect::from_min_max(
            egui::Pos2::new(caption_left, top),
            egui::Pos2::new(caption_left + WINDOWS_CAPTION_BUTTON_WIDTH, bottom),
        );
        let min_hit = egui::Rect::from_min_max(
            egui::Pos2::new(min_rect.left(), hit_top),
            min_rect.right_bottom(),
        );
        let min_resp = ui.interact(min_hit, Id::new("win-caption-minimize"), Sense::click());
        min_resp
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "最小化"));
        if min_resp.hovered() || min_resp.is_pointer_button_down_on() {
            let fill = if min_resp.is_pointer_button_down_on() {
                palette.border
            } else {
                palette.surface_raised
            };
            painter.rect_filled(min_rect, CornerRadius::ZERO, fill);
        }
        let min_color = if min_resp.hovered() {
            palette.text
        } else {
            palette.text_secondary
        };
        let mc = min_rect.center();
        painter.line_segment(
            [
                egui::Pos2::new(mc.x - 5.0, mc.y),
                egui::Pos2::new(mc.x + 5.0, mc.y),
            ],
            Stroke::new(1.0, min_color),
        );
        if min_resp.clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }

        // Maximize / Restore button
        let max_rect = egui::Rect::from_min_max(
            egui::Pos2::new(min_rect.right(), top),
            egui::Pos2::new(min_rect.right() + WINDOWS_CAPTION_BUTTON_WIDTH, bottom),
        );
        let max_hit = egui::Rect::from_min_max(
            egui::Pos2::new(max_rect.left(), hit_top),
            max_rect.right_bottom(),
        );
        let max_label = if maximized { "还原" } else { "最大化" };
        let max_resp = ui.interact(max_hit, Id::new("win-caption-maximize"), Sense::click());
        max_resp
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, max_label));
        let max_bg = if max_resp.is_pointer_button_down_on() {
            Some(palette.border)
        } else if max_resp.hovered() {
            Some(palette.surface_raised)
        } else {
            None
        };
        if let Some(fill) = max_bg {
            painter.rect_filled(max_rect, CornerRadius::ZERO, fill);
        }
        let max_color = if max_resp.hovered() {
            palette.text
        } else {
            palette.text_secondary
        };
        let xc = max_rect.center();
        if maximized {
            let back = egui::Rect::from_center_size(
                egui::Pos2::new(xc.x + 1.5, xc.y - 1.5),
                Vec2::splat(7.5),
            );
            let front = egui::Rect::from_center_size(
                egui::Pos2::new(xc.x - 1.0, xc.y + 1.0),
                Vec2::splat(7.5),
            );
            painter.rect_stroke(
                back,
                CornerRadius::same(1),
                Stroke::new(1.0, max_color),
                egui::StrokeKind::Inside,
            );
            painter.rect_filled(front, CornerRadius::same(1), max_bg.unwrap_or(palette.bg));
            painter.rect_stroke(
                front,
                CornerRadius::same(1),
                Stroke::new(1.0, max_color),
                egui::StrokeKind::Inside,
            );
        } else {
            let box_rect = egui::Rect::from_center_size(xc, Vec2::splat(9.0));
            painter.rect_stroke(
                box_rect,
                CornerRadius::same(1),
                Stroke::new(1.0, max_color),
                egui::StrokeKind::Inside,
            );
        }
        if max_resp.clicked() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
        }

        // Close button (Windows 11 signature red hover)
        let close_rect = egui::Rect::from_min_max(
            egui::Pos2::new(max_rect.right(), top),
            egui::Pos2::new(window_rect.right(), bottom),
        );
        let close_hit = egui::Rect::from_min_max(
            egui::Pos2::new(close_rect.left(), hit_top),
            egui::Pos2::new(window_rect.right() - resize_inset, bottom),
        );
        let close_resp = ui.interact(close_hit, Id::new("win-caption-close"), Sense::click());
        close_resp
            .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "关闭"));
        if close_resp.is_pointer_button_down_on() {
            painter.rect_filled(close_rect, CornerRadius::ZERO, WINDOWS_CLOSE_PRESSED);
        } else if close_resp.hovered() {
            painter.rect_filled(close_rect, CornerRadius::ZERO, WINDOWS_CLOSE_HOVER);
        }
        let close_color = if close_resp.hovered() || close_resp.is_pointer_button_down_on() {
            egui::Color32::WHITE
        } else {
            palette.text_secondary
        };
        let cc = close_rect.center();
        painter.line_segment(
            [
                egui::Pos2::new(cc.x - 4.5, cc.y - 4.5),
                egui::Pos2::new(cc.x + 4.5, cc.y + 4.5),
            ],
            Stroke::new(1.1, close_color),
        );
        painter.line_segment(
            [
                egui::Pos2::new(cc.x + 4.5, cc.y - 4.5),
                egui::Pos2::new(cc.x - 4.5, cc.y + 4.5),
            ],
            Stroke::new(1.1, close_color),
        );
        if close_resp.clicked() {
            self.close_or_hide_window(&ctx, false);
        }

        // Crisp 1px outer border when windowed so the frameless window stands out.
        if !maximized {
            painter.rect_stroke(
                window_rect,
                CornerRadius::ZERO,
                Stroke::new(1.0, palette.border_strong.gamma_multiply(0.75)),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn handle_windows_resize(&self, ctx: &egui::Context, window_rect: egui::Rect) {
        if self.has_open_modal() {
            return;
        }
        let Some(pos) = ctx.input(|input| input.pointer.hover_pos()) else {
            return;
        };

        let left = pos.x <= window_rect.left() + WINDOWS_RESIZE_BORDER;
        let right = pos.x >= window_rect.right() - WINDOWS_RESIZE_BORDER;
        let top = pos.y <= window_rect.top() + WINDOWS_RESIZE_BORDER;
        let bottom = pos.y >= window_rect.bottom() - WINDOWS_RESIZE_BORDER;

        let direction = match (left, right, top, bottom) {
            (true, false, true, false) => Some((
                egui::ResizeDirection::NorthWest,
                egui::CursorIcon::ResizeNwSe,
            )),
            (false, true, true, false) => Some((
                egui::ResizeDirection::NorthEast,
                egui::CursorIcon::ResizeNeSw,
            )),
            (true, false, false, true) => Some((
                egui::ResizeDirection::SouthWest,
                egui::CursorIcon::ResizeNeSw,
            )),
            (false, true, false, true) => Some((
                egui::ResizeDirection::SouthEast,
                egui::CursorIcon::ResizeNwSe,
            )),
            (true, false, false, false) => Some((
                egui::ResizeDirection::West,
                egui::CursorIcon::ResizeHorizontal,
            )),
            (false, true, false, false) => Some((
                egui::ResizeDirection::East,
                egui::CursorIcon::ResizeHorizontal,
            )),
            (false, false, true, false) => Some((
                egui::ResizeDirection::North,
                egui::CursorIcon::ResizeVertical,
            )),
            (false, false, false, true) => Some((
                egui::ResizeDirection::South,
                egui::CursorIcon::ResizeVertical,
            )),
            _ => None,
        };

        if let Some((dir, cursor)) = direction {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|input| input.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
            }
        }
    }

    fn request_quit(&mut self, ctx: &egui::Context) {
        if self.quit_requested {
            return;
        }
        self.quit_requested = true;
        if self.owns_service {
            let _ = self.bridge.request(FrontendRequest::ShutdownService);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    #[cfg(target_os = "macos")]
    fn poll_macos_permissions(&mut self, ctx: &egui::Context) {
        if self.last_macos_permission_poll.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_macos_permission_poll = Instant::now();

        let current = macos_privacy::permission_state();
        if self.macos_permissions.any_granted() && current.any_revoked_from(self.macos_permissions)
        {
            log::warn!("macOS input permission was revoked; exiting for input safety");
            self.request_quit(ctx);
            return;
        }

        if current.any_granted_from(self.initial_macos_permissions) {
            self.macos_restart_required = true;
            self.show_notice("权限已授予，请重启 CrossDesk 使输入服务生效", false);
        }
        self.macos_permissions = current;
    }
}

impl eframe::App for CrossDeskApp {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(UPDATE_STORAGE_KEY, self.updates.automatic.to_string());
        storage.set_string(
            THEME_STORAGE_KEY,
            match self.selected_theme {
                egui::Theme::Dark => "dark",
                egui::Theme::Light => "light",
            }
            .to_owned(),
        );
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_window_lifecycle(ctx);
        self.drain_bridge();
        self.drain_scan();
        if self.updates.poll(ctx) {
            self.show_notice("发现 CrossDesk 新版本，请到设置查看", false);
        }
        self.track_session(ctx);
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let palette = theme::palette(ui);
        // Since egui 0.35 a Frame hugs its content instead of filling the
        // available space, so the window background must be painted explicitly.
        let window_rect = ui.available_rect_before_wrap();
        ui.painter()
            .rect_filled(window_rect, CornerRadius::ZERO, palette.bg);
        Frame::central_panel(ui.style()).show(ui, |ui| {
            #[cfg(target_os = "macos")]
            Self::macos_titlebar_drag_strip(ui, window_rect);

            let height = ui.available_height();
            let content_top_inset = if self.windows_chrome {
                10.0 + WINDOWS_TITLEBAR_HEIGHT
            } else {
                18.0 + (MACOS_TITLEBAR_INSET * 0.35)
            };
            ui.horizontal(|ui| {
                self.side_nav(ui, height);

                let available = ui.available_rect_before_wrap();
                let content_rect = egui::Rect::from_min_max(
                    egui::Pos2::new(available.left() + 12.0, available.top() + content_top_inset),
                    egui::Pos2::new(available.right() - 12.0, available.bottom() - 18.0),
                );
                let mut content = ui.new_child(
                    UiBuilder::new()
                        .max_rect(content_rect)
                        .layout(Layout::top_down(Align::LEFT)),
                );
                self.page_header(&mut content);
                content.add_space(14.0);
                if self.session_board_visible() {
                    self.session_board(&mut content);
                    content.add_space(12.0);
                }

                // Fade + slide the page in whenever it changes.
                let ctx = content.ctx().clone();
                if self.page != self.last_page {
                    self.last_page = self.page;
                    ctx.animate_value_with_time(Id::new("page-fade"), 0.0, 0.0);
                }
                let fade = ctx.animate_value_with_time(Id::new("page-fade"), 1.0, 0.2);

                let page_height = content.available_height().max(0.0);
                egui::ScrollArea::vertical()
                    .id_salt("page-scroll")
                    .auto_shrink([false, false])
                    .max_height(page_height)
                    .show(&mut content, |ui| {
                        ui.multiply_opacity(fade);
                        ui.add_space((1.0 - fade) * 8.0);
                        match self.page {
                            Page::Devices => self.devices_page(ui),
                            Page::Authorization => self.authorization_page(ui),
                            Page::Settings => self.settings_page(ui),
                        }
                    });
            });

            if self.windows_chrome {
                self.windows_titlebar(ui, window_rect);
            }
        });

        let ctx = ui.ctx().clone();
        // egui's animate_* calls request repaints while they run; the breathing
        // pending dot, the scan spinner and the notice lifecycle need explicit
        // repaints instead.
        if !self.pending_positions.is_empty()
            || self.notice.is_some()
            || self.scan.as_ref().is_some_and(|scan| scan.scanning)
        {
            ctx.request_repaint();
        }

        // The scan dialog can open the editor; rendering it first lets the
        // editor appear in the same frame instead of one frame late.
        self.scan_dialog(&ctx);
        self.editor_dialog(&ctx);
        self.delete_dialog(&ctx);
        self.notice(&ctx);
    }
}

fn parse_theme(value: &str) -> Option<egui::Theme> {
    match value {
        "dark" => Some(egui::Theme::Dark),
        "light" => Some(egui::Theme::Light),
        _ => None,
    }
}
