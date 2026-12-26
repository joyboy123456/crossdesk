//! Capability bits advertised by connected peers.

use input_event::{Event, PointerEvent};
use lan_mouse_proto::ProtoEvent;
use std::{cell::RefCell, collections::HashMap, net::SocketAddr, rc::Rc};

/// Capability bits received in a peer's `Hello`, keyed by socket address.
///
/// Shared by the outgoing ([`crate::connect`]) and incoming ([`crate::listen`])
/// sides, which each track the peers of their own direction.
#[derive(Clone, Default)]
pub(crate) struct PeerCapabilities {
    capabilities: Rc<RefCell<HashMap<SocketAddr, u32>>>,
    scales: Rc<RefCell<HashMap<SocketAddr, (f64, f64)>>>,
}

impl PeerCapabilities {
    pub(crate) fn set(&self, addr: SocketAddr, capabilities: u32) {
        self.capabilities.borrow_mut().insert(addr, capabilities);
    }

    pub(crate) fn remove(&self, addr: SocketAddr) {
        self.capabilities.borrow_mut().remove(&addr);
        self.scales.borrow_mut().remove(&addr);
    }

    #[cfg(any(windows, test))]
    pub(crate) fn update_scale(&self, addr: SocketAddr, local: (u32, u32), remote: (u32, u32)) {
        let valid = |n| (1..=65536).contains(&n);
        if [local.0, local.1, remote.0, remote.1]
            .into_iter()
            .all(valid)
        {
            let scale = (
                f64::from(remote.0) / f64::from(local.0),
                f64::from(remote.1) / f64::from(local.1),
            );
            let mut scales = self.scales.borrow_mut();
            if scales.insert(addr, scale) != Some(scale) {
                log::info!("pointer scale for {addr}: {local:?} -> {remote:?}, {scale:?}");
            }
        } else {
            self.scales.borrow_mut().remove(&addr);
        }
    }

    pub(crate) fn scale_motion(&self, addr: SocketAddr, event: &mut ProtoEvent) {
        let (ProtoEvent::Input(input) | ProtoEvent::InputSession { event: input, .. }) = event
        else {
            return;
        };
        if let Event::Pointer(PointerEvent::Motion { dx, dy, .. }) = input {
            if let Some((sx, sy)) = self.scales.borrow().get(&addr) {
                *dx *= sx;
                *dy *= sy;
            }
        }
    }

    pub(crate) fn known(&self, addr: SocketAddr) -> bool {
        self.capabilities.borrow().contains_key(&addr)
    }

    /// whether the peer at `addr` advertised all bits of `capability`
    pub(crate) fn supports(&self, addr: SocketAddr, capability: u32) -> bool {
        self.capabilities
            .borrow()
            .get(&addr)
            .is_some_and(|advertised| advertised & capability == capability)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 1 << 0;
    const B: u32 = 1 << 1;

    fn addr(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    #[test]
    fn scaled_motion_tracks_each_desktop_and_resets_on_disconnect() {
        let peers = PeerCapabilities::default();
        let motion = |peer| {
            let mut event = ProtoEvent::InputSession {
                serial: 4,
                event: Event::Pointer(PointerEvent::Motion {
                    time: 0,
                    dx: 300.0,
                    dy: -150.0,
                }),
            };
            peers.scale_motion(peer, &mut event);
            let ProtoEvent::InputSession {
                serial: 4,
                event: Event::Pointer(PointerEvent::Motion { dx, dy, .. }),
            } = event
            else {
                panic!("motion changed type")
            };
            (dx, dy)
        };
        let desktop = (3840, 2160);
        peers.update_scale(addr(1), desktop, (2560, 1440));
        assert_eq!(motion(addr(1)), (200.0, -100.0));
        assert_eq!(motion(addr(2)), (300.0, -150.0));
        peers.update_scale(addr(1), desktop, (1920, 1440));
        assert_eq!(motion(addr(1)), (150.0, -100.0));
        peers.update_scale(addr(1), desktop, (0, 1440));
        assert_eq!(motion(addr(1)), (300.0, -150.0));
        peers.update_scale(addr(1), desktop, (2560, 1440));
        peers.remove(addr(1));
        assert_eq!(motion(addr(1)), (300.0, -150.0));
    }

    #[test]
    fn scaling_leaves_scroll_unchanged() {
        let peers = PeerCapabilities::default();
        peers.update_scale(addr(1), (3840, 2160), (2560, 1440));
        let scroll = Event::Pointer(PointerEvent::AxisDiscrete120 {
            axis: 0,
            value: 120,
        });
        let mut event = ProtoEvent::Input(scroll);
        peers.scale_motion(addr(1), &mut event);
        assert!(matches!(event, ProtoEvent::Input(e) if e == scroll));
    }

    #[test]
    fn unknown_peer_supports_nothing() {
        let capabilities = PeerCapabilities::default();
        assert!(!capabilities.known(addr(1)));
        assert!(!capabilities.supports(addr(1), A));
    }

    #[test]
    fn supports_reports_advertised_bits_only() {
        let capabilities = PeerCapabilities::default();
        capabilities.set(addr(1), A);
        assert!(capabilities.known(addr(1)));
        assert!(capabilities.supports(addr(1), A));
        assert!(!capabilities.supports(addr(1), B));
        assert!(!capabilities.supports(addr(1), A | B));
        assert!(!capabilities.supports(addr(2), A));
    }

    #[test]
    fn remove_forgets_the_peer() {
        let capabilities = PeerCapabilities::default();
        capabilities.set(addr(1), A);
        capabilities.remove(addr(1));
        assert!(!capabilities.supports(addr(1), A));
    }
}
