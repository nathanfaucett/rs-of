//! Full-duplex phases. A local receive failure is answered with an abort on the same stream, so
//! the frame being written must end first. Dropping the writer would cut it in two.

use alloc::{boxed::Box, vec::Vec};
use core::{
    future::{pending, poll_fn},
    pin::pin,
    sync::atomic::{AtomicBool, Ordering},
    task::Poll,
};

use platform::{BoxFuture, MaybeSend};

use crate::{SyncError, SyncSender};

/// Whether the peer still expects an abort frame that names this failure.
pub const fn answers_with_abort<E>(error: &SyncError<E>) -> bool {
    !matches!(
        error,
        SyncError::Transport(_) | SyncError::RemoteAbort(_) | SyncError::UnexpectedMessage
    )
}

#[derive(Default)]
pub struct FrameGate {
    closed: AtomicBool,
    writing: AtomicBool,
}

pub struct GatedSender<'a, E> {
    sender: &'a mut dyn SyncSender<E>,
    gate: &'a FrameGate,
}

impl<E: MaybeSend> SyncSender<E> for GatedSender<'_, E> {
    fn send_frame(&mut self, frame: Vec<u8>) -> BoxFuture<'_, Result<(), E>> {
        Box::pin(async move {
            if self.gate.closed.load(Ordering::Relaxed) {
                return pending().await;
            }
            self.gate.writing.store(true, Ordering::Relaxed);
            let sent = self.sender.send_frame(frame).await;
            self.gate.writing.store(false, Ordering::Relaxed);
            sent
        })
    }
}

impl FrameGate {
    pub const fn sender<'a, E>(&'a self, sender: &'a mut dyn SyncSender<E>) -> GatedSender<'a, E> {
        GatedSender { sender, gate: self }
    }

    /// `try_join` for a sender that writes through this gate. After a receive failure that
    /// needs an abort, the frame in flight is written out and no other one starts.
    pub async fn join<A, B, E>(
        &self,
        send: impl Future<Output = Result<A, SyncError<E>>>,
        receive: impl Future<Output = Result<B, SyncError<E>>>,
    ) -> Result<(A, B), SyncError<E>> {
        let mut send = pin!(send);
        let mut receive = pin!(receive);
        let mut outgoing = None;
        let mut incoming = None;
        let mut failed = None;
        poll_fn(|context| {
            if failed.is_none() && incoming.is_none() {
                match receive.as_mut().poll(context) {
                    Poll::Ready(Ok(value)) => incoming = Some(value),
                    Poll::Ready(Err(error)) if answers_with_abort(&error) => {
                        self.closed.store(true, Ordering::Relaxed);
                        failed = Some(error);
                    }
                    Poll::Ready(Err(error)) => return Poll::Ready(Err(error)),
                    Poll::Pending => {}
                }
            }
            if outgoing.is_none() {
                match send.as_mut().poll(context) {
                    Poll::Ready(Ok(value)) => outgoing = Some(value),
                    Poll::Ready(Err(error)) => {
                        return Poll::Ready(Err(failed.take().unwrap_or(error)));
                    }
                    Poll::Pending => {}
                }
            }
            if failed.is_some() && (outgoing.is_some() || !self.writing.load(Ordering::Relaxed)) {
                return Poll::Ready(Err(failed.take().expect("a receive failure")));
            }
            match (outgoing.take(), incoming.take()) {
                (Some(a), Some(b)) => Poll::Ready(Ok((a, b))),
                (a, b) => {
                    outgoing = a;
                    incoming = b;
                    Poll::Pending
                }
            }
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use alloc::{boxed::Box, string::String, vec, vec::Vec};
    use core::{future::poll_fn, task::Poll};

    use futures::executor::block_on;
    use platform::BoxFuture;

    use super::FrameGate;
    use crate::{SyncError, SyncSender};

    async fn yield_once() {
        let mut yielded = false;
        poll_fn(|context| {
            if yielded {
                return Poll::Ready(());
            }
            yielded = true;
            context.waker().wake_by_ref();
            Poll::Pending
        })
        .await;
    }

    /// Writes each frame in two halves, as a length-prefixed stream does.
    #[derive(Default)]
    struct SplitWriter(Vec<u8>);

    impl SyncSender<()> for SplitWriter {
        fn send_frame(&mut self, frame: Vec<u8>) -> BoxFuture<'_, Result<(), ()>> {
            Box::pin(async move {
                let (head, tail) = frame.split_at(frame.len() / 2);
                self.0.extend_from_slice(head);
                yield_once().await;
                yield_once().await;
                self.0.extend_from_slice(tail);
                Ok(())
            })
        }
    }

    #[test]
    fn a_receive_failure_lets_the_frame_in_flight_finish() {
        let mut writer = SplitWriter::default();
        let gate = FrameGate::default();
        let result: Result<((), ()), SyncError<()>> = block_on(async {
            let mut sender = gate.sender(&mut writer);
            let send = async {
                for frame in [vec![1; 4], vec![2; 4]] {
                    sender
                        .send_frame(frame)
                        .await
                        .map_err(SyncError::Transport)?;
                }
                Ok(())
            };
            let receive = async {
                yield_once().await;
                Err(SyncError::Protocol(String::from("bad frame")))
            };
            gate.join(send, receive).await
        });
        assert!(matches!(result, Err(SyncError::Protocol(_))));
        assert_eq!(writer.0, [1; 4]);
    }
}
