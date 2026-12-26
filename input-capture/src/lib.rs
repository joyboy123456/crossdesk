use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt::Display,
    mem::swap,
    task::{Poll, ready},
};

use async_trait::async_trait;
use futures::StreamExt;
use futures_core::Stream;

use input_event::{Event, KeyboardEvent, scancode};

pub use error::{CaptureCreationError, CaptureError, InputCaptureError};

pub mod error;

#[cfg(all(feature = "metrics", any(target_os = "macos", windows)))]
mod observability;

#[cfg(libei)]
mod libei;

#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "macos")]
mod macos_permissions;

#[cfg(layer_shell)]
mod layer_shell;

#[cfg(windows)]
mod windows;

#[cfg(x11)]
mod x11;

/// fallback input capture (does not produce events)
mod dummy;

pub type CaptureHandle = u64;

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum CaptureEvent {
    /// capture on this capture handle is now active; `ratio` is the position
    /// of the crossing point along the barrier edge, normalized against this
    /// host's desktop bounding box (top/left = 0.0), if the backend knows it
    Begin { ratio: Option<f64> },
    /// input event coming from capture handle
    Input(Event),
}

impl Display for CaptureEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CaptureEvent::Begin { .. } => write!(f, "begin capture"),
            CaptureEvent::Input(e) => write!(f, "{e}"),
        }
    }
}

#[derive(Debug, Clone, Copy, Eq, Hash, PartialEq)]
pub enum Position {
    Left,
    Right,
    Top,
    Bottom,
}

impl Position {
    pub fn opposite(&self) -> Self {
        match self {
            Position::Left => Self::Right,
            Position::Right => Self::Left,
            Position::Top => Self::Bottom,
            Position::Bottom => Self::Top,
        }
    }
}

impl Display for Position {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let pos = match self {
            Position::Left => "left",
            Position::Right => "right",
            Position::Top => "top",
            Position::Bottom => "bottom",
        };
        write!(f, "{pos}")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Backend {
    #[cfg(libei)]
    InputCapturePortal,
    #[cfg(layer_shell)]
    LayerShell,
    #[cfg(x11)]
    X11,
    #[cfg(windows)]
    Windows,
    #[cfg(target_os = "macos")]
    MacOs,
    Dummy,
}

impl Display for Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            #[cfg(libei)]
            Backend::InputCapturePortal => write!(f, "input-capture-portal"),
            #[cfg(layer_shell)]
            Backend::LayerShell => write!(f, "layer-shell"),
            #[cfg(x11)]
            Backend::X11 => write!(f, "X11"),
            #[cfg(windows)]
            Backend::Windows => write!(f, "windows"),
            #[cfg(target_os = "macos")]
            Backend::MacOs => write!(f, "MacOS"),
            Backend::Dummy => write!(f, "dummy"),
        }
    }
}

pub struct InputCapture {
    /// capture backend
    capture: Box<dyn Capture>,
    /// keys pressed by active capture
    pressed_keys: HashSet<scancode::Linux>,
    /// latest modifier snapshot supplied by the capture backend
    modifier_state: (u32, u32, u32, u32),
    /// map from position to ids
    position_map: HashMap<Position, Vec<CaptureHandle>>,
    /// map from id to position
    id_map: HashMap<CaptureHandle, Position>,
    /// pending events
    pending: VecDeque<(CaptureHandle, CaptureEvent)>,
}

impl InputCapture {
    /// create a new client with the given id
    pub async fn create(&mut self, id: CaptureHandle, pos: Position) -> Result<(), CaptureError> {
        assert!(!self.id_map.contains_key(&id));

        self.id_map.insert(id, pos);

        if let Some(v) = self.position_map.get_mut(&pos) {
            v.push(id);
            Ok(())
        } else {
            self.position_map.insert(pos, vec![id]);
            self.capture.create(pos).await
        }
    }

    /// destroy the client with the given id, if it exists
    pub async fn destroy(&mut self, id: CaptureHandle) -> Result<(), CaptureError> {
        let pos = self
            .id_map
            .remove(&id)
            .expect("no position for this handle");

        log::debug!("destroying capture {id} @ {pos}");
        let remaining = self.position_map.get_mut(&pos).expect("id vector");
        remaining.retain(|&i| i != id);

        log::debug!("remaining ids @ {pos}: {remaining:?}");
        if remaining.is_empty() {
            log::debug!("destroying capture @ {pos} - no remaining ids");
            self.position_map.remove(&pos);
            self.capture.destroy(pos).await?;
        }
        Ok(())
    }

    /// release mouse; `edge_ratio` is a hint for where along the released
    /// barrier edge the cursor should reappear (normalized, top/left = 0.0)
    pub async fn release(&mut self, edge_ratio: Option<f64>) -> Result<(), CaptureError> {
        self.pressed_keys.clear();
        self.modifier_state = (0, 0, 0, 0);
        self.capture.release(edge_ratio).await
    }

    /// Drain and return every key the capture has forwarded as
    /// down-but-not-up. The caller is expected to synthesize key-up
    /// events to the remote peer for each — otherwise the peer
    /// retains phantom-held keys after capture is released. The
    /// canonical case is the release-bind chord
    /// (Ctrl+Shift+Alt+Meta): the down events were sent while
    /// capture was active, but the matching up events arrive after
    /// the local tap has flipped to passthrough and never reach
    /// the peer.
    pub fn take_pressed_keys(&mut self) -> HashSet<scancode::Linux> {
        std::mem::take(&mut self.pressed_keys)
    }

    /// destroy the input capture
    pub async fn terminate(&mut self) -> Result<(), CaptureError> {
        self.capture.terminate().await
    }

    /// creates a new [`InputCapture`]
    pub async fn new(backend: Option<Backend>) -> Result<Self, CaptureCreationError> {
        let capture = create(backend).await?;
        Ok(Self {
            capture,
            id_map: Default::default(),
            pending: Default::default(),
            position_map: Default::default(),
            pressed_keys: HashSet::new(),
            modifier_state: (0, 0, 0, 0),
        })
    }

    /// check whether the given keys are pressed
    pub fn keys_pressed(&self, keys: &[scancode::Linux]) -> bool {
        keys.iter().all(|k| self.pressed_keys.contains(k))
    }

    /// Returns the latest `(depressed, latched, locked, group)` snapshot.
    ///
    /// Used by the capture service to send periodic modifier-sync heartbeats
    /// so a lost key-up event over UDP doesn't leave the peer with a stuck
    /// modifier (e.g. Control stuck down on macOS turns every click into a
    /// right-click).
    pub fn modifier_state(&self) -> (u32, u32, u32, u32) {
        // The Windows hook supplies physical keys but no Modifiers events.
        // Derive each heartbeat from both sides of each held modifier.
        #[cfg(windows)]
        {
            let mut snapshot = self.modifier_state;
            for &key in &self.pressed_keys {
                snapshot.0 |= scancode::held_modifier_mask(key);
            }
            snapshot
        }
        #[cfg(not(windows))]
        self.modifier_state
    }

    fn update_pressed_keys(&mut self, key: u32, state: u8) {
        if let Ok(scancode) = scancode::Linux::try_from(key) {
            log::debug!("key: {key}, state: {state}, scancode: {scancode:?}");
            match state {
                1 => self.pressed_keys.insert(scancode),
                _ => self.pressed_keys.remove(&scancode),
            };
        }
    }

    fn track_input_state(&mut self, event: CaptureEvent) {
        match event {
            CaptureEvent::Input(Event::Keyboard(KeyboardEvent::Key { key, state, .. })) => {
                self.update_pressed_keys(key, state);
            }
            CaptureEvent::Input(Event::Keyboard(KeyboardEvent::Modifiers {
                depressed,
                latched,
                locked,
                group,
            })) => {
                self.modifier_state = (depressed, latched, locked, group);
            }
            _ => {}
        }
    }
}

impl Stream for InputCapture {
    type Item = Result<(CaptureHandle, CaptureEvent), CaptureError>;

    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> Poll<Option<Self::Item>> {
        if let Some(e) = self.pending.pop_front() {
            return Poll::Ready(Some(Ok(e)));
        }

        // ready
        let event = ready!(self.capture.poll_next_unpin(cx));

        // stream closed
        let event = match event {
            Some(e) => e,
            None => return Poll::Ready(None),
        };

        // error occurred
        let (pos, event) = match event {
            Ok(e) => e,
            Err(e) => return Poll::Ready(Some(Err(e))),
        };

        let len = self
            .position_map
            .get(&pos)
            .map(|ids| ids.len())
            .unwrap_or(0);
        if len == 0 {
            // The backend returned Ready and may have more events buffered.
            // Yield, but ensure the next event can be polled without new input.
            cx.waker().wake_by_ref();
            return Poll::Pending;
        }

        // Track only events delivered to a client. Queued events from a
        // removed barrier must not change another session's key state.
        self.track_input_state(event);

        match len {
            1 => Poll::Ready(Some(Ok((
                self.position_map.get(&pos).expect("no id")[0],
                event,
            )))),
            _ => {
                let mut position_map = HashMap::new();
                swap(&mut self.position_map, &mut position_map);
                {
                    for &id in position_map.get(&pos).expect("position") {
                        self.pending.push_back((id, event));
                    }
                }
                swap(&mut self.position_map, &mut position_map);

                Poll::Ready(Some(Ok(self.pending.pop_front().expect("event"))))
            }
        }
    }
}

#[allow(clippy::double_must_use)]
#[async_trait(?Send)]
trait Capture: Stream<Item = Result<(Position, CaptureEvent), CaptureError>> + Unpin {
    /// create a new client with the given id
    async fn create(&mut self, pos: Position) -> Result<(), CaptureError>;

    /// destroy the client with the given id, if it exists
    async fn destroy(&mut self, pos: Position) -> Result<(), CaptureError>;

    /// release mouse; `edge_ratio` hints where along the released barrier
    /// edge the local cursor should reappear (normalized, top/left = 0.0)
    async fn release(&mut self, edge_ratio: Option<f64>) -> Result<(), CaptureError>;

    /// destroy the input capture
    async fn terminate(&mut self) -> Result<(), CaptureError>;
}

async fn create_backend(
    backend: Backend,
) -> Result<
    Box<dyn Capture<Item = Result<(Position, CaptureEvent), CaptureError>>>,
    CaptureCreationError,
> {
    match backend {
        #[cfg(libei)]
        Backend::InputCapturePortal => Ok(Box::new(libei::LibeiInputCapture::new().await?)),
        #[cfg(layer_shell)]
        Backend::LayerShell => Ok(Box::new(layer_shell::LayerShellInputCapture::new()?)),
        #[cfg(x11)]
        Backend::X11 => Ok(Box::new(x11::X11InputCapture::new()?)),
        #[cfg(windows)]
        Backend::Windows => Ok(Box::new(windows::WindowsInputCapture::new())),
        #[cfg(target_os = "macos")]
        Backend::MacOs => Ok(Box::new(macos::MacOSInputCapture::new().await?)),
        Backend::Dummy => Ok(Box::new(dummy::DummyInputCapture::new())),
    }
}

async fn create(
    backend: Option<Backend>,
) -> Result<
    Box<dyn Capture<Item = Result<(Position, CaptureEvent), CaptureError>>>,
    CaptureCreationError,
> {
    if let Some(backend) = backend {
        let b = create_backend(backend).await;
        if b.is_ok() {
            log::info!("using capture backend: {backend}");
        }
        return b;
    }

    for backend in [
        #[cfg(libei)]
        Backend::InputCapturePortal,
        #[cfg(layer_shell)]
        Backend::LayerShell,
        #[cfg(x11)]
        Backend::X11,
        #[cfg(windows)]
        Backend::Windows,
        #[cfg(target_os = "macos")]
        Backend::MacOs,
    ] {
        match create_backend(backend).await {
            Ok(b) => {
                log::info!("using capture backend: {backend}");
                return Ok(b);
            }
            Err(e) if e.cancelled_by_user() => return Err(e),
            Err(e) => log::warn!("{backend} input capture backend unavailable: {e}"),
        }
    }
    Err(CaptureCreationError::NoAvailableBackend)
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::task::{ArcWake, waker};
    use std::pin::Pin;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use std::task::Context;

    struct PollWake(AtomicBool);

    impl ArcWake for PollWake {
        fn wake_by_ref(arc_self: &Arc<Self>) {
            arc_self.0.store(true, Ordering::Relaxed);
        }
    }

    struct BufferedCapture(VecDeque<(Position, CaptureEvent)>);

    impl Stream for BufferedCapture {
        type Item = Result<(Position, CaptureEvent), CaptureError>;

        fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
            Poll::Ready(self.0.pop_front().map(Ok))
        }
    }

    #[async_trait(?Send)]
    impl Capture for BufferedCapture {
        async fn create(&mut self, _: Position) -> Result<(), CaptureError> {
            Ok(())
        }

        async fn destroy(&mut self, _: Position) -> Result<(), CaptureError> {
            Ok(())
        }

        async fn release(&mut self, _: Option<f64>) -> Result<(), CaptureError> {
            Ok(())
        }

        async fn terminate(&mut self) -> Result<(), CaptureError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn unmapped_ready_capture_schedules_another_poll() {
        let mut capture = InputCapture::new(Some(Backend::Dummy))
            .await
            .expect("dummy capture");
        capture.capture = Box::new(BufferedCapture(VecDeque::from([
            (
                Position::Left,
                CaptureEvent::Input(Event::Keyboard(KeyboardEvent::Key {
                    time: 0,
                    key: scancode::Linux::KeyLeftCtrl as u32,
                    state: 1,
                })),
            ),
            (Position::Right, CaptureEvent::Begin { ratio: None }),
        ])));
        capture.create(7, Position::Right).await.unwrap();
        let wake = Arc::new(PollWake(AtomicBool::new(false)));
        let waker = waker(Arc::clone(&wake));
        let mut cx = Context::from_waker(&waker);

        assert!(Pin::new(&mut capture).poll_next(&mut cx).is_pending());
        assert!(wake.0.load(Ordering::Relaxed));
        assert!(matches!(
            Pin::new(&mut capture).poll_next(&mut cx),
            Poll::Ready(Some(Ok((7, CaptureEvent::Begin { .. }))))
        ));
        assert!(capture.take_pressed_keys().is_empty());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn heartbeat_includes_held_modifiers_until_both_sides_release() {
        use scancode::Linux::*;
        let mut capture = InputCapture::new(Some(Backend::Dummy)).await.unwrap();
        for (code, state, expected) in [
            (KeyLeftCtrl, 1, 4),
            (KeyRightCtrl, 1, 4),
            (KeyLeftCtrl, 0, 4),
            (KeyLeftMeta, 1, 68),
            (KeyRightCtrl, 0, 64),
            (KeyLeftMeta, 0, 0),
        ] {
            capture.update_pressed_keys(code as u32, state);
            assert_eq!(capture.modifier_state().0, expected);
        }
    }

    #[tokio::test]
    async fn caps_lock_pulse_does_not_remain_pressed_and_locked_state_is_cached() {
        let mut capture = InputCapture::new(Some(Backend::Dummy))
            .await
            .expect("dummy capture");
        let key = scancode::Linux::KeyCapsLock as u32;

        capture.track_input_state(CaptureEvent::Input(Event::Keyboard(KeyboardEvent::Key {
            time: 0,
            key,
            state: 1,
        })));
        capture.track_input_state(CaptureEvent::Input(Event::Keyboard(KeyboardEvent::Key {
            time: 0,
            key,
            state: 0,
        })));
        capture.track_input_state(CaptureEvent::Input(Event::Keyboard(
            KeyboardEvent::Modifiers {
                depressed: 0,
                latched: 0,
                locked: 1 << 1,
                group: 0,
            },
        )));

        assert!(capture.take_pressed_keys().is_empty());
        assert_eq!(capture.modifier_state(), (0, 0, 1 << 1, 0));
    }
}
