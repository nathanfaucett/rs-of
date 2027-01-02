use std::{io, pin::Pin, sync::Arc, time::Duration};

use futures::{Stream, StreamExt};
use tokio::{
    sync::{Mutex, mpsc},
    time::timeout,
};

use super::{
    api::{Done, Failure},
    proto::{FromNode, ToNode, from_node, to_node},
};
use crate::sync_limits::SESSION_TIMEOUT;

/// Frames that Storage may send before the Node consumes one.
pub(super) const WINDOW: usize = 4;
/// Messages that may wait in each direction: a window of frames, their credits and one check.
pub(super) const QUEUE: usize = 2 * WINDOW + 2;
/// Storage limits each check itself and closes the stream when it refuses. A slow answer is not
/// a refusal, so this is only the limit of the session.
const CHECK_TIMEOUT: Duration = SESSION_TIMEOUT;

pub(super) type Inbound = Pin<Box<dyn Stream<Item = io::Result<ToNode>> + Send>>;
type Outbound = Pin<Box<dyn Stream<Item = io::Result<FromNode>> + Send>>;

/// The Node's end of one session stream.
#[derive(Clone)]
pub(super) struct NodeWire {
    frames: Arc<Mutex<mpsc::Receiver<Vec<u8>>>>,
    checks: Arc<Mutex<(u64, mpsc::Receiver<u64>)>>,
    to_storage: mpsc::Sender<FromNode>,
}

fn closed() -> io::Error {
    io::Error::new(io::ErrorKind::UnexpectedEof, "session stream closed")
}

impl NodeWire {
    /// Splits the messages of Storage. The returned future ends with the stream.
    pub fn new(
        mut inbound: Inbound,
        to_storage: mpsc::Sender<FromNode>,
    ) -> (Self, impl Future<Output = ()> + Send) {
        let (frames, received) = mpsc::channel(WINDOW);
        let (allowed, answers) = mpsc::channel(QUEUE);
        let wire = Self {
            frames: Arc::new(Mutex::new(received)),
            checks: Arc::new(Mutex::new((0, answers))),
            to_storage,
        };
        let split = async move {
            let mut frames = Some(frames);
            while let Some(Ok(message)) = inbound.next().await {
                let accepted = match message.kind {
                    Some(to_node::Kind::Frame(frame)) => frames
                        .as_ref()
                        .is_some_and(|frames| frames.try_send(frame).is_ok()),
                    Some(to_node::Kind::End(())) => frames.take().is_some(),
                    Some(to_node::Kind::Allowed(check)) => allowed.try_send(check).is_ok(),
                    // A second `open`, or a message kind that this Node does not know.
                    _ => false,
                };
                if !accepted {
                    return;
                }
            }
        };
        (wire, split)
    }

    pub async fn message(&self, kind: from_node::Kind) -> io::Result<()> {
        self.to_storage
            .send(FromNode { kind: Some(kind) })
            .await
            .map_err(|_| closed())
    }

    pub async fn send(&self, frame: Vec<u8>) -> io::Result<()> {
        self.message(from_node::Kind::Frame(frame)).await
    }

    pub async fn receive(&self) -> io::Result<Vec<u8>> {
        let frame = self.frames.lock().await.recv().await.ok_or_else(closed)?;
        self.message(from_node::Kind::Next(())).await?;
        Ok(frame)
    }

    pub fn is_open(&self) -> bool {
        !self.to_storage.is_closed()
    }

    /// Waits until Storage confirms that the User still has access.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "one check waits for its answer at a time"
    )]
    pub async fn check(&self) -> io::Result<()> {
        let denied = || io::Error::new(io::ErrorKind::PermissionDenied, "access was withdrawn");
        let mut checks = self.checks.lock().await;
        checks.0 += 1;
        let number = checks.0;
        self.message(from_node::Kind::Check(number)).await?;
        timeout(CHECK_TIMEOUT, async {
            loop {
                match checks.1.recv().await {
                    Some(answer) if answer == number => return Ok(()),
                    // Answers a check that its session stopped waiting for.
                    Some(_) => {}
                    None => return Err(denied()),
                }
            }
        })
        .await
        .map_err(|_elapsed| denied())?
    }
}

/// Storage's end of one session stream. Dropping it withdraws the User's access.
pub struct Exchange {
    to_node: mpsc::Sender<ToNode>,
    from_node: Outbound,
    credits: usize,
}

#[derive(Debug)]
pub enum Event {
    /// The Node opened the Resource and waits for frames.
    Ready,
    /// The Node accepts another frame, so [`Exchange::can_send`] is true again.
    Credit,
    Frame(Vec<u8>),
    /// The Node waits for [`Exchange::allow`] with this number.
    Check(u64),
    Finished(Result<Done, Failure>),
}

/// Why a session ended without a result.
#[derive(Debug)]
pub enum Stopped<E> {
    /// Storage's own check refused the User.
    Refused(E),
    Failed(Failure),
}

impl Exchange {
    pub(super) const fn new(to_node: mpsc::Sender<ToNode>, from_node: Outbound) -> Self {
        Self {
            to_node,
            from_node,
            credits: 0,
        }
    }

    #[allow(
        clippy::needless_pass_by_ref_mut,
        reason = "a shared borrow would make the session futures not Send"
    )]
    async fn message(&mut self, kind: to_node::Kind) -> Result<(), Failure> {
        self.to_node
            .send(ToNode { kind: Some(kind) })
            .await
            .map_err(|_| Failure::Unavailable)
    }

    pub(super) async fn open(&mut self, open: Vec<u8>) -> Result<(), Failure> {
        self.message(to_node::Kind::Open(open)).await
    }

    /// The Node accepts one more frame now.
    #[must_use]
    pub const fn can_send(&self) -> bool {
        self.credits > 0
    }

    /// # Errors
    /// Returns `Malformed` without a credit and `Unavailable` if the stream closed.
    pub async fn send(&mut self, frame: Vec<u8>) -> Result<(), Failure> {
        self.credits = self.credits.checked_sub(1).ok_or(Failure::Malformed)?;
        self.message(to_node::Kind::Frame(frame)).await
    }

    /// Tells the Node that no more frames follow.
    ///
    /// # Errors
    /// Returns `Unavailable` if the stream closed.
    pub async fn end(&mut self) -> Result<(), Failure> {
        self.message(to_node::Kind::End(())).await
    }

    /// Answers an [`Event::Check`] after Storage checked the User's access again.
    ///
    /// # Errors
    /// Returns `Unavailable` if the stream closed.
    pub async fn allow(&mut self, check: u64) -> Result<(), Failure> {
        self.message(to_node::Kind::Allowed(check)).await
    }

    /// Waits for the next event. It is safe to cancel.
    pub async fn next(&mut self) -> Event {
        let message = match self.from_node.next().await {
            Some(Ok(FromNode { kind: Some(kind) })) => kind,
            Some(Err(error)) => {
                log::warn!("A Node session failed: {error}");
                return Event::Finished(Err(Failure::Unavailable));
            }
            _ => return Event::Finished(Err(Failure::Unavailable)),
        };
        match message {
            from_node::Kind::Ready(()) => {
                self.credits = WINDOW;
                Event::Ready
            }
            from_node::Kind::Frame(frame) => Event::Frame(frame),
            from_node::Kind::Next(()) => {
                self.credits += 1;
                Event::Credit
            }
            from_node::Kind::Check(check) => Event::Check(check),
            from_node::Kind::Done(done) => {
                Event::Finished(serde_json::from_slice(&done).map_err(|_| Failure::Unavailable))
            }
            from_node::Kind::Failed(failure) => Event::Finished(Err(serde_json::from_slice(
                &failure,
            )
            .unwrap_or(Failure::Unavailable))),
        }
    }

    async fn until<E, U>(
        &mut self,
        check: impl Fn() -> U,
        ready: bool,
    ) -> Result<Option<Done>, Stopped<E>>
    where
        U: Future<Output = Result<(), E>>,
    {
        loop {
            match self.next().await {
                Event::Ready if ready => return Ok(None),
                Event::Ready | Event::Credit => {}
                Event::Check(number) => {
                    check().await.map_err(Stopped::Refused)?;
                    self.allow(number).await.map_err(Stopped::Failed)?;
                }
                Event::Finished(result) => return result.map(Some).map_err(Stopped::Failed),
                Event::Frame(_) => return Err(Stopped::Failed(Failure::Malformed)),
            }
        }
    }

    /// Answers checks until the Node opened the Resource.
    ///
    /// # Errors
    /// Returns the refusal of `check` or the Node's failure.
    pub async fn ready<E, U>(&mut self, check: impl Fn() -> U) -> Result<(), Stopped<E>>
    where
        U: Future<Output = Result<(), E>>,
    {
        self.until(check, true).await.map(|_| ())
    }

    /// Runs a session that exchanges no frames.
    ///
    /// # Errors
    /// Returns the refusal of `check` or the Node's failure.
    pub async fn finish<E, U>(mut self, check: impl Fn() -> U) -> Result<Done, Stopped<E>>
    where
        U: Future<Output = Result<(), E>>,
    {
        self.until(check, false)
            .await?
            .ok_or(Stopped::Failed(Failure::Unavailable))
    }
}
