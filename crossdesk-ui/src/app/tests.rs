//! UI tests driving the real widget tree through egui_kittest.

use super::*;
use crate::app::dialogs::PendingPosition;
use crate::app::geometry::{
    SLOT_DROP_TOLERANCE, position_occupied, screen_content_rect, screen_handle_rect,
    screen_layout_geometry, screen_slot_at, screen_status_rect,
};
use eframe::egui::{Pos2, Rect, Theme, Vec2};
use egui::accesskit::Role;
use egui_kittest::{Harness, kittest::Queryable as _};
use lan_mouse_ipc::{ControlMode, ControlState, Position};
use std::time::{Duration, Instant};

fn app_harness() -> Harness<'static, CrossDeskApp> {
    Harness::builder()
        .with_size(Vec2::new(960.0, 680.0))
        .build_eframe(|cc| CrossDeskApp::for_test(cc))
}

fn add_active_screen(
    app: &mut CrossDeskApp,
    handle: ClientHandle,
    position: Position,
    name: &str,
    alive: bool,
) {
    app.state.apply(FrontendEvent::Created(
        handle,
        lan_mouse_ipc::ClientConfig {
            hostname: Some(name.into()),
            pos: position,
            ..Default::default()
        },
        lan_mouse_ipc::ClientState {
            active: true,
            alive,
            ..Default::default()
        },
    ));
}

fn drag_screen(
    harness: &mut Harness<'static, CrossDeskApp>,
    accessibility_label: &str,
    delta: Vec2,
) {
    let start = harness
        .get_by_role_and_label(Role::Button, accessibility_label)
        .rect()
        .center();
    let destination = start + delta;
    harness.drag_at(start);
    harness.step();
    harness.hover_at(destination);
    // Keep the pointer down long enough for the target highlight to become
    // non-zero. This covers the release frame while that animation decays.
    harness.run_steps(3);
    harness.event(egui::Event::PointerButton {
        pos: destination,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.step();
    harness.remove_cursor();
}

#[test]
fn chinese_tabs_expose_accessible_labels_and_switch_pages() {
    let mut harness = app_harness();
    harness.get_by_role_and_label(Role::Button, "授权").click();
    harness.step();
    harness.get_by_label("设备授权");

    harness.get_by_role_and_label(Role::Button, "设置").click();
    harness.step();
    harness.get_by_label("本机设置");

    harness.get_by_role_and_label(Role::Button, "设备").click();
    harness.step();
    harness.get_by_label("屏幕布局");
}

#[test]
fn theme_button_switches_between_dark_and_light() {
    let mut harness = Harness::builder()
        .with_size(Vec2::new(960.0, 680.0))
        .with_theme(Theme::Dark)
        .build_eframe(|cc| CrossDeskApp::for_test(cc));

    harness
        .get_by_role_and_label(Role::Button, "切换到亮色主题")
        .click();
    harness.run_steps(2);
    assert_eq!(harness.ctx.theme(), Theme::Light);
    assert_eq!(harness.state().selected_theme, Theme::Light);

    harness
        .get_by_role_and_label(Role::Button, "切换到暗色主题")
        .click();
    harness.run_steps(2);
    assert_eq!(harness.ctx.theme(), Theme::Dark);
    assert_eq!(harness.state().selected_theme, Theme::Dark);
}

#[test]
fn update_settings_can_be_toggled_without_contacting_the_daemon() {
    let mut harness = Harness::builder()
        .with_size(Vec2::new(960.0, 950.0))
        .build_eframe(|cc| CrossDeskApp::for_test(cc));
    harness.state_mut().page = Page::Settings;
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "检查更新");
    harness.get_by_label("当前版本 0.11.0");
    harness.get_by_label("自动检查更新").click();
    harness.step();
    assert!(harness.state().updates.automatic);
    assert!(harness.state().bridge.try_test_request().is_none());
}

#[test]
#[ignore = "requires GitHub access"]
fn manual_update_check_works_when_automatic_checks_are_off() {
    let mut harness = Harness::builder()
        .with_size(Vec2::new(960.0, 950.0))
        .build_eframe(|cc| CrossDeskApp::for_test(cc));
    harness.state_mut().page = Page::Settings;
    harness.run_steps(2);
    harness
        .get_by_role_and_label(Role::Button, "检查更新")
        .click();
    harness.step();
    assert!(harness.state().updates.checking());
    let deadline = Instant::now() + Duration::from_secs(16);
    while harness.state().updates.checking() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        harness.step();
    }
    assert!(matches!(
        harness.state().updates.status,
        "有新版本" | "未发现更新"
    ));
    assert!(!harness.state().updates.automatic);
}

#[test]
fn clipboard_checkbox_sends_persistent_setting_request() {
    let mut harness = app_harness();
    harness.state_mut().page = Page::Settings;
    harness.step();

    harness.get_by_label("同步文本剪贴板").click();
    harness.step();

    assert_eq!(
        harness.state().bridge.try_test_request(),
        Some(FrontendRequest::SetClipboardSync(false))
    );
    assert!(!harness.state().state.clipboard_enabled);
}

#[test]
fn control_mode_selector_sends_persistent_setting_request() {
    let mut harness = app_harness();
    harness.state_mut().page = Page::Settings;
    harness.step();

    for _ in 0..12 {
        harness.get_by_label("仅允许被控制").scroll_down();
    }
    harness.run_steps(2);
    harness.get_by_label("仅允许被控制").click();
    harness.step();

    assert_eq!(
        harness.state().bridge.try_test_request(),
        Some(FrontendRequest::SetControlMode(ControlMode::ReceiveOnly))
    );
    assert_eq!(harness.state().state.control_mode, ControlMode::ReceiveOnly);
    harness.get_by_label("双向自动");
    harness.get_by_label("高级");
}

#[test]
fn receiver_shows_its_controller_without_offering_reverse_controls() {
    let mut h = app_harness();
    let addr = "192.0.2.10:5555".parse().unwrap();
    let fingerprint = "aa:bb".to_string();
    h.state_mut()
        .apply_frontend_event(FrontendEvent::ControlMode(ControlMode::ReceiveOnly));
    h.state_mut()
        .apply_frontend_event(FrontendEvent::DeviceConnected {
            addr,
            fingerprint: fingerprint.clone(),
        });
    h.run_steps(2);
    h.get_by_label("本机是被控端");
    h.get_by_label("主控已连接");
    h.get_by_label("192.0.2.10");
    assert!(h.query_by_label("添加设备").is_none());
    assert!(h.query_by_label("扫描局域网").is_none());
    let ctx = h.ctx.clone();
    h.state_mut().open_scanner(&ctx);
    assert!(h.state().scan.is_none());
    h.state_mut().state.control_state = ControlState::ControlledBy { addr, fingerprint };
    h.run_steps(2);
    h.get_by_label("被控制中");
    h.get_by_role_and_label(Role::Button, "立即断开");
    h.state_mut().state.control_state = ControlState::ReadyToReceive;
    h.state_mut()
        .apply_frontend_event(FrontendEvent::IncomingDisconnected(addr));
    h.run_steps(2);
    h.get_by_label("等待主控端连接");
}

#[test]
fn controller_identifies_an_ip_only_peer() {
    let mut h = app_harness();
    h.state_mut().state.control_mode = ControlMode::SendOnly;
    add_active_screen(h.state_mut(), 2, Position::Right, "peer", true);
    let client = h.state_mut().state.clients.get_mut(&2).unwrap();
    client.config.hostname = None;
    client.config.fix_ips = vec!["192.0.2.11".parse().unwrap()];
    h.state_mut().state.control_state = ControlState::Controlling { handle: 2 };
    h.run_steps(2);
    h.get_by_label("本机是主控端");
    h.get_by_label("正在控制 192.0.2.11");
}

#[test]
fn controlled_by_banner_resolves_authorized_name_and_requests_disconnect() {
    let mut harness = app_harness();
    let addr = "192.168.1.42:4242".parse().expect("valid socket address");
    harness
        .state_mut()
        .state
        .authorized
        .insert("aa:bb".into(), "MacBook".into());
    harness.state_mut().state.control_state = ControlState::ControlledBy {
        addr,
        fingerprint: "aa:bb".into(),
    };
    harness.step();

    harness.get_by_label("正在被 MacBook 控制");
    harness.get_by_label("连接地址 192.168.1.42:4242");
    harness
        .get_by_role_and_label(Role::Button, "立即断开")
        .click();
    harness.step();

    assert_eq!(
        harness.state().bridge.try_test_request(),
        Some(FrontendRequest::DisconnectControl)
    );
}

#[test]
fn controlling_device_row_replaces_online_status() {
    let mut harness = app_harness();
    add_active_screen(harness.state_mut(), 3, Position::Right, "Mac-mini-M4", true);
    harness.state_mut().state.control_state = ControlState::Controlling { handle: 3 };
    harness.step();

    harness.get_by_label("正在控制 Mac-mini-M4");
    harness.get_by_label("受本机控制");
    assert!(harness.query_by_label("在线").is_none());
}

#[test]
fn incoming_session_marks_the_controlling_device_and_the_window_title() {
    let mut harness = app_harness();
    add_active_screen(harness.state_mut(), 4, Position::Left, "Surface", true);
    let addr: std::net::SocketAddr = "192.168.0.102:4242".parse().expect("valid address");
    if let Some(client) = harness.state_mut().state.clients.get_mut(&4) {
        client.state.active_addr = Some(addr);
    }
    harness.state_mut().state.control_state = ControlState::ControlledBy {
        addr,
        fingerprint: "ee:ff".into(),
    };
    harness.run_steps(2);

    // the peer is recognized by its address although it is not authorized
    harness.get_by_label("正在被 Surface 控制");
    harness.get_by_label("正在控制本机");
    assert!(harness.query_by_label("在线").is_none());
    let (session, _) = harness
        .state()
        .session_since
        .clone()
        .expect("session is tracked");
    assert_eq!(session.summary().as_deref(), Some("正在被 Surface 控制"));
}

#[test]
fn live_session_board_follows_to_other_pages() {
    let mut harness = app_harness();
    harness.state_mut().page = Page::Settings;
    harness.step();
    assert!(harness.query_by_label("已启用，等待鼠标滑入").is_none());

    add_active_screen(harness.state_mut(), 3, Position::Right, "Mac-mini-M4", true);
    harness.state_mut().state.control_state = ControlState::Controlling { handle: 3 };
    harness.step();
    harness.get_by_label("正在控制 Mac-mini-M4");
    harness.get_by_role_and_label(Role::Button, "立即断开");
}

#[test]
fn device_editor_selects_direction_and_sends_complete_create() {
    let mut harness = app_harness();
    harness
        .get_by_role_and_label(Role::Button, "添加设备")
        .click();
    // an egui Area is positioned with its previous frame's size, so a freshly
    // opened dialog needs one settle frame before position-based clicks
    harness.run_steps(2);
    // the scan dialog opens first; manual entry leads to the editor
    harness
        .get_by_role_and_label(Role::Button, "手动添加")
        .click();
    harness.step();

    harness
        .get_by_role_and_label(Role::TextInput, "主机名")
        .focus();
    harness.step();
    harness
        .get_by_role_and_label(Role::TextInput, "主机名")
        .type_text("mac-mini.local");
    harness.step();
    assert_eq!(
        harness
            .state()
            .editor
            .as_ref()
            .expect("editor remains open")
            .draft
            .hostname,
        "mac-mini.local"
    );
    harness.get_by_role_and_label(Role::Button, "左侧").click();
    harness.step();
    harness.get_by_role_and_label(Role::Button, "保存").click();
    harness.step();

    let request = harness
        .state()
        .bridge
        .try_test_request()
        .expect("device creation request");
    let FrontendRequest::CreateConfigured { config, active } = request else {
        panic!("expected CreateConfigured request");
    };
    assert_eq!(config.hostname.as_deref(), Some("mac-mini.local"));
    assert_eq!(config.port, lan_mouse_ipc::DEFAULT_PORT);
    assert_eq!(config.pos, Position::Left);
    assert!(active);
}

#[test]
fn scan_connects_in_one_click_without_replacing_an_active_screen() {
    let mut harness = app_harness();
    add_active_screen(harness.state_mut(), 7, Position::Right, "existing", true);
    harness
        .get_by_role_and_label(Role::Button, "添加设备")
        .click();
    // let the freshly opened dialog reach its final position (an egui Area is
    // positioned with its previous frame's size)
    harness.run_steps(2);
    harness.get_by_label("正在扫描局域网设备…");

    let scan = harness.state().scan.as_ref().expect("scan dialog is open");
    scan.inject(crate::scan::ScanEvent::Found(crate::scan::FoundDevice {
        hostname: "mac-mini".into(),
        addr: "192.168.1.42".parse().expect("valid address"),
        port: lan_mouse_ipc::DEFAULT_PORT,
    }));
    scan.inject(crate::scan::ScanEvent::Finished);
    harness.step();

    harness.get_by_label("mac-mini");
    harness.get_by_role_and_label(Role::Button, "连接").click();
    harness.step();

    assert!(harness.state().scan.is_none());
    assert!(harness.state().editor.is_none());
    let Some(FrontendRequest::CreateConfigured { config, active }) =
        harness.state().bridge.try_test_request()
    else {
        panic!("expected a connection request");
    };
    assert!(active);
    assert_eq!(config.pos, Position::Left);
    assert_eq!(config.hostname.as_deref(), Some("mac-mini"));
    assert_eq!(config.fix_ips[0].to_string(), "192.168.1.42");
}

#[test]
fn scan_distinguishes_a_namesake_and_connects_by_ip_only() {
    use crate::scan::{FoundDevice, ScanEvent};
    let mut harness = app_harness();
    harness.state_mut().local_hostname = "DeskPC".into();
    harness
        .get_by_role_and_label(Role::Button, "添加设备")
        .click();
    harness.run_steps(2);
    let scan = harness.state().scan.as_ref().unwrap();
    let local = "192.0.2.10".parse().unwrap();
    let remote = "192.0.2.11".parse().unwrap();
    scan.inject(ScanEvent::LocalAddresses(vec![local]));
    for (addr, hostname) in [(local, "deskpc"), (remote, "DeskPC")] {
        scan.inject(ScanEvent::Found(FoundDevice {
            hostname: hostname.into(),
            addr,
            port: lan_mouse_ipc::DEFAULT_PORT,
        }));
    }
    scan.inject(ScanEvent::Finished);
    harness.step();
    harness.get_by_label("本机");
    harness.get_by_role_and_label(Role::Button, "连接").click();
    harness.step();
    let Some(FrontendRequest::CreateConfigured {
        config,
        active: true,
    }) = harness.state().bridge.try_test_request()
    else {
        panic!("expected active client")
    };
    assert_eq!(config.pos, Position::Right);
    assert_eq!(config.hostname, None);
    assert_eq!(config.fix_ips, vec![remote]);
}

#[test]
fn scan_dialog_marks_known_and_local_devices_without_add_button() {
    let mut harness = app_harness();
    add_active_screen(harness.state_mut(), 5, Position::Right, "mac-mini", true);
    harness.state_mut().local_hostname = "this-pc".into();
    harness.state_mut().local_port = lan_mouse_ipc::DEFAULT_PORT.to_string();
    harness
        .get_by_role_and_label(Role::Button, "添加设备")
        .click();
    harness.step();

    let scan = harness.state().scan.as_ref().expect("scan dialog is open");
    let known = crate::scan::FoundDevice {
        hostname: "mac-mini".into(),
        addr: "192.168.1.42".parse().expect("valid address"),
        port: lan_mouse_ipc::DEFAULT_PORT,
    };
    let local = crate::scan::FoundDevice {
        hostname: "this-pc".into(),
        addr: "192.168.1.2".parse().expect("valid address"),
        port: lan_mouse_ipc::DEFAULT_PORT,
    };
    scan.inject(crate::scan::ScanEvent::Found(known));
    scan.inject(crate::scan::ScanEvent::Found(local));
    scan.inject(crate::scan::ScanEvent::Finished);
    harness.step();

    harness.get_by_label("已添加");
    harness.get_by_label("本机");
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "连接")
            .is_none(),
        "known and local devices must not offer an add button"
    );
}

#[test]
fn approval_sends_only_the_selected_fingerprint_immediately() {
    let mut harness = app_harness();
    harness.state_mut().page = Page::Authorization;
    harness
        .state_mut()
        .state
        .pending_authorizations
        .push("aa:bb:cc".into());
    harness.step();

    harness.get_by_role_and_label(Role::Button, "批准").click();
    harness.step();
    assert!(harness.state().state.pending_authorizations.is_empty());
    assert_eq!(
        harness.state().bridge.try_test_request(),
        Some(FrontendRequest::AuthorizeKey(
            "设备 aa:bb:cc".into(),
            "aa:bb:cc".into()
        ))
    );
}

#[test]
fn manual_authorization_keeps_the_custom_name() {
    let mut harness = app_harness();
    harness.state_mut().page = Page::Authorization;
    harness.state_mut().auth_fingerprint = "aa:bb:cc".into();
    harness.step();
    harness
        .get_by_role_and_label(Role::TextInput, "设备名称")
        .focus();
    harness.step();
    harness
        .get_by_role_and_label(Role::TextInput, "设备名称")
        .type_text("MacBook");
    harness.step();
    assert_eq!(harness.state().auth_description, "MacBook");
    harness
        .get_by_role_and_label(Role::Button, "授权设备")
        .click();
    harness.step();

    assert_eq!(
        harness.state().bridge.try_test_request(),
        Some(FrontendRequest::AuthorizeKey(
            "MacBook".into(),
            "aa:bb:cc".into()
        ))
    );
}

#[test]
fn primary_controls_fit_minimum_and_default_sizes_in_both_themes() {
    for theme in [Theme::Dark, Theme::Light] {
        for size in [Vec2::new(760.0, 560.0), Vec2::new(960.0, 680.0)] {
            let harness = Harness::builder()
                .with_size(size)
                .with_theme(theme)
                .build_eframe(|cc| CrossDeskApp::for_test(cc));
            for label in ["设备", "授权", "设置", "添加设备"] {
                let rect = harness.get_by_role_and_label(Role::Button, label).rect();
                assert!(
                    rect.min.x >= 0.0 && rect.min.y >= 0.0,
                    "{label} exceeds top/left"
                );
                assert!(
                    rect.max.x <= size.x && rect.max.y <= size.y,
                    "{label} exceeds {size:?}"
                );
            }
        }
    }
}

#[test]
fn long_pages_scroll_at_the_minimum_window_size() {
    let mut harness = Harness::builder()
        .with_size(Vec2::new(760.0, 560.0))
        .build_eframe(|cc| CrossDeskApp::for_test(cc));
    harness.state_mut().page = Page::Authorization;
    for index in 0..20 {
        harness.state_mut().state.authorized.insert(
            format!("fingerprint-{index:02}"),
            format!("设备 {index:02}"),
        );
    }
    harness.step();

    let last = harness.get_by_label("设备 19");
    assert!(last.rect().max.y > 560.0);
    // 100px per action; overshooting is fine, the scroll area clamps
    for _ in 0..30 {
        last.scroll_down();
    }
    harness.run_steps(2);

    let rect = harness.get_by_label("设备 19").rect();
    assert!(
        rect.min.y >= 0.0 && rect.max.y <= 560.0,
        "scrolled node remains outside viewport: {rect:?}"
    );
}

#[test]
fn screen_slots_stay_inside_responsive_layout_canvases() {
    for width in [500.0, 540.0, 760.0] {
        let canvas = Rect::from_min_size(Pos2::ZERO, Vec2::new(width, 300.0));
        let (_, slots) = screen_layout_geometry(canvas);

        for (_, slot) in slots {
            assert!(slot.min.x >= canvas.min.x - 0.01);
            assert!(slot.max.x <= canvas.max.x + 0.01);
            assert!(slot.min.y >= canvas.min.y && slot.max.y <= canvas.max.y);
        }
    }
}

#[test]
fn screen_slot_hit_testing_covers_directions_tolerance_and_empty_space() {
    let canvas = Rect::from_min_size(Pos2::ZERO, Vec2::new(760.0, 300.0));
    let (center, slots) = screen_layout_geometry(canvas);

    for (position, slot) in slots {
        assert_eq!(screen_slot_at(&slots, slot.center()), Some(position));
    }

    let left = slots
        .iter()
        .find_map(|(position, rect)| (*position == Position::Left).then_some(*rect))
        .expect("left slot");
    assert_eq!(
        screen_slot_at(
            &slots,
            Pos2::new(left.left() - SLOT_DROP_TOLERANCE + 1.0, left.center().y)
        ),
        Some(Position::Left)
    );
    assert_eq!(
        screen_slot_at(
            &slots,
            Pos2::new(left.left() - SLOT_DROP_TOLERANCE - 1.0, left.center().y)
        ),
        None
    );
    assert_eq!(screen_slot_at(&slots, center.center()), None);
}

#[test]
fn draggable_screen_nodes_fit_both_themes_and_supported_window_sizes() {
    for theme in [Theme::Dark, Theme::Light] {
        for size in [Vec2::new(760.0, 560.0), Vec2::new(960.0, 680.0)] {
            let mut harness = Harness::builder()
                .with_size(size)
                .with_theme(theme)
                .build_eframe(|cc| CrossDeskApp::for_test(cc));
            add_active_screen(harness.state_mut(), 3, Position::Right, "Mac-mini-M4", true);
            harness.step();

            let rect = harness
                .get_by_role_and_label(Role::Button, "拖动 Mac-mini-M4 调整屏幕方向")
                .rect();
            assert!(rect.min.x >= 0.0 && rect.min.y >= 0.0);
            assert!(rect.max.x <= size.x && rect.max.y <= size.y);

            let handle = screen_handle_rect(rect);
            let content = screen_content_rect(rect);
            let status = screen_status_rect(rect);
            assert!(!handle.intersects(content));
            assert!(!status.intersects(content));
            assert!(!handle.intersects(status));
        }
    }
}

#[test]
fn dragging_offline_screen_to_empty_slot_requests_position_update() {
    let mut harness = app_harness();
    add_active_screen(
        harness.state_mut(),
        3,
        Position::Right,
        "Mac-mini-M4",
        false,
    );
    harness.step();

    drag_screen(
        &mut harness,
        "拖动 Mac-mini-M4 调整屏幕方向",
        Vec2::new(-406.0, 0.0),
    );

    assert_eq!(
        harness.state().bridge.try_test_request(),
        Some(FrontendRequest::UpdatePosition(3, Position::Left))
    );
    assert_eq!(
        harness
            .state()
            .pending_positions
            .get(&3)
            .map(|pending| pending.target),
        Some(Position::Left)
    );
    assert!(harness.state().bridge.try_test_request().is_none());
}

#[test]
fn occupied_invalid_and_current_slot_drops_do_not_send_updates() {
    let mut occupied = app_harness();
    add_active_screen(
        occupied.state_mut(),
        3,
        Position::Right,
        "Mac-mini-M4",
        true,
    );
    add_active_screen(occupied.state_mut(), 4, Position::Left, "Windows-PC", true);
    occupied.step();
    drag_screen(
        &mut occupied,
        "拖动 Mac-mini-M4 调整屏幕方向",
        Vec2::new(-406.0, 0.0),
    );
    assert!(occupied.state().bridge.try_test_request().is_none());
    assert_eq!(
        occupied
            .state()
            .notice
            .as_ref()
            .map(|notice| notice.text.as_str()),
        Some("左侧已有启用设备")
    );

    let mut invalid = app_harness();
    add_active_screen(invalid.state_mut(), 3, Position::Right, "Mac-mini-M4", true);
    invalid.step();
    drag_screen(
        &mut invalid,
        "拖动 Mac-mini-M4 调整屏幕方向",
        Vec2::new(30.0, 0.0),
    );
    drag_screen(
        &mut invalid,
        "拖动 Mac-mini-M4 调整屏幕方向",
        Vec2::new(0.0, 240.0),
    );
    assert!(invalid.state().bridge.try_test_request().is_none());
    assert!(invalid.state().pending_positions.is_empty());
}

#[test]
fn disconnected_and_pending_screen_nodes_cannot_be_dragged() {
    let mut disconnected = app_harness();
    disconnected.state_mut().connected = false;
    add_active_screen(
        disconnected.state_mut(),
        3,
        Position::Right,
        "Mac-mini-M4",
        true,
    );
    disconnected.step();
    drag_screen(
        &mut disconnected,
        "拖动 Mac-mini-M4 调整屏幕方向",
        Vec2::new(-406.0, 0.0),
    );
    assert!(disconnected.state().bridge.try_test_request().is_none());

    let mut pending = app_harness();
    add_active_screen(pending.state_mut(), 3, Position::Right, "Mac-mini-M4", true);
    pending.state_mut().pending_positions.insert(
        3,
        PendingPosition {
            target: Position::Right,
            started: Instant::now(),
        },
    );
    pending.step();
    drag_screen(
        &mut pending,
        "拖动 Mac-mini-M4 调整屏幕方向",
        Vec2::new(-406.0, 0.0),
    );
    assert!(pending.state().bridge.try_test_request().is_none());
    assert_eq!(
        pending.state().pending_positions[&3].target,
        Position::Right
    );
}

#[test]
fn pending_directions_reserve_their_target_slot() {
    let mut state = UiState::new();
    state.apply(FrontendEvent::Created(
        3,
        lan_mouse_ipc::ClientConfig {
            pos: Position::Right,
            ..Default::default()
        },
        lan_mouse_ipc::ClientState {
            active: true,
            ..Default::default()
        },
    ));
    let pending = HashMap::from([(
        3,
        PendingPosition {
            target: Position::Left,
            started: Instant::now(),
        },
    )]);

    assert!(position_occupied(&state, &pending, Position::Left, None));
    assert!(position_occupied(&state, &pending, Position::Right, None));
    assert!(!position_occupied(
        &state,
        &pending,
        Position::Left,
        Some(3)
    ));
    assert!(position_occupied(&state, &pending, Position::Left, Some(8)));
}

#[test]
fn disconnected_ui_rejects_commands_immediately() {
    let mut harness = app_harness();
    let app = harness.state_mut();
    app.connected = false;

    assert!(!app.send(FrontendRequest::UpdatePosition(3, Position::Left)));
    assert!(app.bridge.try_test_request().is_none());
    assert_eq!(
        app.notice.as_ref().map(|notice| notice.text.as_str()),
        Some("后台服务尚未连接，请稍后重试")
    );
}

#[test]
fn pending_direction_is_confirmed_by_state_event() {
    let mut harness = app_harness();
    let app = harness.state_mut();
    app.pending_positions.insert(
        3,
        PendingPosition {
            target: Position::Left,
            started: Instant::now(),
        },
    );
    app.apply_frontend_event(FrontendEvent::State(
        3,
        lan_mouse_ipc::ClientConfig {
            hostname: Some("mac".into()),
            pos: Position::Left,
            ..Default::default()
        },
        lan_mouse_ipc::ClientState {
            active: true,
            ..Default::default()
        },
    ));

    assert!(!app.pending_positions.contains_key(&3));
    assert_eq!(app.state.clients[&3].config.pos, Position::Left);
}

#[test]
fn disconnect_and_timeout_roll_back_pending_directions() {
    let mut harness = app_harness();
    let app = harness.state_mut();
    app.connected = true;
    app.pending_positions.insert(
        3,
        PendingPosition {
            target: Position::Left,
            started: Instant::now(),
        },
    );
    app.bridge
        .inject_test_event(BridgeEvent::Disconnected("test disconnect".into()));
    app.drain_bridge();
    assert!(!app.connected);
    assert!(app.pending_positions.is_empty());

    app.pending_positions.insert(
        4,
        PendingPosition {
            target: Position::Top,
            started: Instant::now() - Duration::from_secs(4),
        },
    );
    app.drain_bridge();
    assert!(app.pending_positions.is_empty());
    assert_eq!(app.bridge.try_test_request(), Some(FrontendRequest::Sync));
}

/// Renders every page to `target/ui-preview/*.png` for visual review.
/// Run with `cargo test -p crossdesk-ui ui_preview -- --ignored`.
#[test]
#[ignore = "writes preview images; needs a wgpu adapter"]
fn ui_preview() {
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/ui-preview");
    std::fs::create_dir_all(&out).expect("preview dir");
    for (theme, suffix) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        for (page, name) in [
            (Page::Devices, "devices"),
            (Page::Authorization, "authorization"),
            (Page::Settings, "settings"),
        ] {
            let mut harness = Harness::builder()
                .with_size(Vec2::new(1040.0, 720.0))
                .with_theme(theme)
                .build_eframe(|cc| CrossDeskApp::for_test(cc));
            let app = harness.state_mut();
            app.page = page;
            add_active_screen(app, 1, Position::Right, "Mac-mini-M4", true);
            add_active_screen(app, 2, Position::Left, "Surface-Laptop", false);
            app.state
                .authorized
                .insert("aa:bb:cc:dd:ee:ff:00:11:22:33".into(), "Mac-mini-M4".into());
            app.state
                .authorized
                .insert("12:34:56:78:9a:bc:de:f0".into(), "Surface-Laptop".into());
            app.state.control_state = ControlState::Controlling { handle: 1 };
            harness.run_steps(8);
            let image = harness.render().expect("render");
            image
                .save(out.join(format!("{name}-{suffix}.png")))
                .expect("save png");

            if page == Page::Devices {
                let addr: std::net::SocketAddr =
                    "192.168.0.102:4242".parse().expect("valid address");
                let app = harness.state_mut();
                if let Some(client) = app.state.clients.get_mut(&2) {
                    client.state.active_addr = Some(addr);
                    client.state.alive = true;
                }
                app.state.control_state = ControlState::ControlledBy {
                    addr,
                    fingerprint: "12:34:56:78:9a:bc:de:f0".into(),
                };
                harness.run_steps(8);
                harness
                    .render()
                    .expect("render")
                    .save(out.join(format!("{name}-incoming-{suffix}.png")))
                    .expect("save png");
            }
        }
    }
}

/// Dialogs, the empty state and the minimum window size, for visual review.
/// Run with `cargo test -p crossdesk-ui ui_preview -- --ignored`.
#[test]
#[ignore = "writes preview images; needs a wgpu adapter"]
fn ui_preview_states() {
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/ui-preview");
    std::fs::create_dir_all(&out).expect("preview dir");
    let save = |harness: &mut Harness<'static, CrossDeskApp>, name: &str| {
        harness.run_steps(8);
        harness
            .render()
            .expect("render")
            .save(out.join(format!("{name}.png")))
            .expect("save png");
    };
    for (theme, suffix) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let build = |size: Vec2| {
            Harness::builder()
                .with_size(size)
                .with_theme(theme)
                .build_eframe(|cc| CrossDeskApp::for_test(cc))
        };

        let mut harness = build(Vec2::new(760.0, 560.0));
        save(&mut harness, &format!("empty-min-{suffix}"));

        let mut harness = build(Vec2::new(1040.0, 720.0));
        let ctx = harness.ctx.clone();
        harness.state_mut().open_scanner(&ctx);
        harness.step();
        let scan = harness.state().scan.as_ref().expect("scan dialog is open");
        for (name, addr) in [("mac-mini", "192.168.0.101"), ("XinMan", "192.168.0.102")] {
            scan.inject(crate::scan::ScanEvent::Found(crate::scan::FoundDevice {
                hostname: name.into(),
                addr: addr.parse().expect("valid address"),
                port: lan_mouse_ipc::DEFAULT_PORT,
            }));
        }
        harness.state_mut().local_hostname = "XinMan".into();
        save(&mut harness, &format!("scan-{suffix}"));

        let mut harness = build(Vec2::new(1040.0, 720.0));
        add_active_screen(harness.state_mut(), 1, Position::Right, "Mac-mini-M4", true);
        harness.state_mut().editor = Some(Editor {
            handle: None,
            draft: crate::model::DeviceDraft {
                hostname: "mac-mini.local".into(),
                ips: "192.168.0.101".into(),
                port: "4242".into(),
                ..Default::default()
            },
            error: None,
        });
        save(&mut harness, &format!("editor-{suffix}"));

        let mut harness = build(Vec2::new(1040.0, 720.0));
        add_active_screen(harness.state_mut(), 1, Position::Right, "Mac-mini-M4", true);
        harness.state_mut().delete_confirmation = Some(1);
        save(&mut harness, &format!("delete-{suffix}"));
    }
}

#[test]
fn keyboard_shortcuts_navigate_pages_and_close_modals() {
    let mut harness = app_harness();

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num2);
    harness.step();
    assert_eq!(harness.state().page, Page::Authorization);

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    harness.step();
    assert_eq!(harness.state().page, Page::Settings);

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Num1);
    harness.step();
    assert_eq!(harness.state().page, Page::Devices);

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::N);
    harness.step();
    assert!(harness.state().scan.is_some());

    harness.key_press(egui::Key::Escape);
    harness.step();
    assert!(harness.state().scan.is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_permission_banner_guides_user_to_settings() {
    let mut harness = app_harness();
    harness.state_mut().macos_permissions.accessibility = false;
    harness.state_mut().last_macos_permission_poll = Instant::now();
    harness.step();

    assert_eq!(harness.state().macos_settings_badge(), Some((1, true)));
    harness.get_by_label("辅助功能");
    harness.get_by_label("前往设置").click();
    harness.state_mut().last_macos_permission_poll = Instant::now();
    harness.step();

    assert_eq!(harness.state().page, Page::Settings);
}

#[test]
fn windows_titlebar_caption_buttons_clear_header_controls_and_close() {
    for size in [Vec2::new(760.0, 560.0), Vec2::new(960.0, 680.0)] {
        let mut harness = Harness::builder().with_size(size).build_eframe(|cc| {
            let mut app = CrossDeskApp::for_test(cc);
            app.windows_chrome = true;
            app
        });
        harness.step();

        let min_rect = harness.get_by_role_and_label(Role::Button, "最小化").rect();
        let max_rect = harness.get_by_role_and_label(Role::Button, "最大化").rect();
        let close_rect = harness.get_by_role_and_label(Role::Button, "关闭").rect();
        let add_rect = harness
            .get_by_role_and_label(Role::Button, "添加设备")
            .rect();

        assert!(min_rect.right() <= max_rect.left() + 0.5);
        assert!(max_rect.right() <= close_rect.left() + 0.5);
        assert!(
            close_rect.bottom() <= add_rect.top(),
            "caption bar must not overlap page header actions: caption={close_rect:?}, add={add_rect:?}"
        );

        harness.get_by_role_and_label(Role::Button, "关闭").click();
        harness.step();
        assert!(harness.state().quit_requested);
    }
}

/// Visual preview of the redesigned Windows frameless chrome in both themes.
/// Run with `cargo test -p crossdesk-ui ui_preview_windows -- --ignored`.
#[test]
#[ignore = "writes preview images; needs a wgpu adapter"]
fn ui_preview_windows() {
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/ui-preview-win");
    std::fs::create_dir_all(&out).expect("preview dir");
    for (theme, suffix) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        for (page, name) in [
            (Page::Devices, "win-devices"),
            (Page::Settings, "win-settings"),
        ] {
            let mut harness = Harness::builder()
                .with_size(Vec2::new(1040.0, 720.0))
                .with_theme(theme)
                .build_eframe(|cc| {
                    let mut app = CrossDeskApp::for_test(cc);
                    app.windows_chrome = true;
                    app
                });
            let app = harness.state_mut();
            app.page = page;
            app.local_hostname = "DESKTOP-WIN11".into();
            add_active_screen(app, 1, Position::Right, "Mac-mini-M4", true);
            add_active_screen(app, 2, Position::Left, "MacBook-Pro", false);
            app.state.control_state = ControlState::Controlling { handle: 1 };
            harness.run_steps(8);
            harness
                .render()
                .expect("render")
                .save(out.join(format!("{name}-{suffix}.png")))
                .expect("save png");
        }
    }
}
