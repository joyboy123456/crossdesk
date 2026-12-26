use super::error::{EmulationError, WindowsEmulationCreationError};
use input_event::{
    BTN_BACK, BTN_FORWARD, BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, Event, KeyboardEvent, PointerEvent,
    scancode,
};

use async_trait::async_trait;
use std::ops::BitOrAssign;
use std::time::Duration;
use tokio::task::AbortHandle;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT_0, KEYEVENTF_EXTENDEDKEY, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SetCursorPos, XBUTTON1, XBUTTON2,
};

use super::{Emulation, EmulationHandle, Position};

const DEFAULT_REPEAT_DELAY: Duration = Duration::from_millis(500);
const DEFAULT_REPEAT_INTERVAL: Duration = Duration::from_millis(32);

pub(crate) struct WindowsEmulation {
    repeat_task: Option<AbortHandle>,
    remainder: (f64, f64),
    bounds: (i32, i32, i32, i32),
    last_metrics: std::time::Instant,
}

// The Windows capture hook reports physical pixels. Keep the metrics in
// those same units even if the two users have different UI scaling.
fn with_physical_pixels<T>(action: impl FnOnce() -> T) -> T {
    // The executor also runs other tasks. Never hold this context across await.
    let old = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE) };
    let result = action();
    if !old.0.is_null() {
        unsafe {
            SetThreadDpiAwarenessContext(old);
        }
    }
    result
}

fn desktop_bounds() -> (i32, i32, i32, i32) {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        (x, y, w, h)
    }
}

/// Physical pixel dimensions of the Windows virtual desktop.
pub fn desktop_size() -> (u32, u32) {
    let (_, _, w, h) = with_physical_pixels(desktop_bounds);
    (w.max(0) as u32, h.max(0) as u32)
}

fn pixels(delta: f64, remainder: &mut f64) -> i32 {
    if !delta.is_finite() {
        return 0;
    }
    let exact = delta + *remainder;
    let rounded = exact.round_ties_even();
    *remainder = exact - rounded;
    rounded as i32
}

fn absolute_axis(offset: i64, length: i32) -> i32 {
    // Address the center of the target pixel in the Win32 16-bit range.
    (((2 * offset + 1) * 32768) / i64::from(length)) as i32
}

impl WindowsEmulation {
    pub(crate) fn new() -> Result<Self, WindowsEmulationCreationError> {
        Ok(Self {
            repeat_task: None,
            remainder: (0.0, 0.0),
            bounds: with_physical_pixels(desktop_bounds),
            last_metrics: std::time::Instant::now(),
        })
    }

    fn move_pointer(&mut self, dx: f64, dy: f64) {
        let dx = pixels(dx, &mut self.remainder.0);
        let dy = pixels(dy, &mut self.remainder.1);
        if dx == 0 && dy == 0 {
            return;
        }
        let mut point = POINT::default();
        if unsafe { GetCursorPos(&mut point) }.is_err() {
            return;
        }
        if self.last_metrics.elapsed() >= Duration::from_millis(500) {
            self.bounds = desktop_bounds();
            self.last_metrics = std::time::Instant::now();
        }
        let (left, top, width, height) = self.bounds;
        if width <= 0 || height <= 0 {
            return;
        }
        let x = i64::from(point.x) - i64::from(left) + i64::from(dx);
        let y = i64::from(point.y) - i64::from(top) + i64::from(dy);
        // Absolute moves avoid applying Windows mouse acceleration twice.
        // At the outer edge the capture hook needs an out-of-bounds event
        // to hand control back, which absolute coordinates cannot express.
        let clipped_x = x.clamp(0, i64::from(width) - 1);
        let clipped_y = y.clamp(0, i64::from(height) - 1);
        send_mouse_input(MOUSEINPUT {
            dx: absolute_axis(clipped_x, width),
            dy: absolute_axis(clipped_y, height),
            dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
            ..Default::default()
        });
        if x != clipped_x || y != clipped_y {
            rel_mouse(
                (x - clipped_x).signum() as i32,
                (y - clipped_y).signum() as i32,
            );
        }
    }
}

#[async_trait]
impl Emulation for WindowsEmulation {
    async fn consume(&mut self, event: Event, _: EmulationHandle) -> Result<(), EmulationError> {
        match event {
            Event::Pointer(pointer_event) => match pointer_event {
                PointerEvent::Motion { time: _, dx, dy } => {
                    with_physical_pixels(|| self.move_pointer(dx, dy));
                }
                PointerEvent::Button {
                    time: _,
                    button,
                    state,
                } => mouse_button(button, state),
                PointerEvent::Axis {
                    time: _,
                    axis,
                    value,
                } => scroll(axis, value as i32),
                PointerEvent::AxisDiscrete120 { axis, value } => scroll(axis, value),
            },
            Event::Keyboard(keyboard_event) => match keyboard_event {
                KeyboardEvent::Key {
                    time: _,
                    key,
                    state,
                } => {
                    match state {
                        0 => self.kill_repeat_task(),
                        1 if scancode::Linux::try_from(key)
                            .is_ok_and(|code| scancode::held_modifier_mask(code) != 0) => {}
                        1 => self.spawn_repeat_task(key).await,
                        _ => {}
                    }
                    key_event(key, state)
                }
                KeyboardEvent::Modifiers { .. } => {}
            },
        }
        // FIXME
        Ok(())
    }

    async fn create(&mut self, _handle: EmulationHandle) {}

    async fn destroy(&mut self, _handle: EmulationHandle) {}

    async fn terminate(&mut self) {
        self.kill_repeat_task();
    }

    async fn enter(&mut self, _handle: EmulationHandle, pos: Position, ratio: f64) {
        self.remainder = (0.0, 0.0);
        with_physical_pixels(|| {
            self.bounds = desktop_bounds();
            let (left, top, width, height) = self.bounds;
            let (x, y) = point_on_edge((left, top, left + width, top + height), pos, ratio);

            /* the mapped point may fall on a stretch of the virtual-screen edge
             * where no display exists; clamp into the nearest monitor */
            let (x, y) = snap_to_nearest_monitor(x, y);
            if let Err(e) = unsafe { SetCursorPos(x, y) } {
                log::warn!("SetCursorPos({x}, {y}) failed: {e}");
            }
        });
    }
}

/// the point at `ratio` along the edge `pos` of the virtual screen bounding
/// box `(left, top, right, bottom)`, moved 1px inward from the edge
fn point_on_edge(bbox: (i32, i32, i32, i32), pos: Position, ratio: f64) -> (i32, i32) {
    let (left, top, right, bottom) = bbox;
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let along = |min: i32, max: i32| min + ((max - min) as f64 * ratio).round() as i32;
    match pos {
        Position::Left => (left + 1, along(top, bottom - 1)),
        Position::Right => (right - 2, along(top, bottom - 1)),
        Position::Top => (along(left, right - 1), top + 1),
        Position::Bottom => (along(left, right - 1), bottom - 2),
    }
}

fn snap_to_nearest_monitor(x: i32, y: i32) -> (i32, i32) {
    let monitor = unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        let r = info.rcMonitor;
        (x.clamp(r.left, r.right - 1), y.clamp(r.top, r.bottom - 1))
    } else {
        (x, y)
    }
}

impl WindowsEmulation {
    async fn spawn_repeat_task(&mut self, key: u32) {
        // there can only be one repeating key and it's
        // always the last to be pressed
        self.kill_repeat_task();
        let repeat_task = tokio::task::spawn_local(async move {
            tokio::time::sleep(DEFAULT_REPEAT_DELAY).await;
            loop {
                key_event(key, 1);
                tokio::time::sleep(DEFAULT_REPEAT_INTERVAL).await;
            }
        });
        self.repeat_task = Some(repeat_task.abort_handle());
    }
    fn kill_repeat_task(&mut self) {
        if let Some(task) = self.repeat_task.take() {
            task.abort();
        }
    }
}

fn send_input_safe(input: INPUT) {
    // A locked or elevated desktop may reject every attempt. Never block
    // the single-threaded service loop waiting for the desktop to change.
    for _ in 0..3 {
        if unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) } == 1 {
            return;
        }
        std::thread::yield_now();
    }
    log::debug!(
        "Windows rejected input: {}",
        std::io::Error::last_os_error()
    );
}

fn send_mouse_input(mi: MOUSEINPUT) {
    send_input_safe(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi },
    });
}

fn send_keyboard_input(ki: KEYBDINPUT) {
    send_input_safe(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki },
    });
}
fn rel_mouse(dx: i32, dy: i32) {
    let mi = MOUSEINPUT {
        dx,
        dy,
        mouseData: 0,
        dwFlags: MOUSEEVENTF_MOVE,
        time: 0,
        dwExtraInfo: 0,
    };
    send_mouse_input(mi);
}

fn mouse_button(button: u32, state: u32) {
    let dw_flags = match state {
        0 => match button {
            BTN_LEFT => MOUSEEVENTF_LEFTUP,
            BTN_RIGHT => MOUSEEVENTF_RIGHTUP,
            BTN_MIDDLE => MOUSEEVENTF_MIDDLEUP,
            BTN_BACK => MOUSEEVENTF_XUP,
            BTN_FORWARD => MOUSEEVENTF_XUP,
            _ => return,
        },
        1 => match button {
            BTN_LEFT => MOUSEEVENTF_LEFTDOWN,
            BTN_RIGHT => MOUSEEVENTF_RIGHTDOWN,
            BTN_MIDDLE => MOUSEEVENTF_MIDDLEDOWN,
            BTN_BACK => MOUSEEVENTF_XDOWN,
            BTN_FORWARD => MOUSEEVENTF_XDOWN,
            _ => return,
        },
        _ => return,
    };
    let mouse_data = match button {
        BTN_BACK => XBUTTON1 as u32,
        BTN_FORWARD => XBUTTON2 as u32,
        _ => 0,
    };
    let mi = MOUSEINPUT {
        dx: 0,
        dy: 0, // no movement
        mouseData: mouse_data,
        dwFlags: dw_flags,
        time: 0,
        dwExtraInfo: 0,
    };
    send_mouse_input(mi);
}

fn scroll(axis: u8, value: i32) {
    let event_type = match axis {
        0 => MOUSEEVENTF_WHEEL,
        1 => MOUSEEVENTF_HWHEEL,
        _ => return,
    };
    let mi = MOUSEINPUT {
        dx: 0,
        dy: 0,
        mouseData: -value as u32,
        dwFlags: event_type,
        time: 0,
        dwExtraInfo: 0,
    };
    send_mouse_input(mi);
}

fn key_event(key: u32, state: u8) {
    let scancode = match linux_keycode_to_windows_scancode(key) {
        Some(code) => code,
        None => return,
    };
    let extended = scancode > 0xff;
    let scancode = scancode & 0xff;
    let mut flags = KEYEVENTF_SCANCODE;
    if extended {
        flags.bitor_assign(KEYEVENTF_EXTENDEDKEY);
    }
    if state == 0 {
        flags.bitor_assign(KEYEVENTF_KEYUP);
    }
    let ki = KEYBDINPUT {
        wVk: Default::default(),
        wScan: scancode,
        dwFlags: flags,
        time: 0,
        dwExtraInfo: 0,
    };
    send_keyboard_input(ki);
}

fn linux_keycode_to_windows_scancode(linux_keycode: u32) -> Option<u16> {
    let linux_scancode = match scancode::Linux::try_from(linux_keycode) {
        Ok(s) => s,
        Err(_) => {
            log::warn!("unknown keycode: {linux_keycode}");
            return None;
        }
    };
    log::trace!("linux code: {linux_scancode:?}");
    let windows_scancode = match scancode::Windows::try_from(linux_scancode) {
        Ok(s) => s,
        Err(_) => {
            log::warn!("failed to translate linux code into windows scancode: {linux_scancode:?}");
            return None;
        }
    };
    log::trace!("windows code: {windows_scancode:?}");
    Some(windows_scancode as u16)
}

#[cfg(test)]
mod tests {
    use super::{Position, point_on_edge};

    const BBOX: (i32, i32, i32, i32) = (0, 0, 1920, 1080);

    #[test]
    fn fractional_moves_accumulate_without_drift() {
        let mut rest = 0.0;
        for scale in [2.0 / 3.0, -2.0 / 3.0, 0.5, -0.5] {
            let distance: i32 = (0..300).map(|_| super::pixels(scale, &mut rest)).sum();
            assert_eq!(distance, (300.0 * scale) as i32);
        }
        assert_eq!(super::pixels(f64::NAN, &mut rest), 0);
    }

    #[test]
    fn normalized_coordinates_address_the_expected_pixel() {
        for width in [1440, 2160, 2560, 3840, 7680] {
            for pixel in 0..i64::from(width) {
                let normalized = super::absolute_axis(pixel, width);
                assert_eq!(i64::from(normalized) * i64::from(width) / 65536, pixel);
            }
        }
    }

    #[test]
    fn point_on_edge_stays_inside_the_bbox() {
        for pos in [
            Position::Left,
            Position::Right,
            Position::Top,
            Position::Bottom,
        ] {
            for ratio in [0.0, 0.5, 1.0] {
                let (x, y) = point_on_edge(BBOX, pos, ratio);
                assert!((0..1920).contains(&x), "{pos:?} @ {ratio}: x = {x}");
                assert!((0..1080).contains(&y), "{pos:?} @ {ratio}: y = {y}");
            }
        }
    }

    #[test]
    fn ratio_maps_along_the_edge() {
        assert_eq!(point_on_edge(BBOX, Position::Left, 0.0), (1, 0));
        assert_eq!(point_on_edge(BBOX, Position::Right, 1.0), (1918, 1079));
        assert_eq!(point_on_edge(BBOX, Position::Bottom, 0.5), (960, 1078));
    }

    #[test]
    fn abnormal_ratio_falls_back_to_center() {
        assert_eq!(
            point_on_edge(BBOX, Position::Right, f64::NAN),
            point_on_edge(BBOX, Position::Right, 0.5)
        );
    }
}
