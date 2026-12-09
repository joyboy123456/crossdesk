use async_trait::async_trait;
use core::task::{Context, Poll};
use event_thread::EventThread;
use futures::Stream;
use std::future::Future;
use std::pin::Pin;

use std::task::ready;
use tokio::sync::mpsc::{Receiver, channel};
use tokio::sync::oneshot;

use super::{Capture, CaptureError, CaptureEvent, Position};

mod display_util;
mod event_thread;

const EVENT_CHANNEL_CAPACITY: usize = 256;

pub struct WindowsInputCapture {
    event_rx: Receiver<(Position, CaptureEvent)>,
    fault_rx: Option<oneshot::Receiver<CaptureError>>,
    event_thread: EventThread,
}

#[async_trait(?Send)]
impl Capture for WindowsInputCapture {
    async fn create(&mut self, pos: Position) -> Result<(), CaptureError> {
        self.event_thread.create(pos);
        Ok(())
    }

    async fn destroy(&mut self, pos: Position) -> Result<(), CaptureError> {
        self.event_thread.destroy(pos);
        Ok(())
    }

    async fn release(&mut self, edge_ratio: Option<f64>) -> Result<(), CaptureError> {
        self.event_thread.release_capture(edge_ratio);
        Ok(())
    }

    async fn terminate(&mut self) -> Result<(), CaptureError> {
        Ok(())
    }
}

impl WindowsInputCapture {
    pub(crate) fn new() -> Self {
        let (event_tx, event_rx) = channel(EVENT_CHANNEL_CAPACITY);
        let (fault_tx, fault_rx) = oneshot::channel();
        let event_thread = EventThread::new(event_tx, fault_tx);
        Self {
            event_thread,
            event_rx,
            fault_rx: Some(fault_rx),
        }
    }
}

impl Stream for WindowsInputCapture {
    type Item = Result<(Position, CaptureEvent), CaptureError>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        // Discard captured events queued before the hook released local input.
        let Some(fault_rx) = &mut self.fault_rx else {
            return Poll::Ready(None);
        };
        if let Poll::Ready(fault) = Pin::new(fault_rx).poll(cx) {
            self.fault_rx = None;
            return Poll::Ready(fault.ok().map(Err));
        }
        match ready!(self.event_rx.poll_recv(cx)) {
            None => Poll::Ready(None),
            Some(e) => {
                #[cfg(feature = "metrics")]
                crate::observability::record_dequeued("windows_capture", self.event_rx.len());
                Poll::Ready(Some(Ok(e)))
            }
        }
    }
}
