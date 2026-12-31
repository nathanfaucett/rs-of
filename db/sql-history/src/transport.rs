use alloc::vec::Vec;

use platform::{BoxFuture, MaybeSend};

type DuplexPair<'a, E> = (&'a mut dyn SyncSender<E>, &'a mut dyn SyncReceiver<E>);

/// Send half of a full-duplex transport.
pub trait SyncSender<E>: MaybeSend {
    fn send_frame(&mut self, frame: Vec<u8>) -> BoxFuture<'_, Result<(), E>>;
}

/// Receive half of a full-duplex transport.
pub trait SyncReceiver<E>: MaybeSend {
    fn receive_frame(&mut self) -> BoxFuture<'_, Result<Vec<u8>, E>>;
}

/// Ordered byte frames. Implementations must bound reads and queued frames
/// before buffering; session size checks happen after transport receipt.
pub trait SyncTransport {
    type Error;

    fn receive(&mut self) -> impl Future<Output = Result<Vec<u8>, Self::Error>> + MaybeSend;
    fn send(&mut self, frame: Vec<u8>)
    -> impl Future<Output = Result<(), Self::Error>> + MaybeSend;

    fn split_duplex(&mut self) -> Option<DuplexPair<'_, Self::Error>> {
        None
    }
}
