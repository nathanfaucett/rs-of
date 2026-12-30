use postcard::experimental::serialized_size;

use super::{
    Config, Error, Message, Rejection, SyncTransport,
    protocol::{LAST, MORE, WHOLE, decode_frame, decode_message, encode_message, whole_frame},
};

pub struct Exchange<'a, T> {
    pub transport: &'a mut T,
    pub config: Config,
}

impl<T: SyncTransport> Exchange<'_, T> {
    pub async fn send(&mut self, message: &Message) -> Result<(), Error<T::Error>> {
        let size = measure(message)?;
        self.charge(size.saturating_mul(2))?;
        let body = encode_message(message)?;
        let payload = self.config.max_frame_bytes.saturating_sub(1);
        if payload == 0 {
            return Err(Error::FrameTooLarge);
        }
        if body.len() <= payload {
            return self.send_frame(WHOLE, &body).await;
        }
        // With a fixed one-byte tag, every positive payload size makes progress.
        for (index, part) in body.chunks(payload).enumerate() {
            if (index + 1) * payload >= body.len() {
                return self.send_frame(LAST, part).await;
            }
            self.send_frame(MORE, part).await?;
            match self.receive_control().await? {
                Message::Staged => {}
                _ => return Err(Error::UnexpectedMessage),
            }
        }
        unreachable!("encoding a nonempty message produces a final frame");
    }

    pub async fn receive(&mut self) -> Result<Message, Error<T::Error>> {
        let mut staged = Vec::new();
        let mut wire = 0usize;
        loop {
            let frame = self.receive_frame().await?;
            wire = wire.saturating_add(frame.len());
            let (tag, part) = frame.split_first().ok_or(Error::InvalidFrame)?;
            if part.is_empty() {
                return Err(Error::InvalidFrame);
            }
            match *tag {
                WHOLE if staged.is_empty() => return self.decode_budgeted(part, wire),
                MORE | LAST if *tag == MORE || !staged.is_empty() => {
                    if *tag == MORE && frame.len() != self.config.max_frame_bytes {
                        return Err(Error::InvalidFrame);
                    }
                    let next = staged.len().saturating_add(part.len());
                    // Leave room for the decoded message alongside the contiguous staging buffer.
                    self.charge(wire.saturating_add(next))?;
                    if next > staged.capacity() {
                        let capacity = next
                            .max(staged.capacity().saturating_mul(2))
                            .min(self.config.max_session_bytes / 2);
                        staged.reserve_exact(capacity - staged.len());
                    }
                    staged.extend_from_slice(part);
                    if *tag == LAST {
                        return self.decode_budgeted(&staged, wire.max(staged.capacity()));
                    }
                    self.send_control(&Message::Staged).await?;
                }
                _ => return Err(Error::InvalidFrame),
            }
        }
    }

    pub const fn charge(&self, size: usize) -> Result<(), Error<T::Error>> {
        charge(self.config.max_session_bytes, size)
    }

    fn decode_budgeted(&self, data: &[u8], wire: usize) -> Result<Message, Error<T::Error>> {
        self.charge(wire)?;
        self.admit(decode_message(data)?, wire)
    }

    fn admit(&self, message: Message, wire: usize) -> Result<Message, Error<T::Error>> {
        self.charge(wire.saturating_add(decoded_bytes(&message)))?;
        match message {
            Message::Abort(reason) => Err(Error::Rejected(reason)),
            _ => Ok(message),
        }
    }

    pub async fn send_control(&mut self, message: &Message) -> Result<(), Error<T::Error>> {
        let frame = whole_frame(message, self.config)?;
        self.transport.send(frame).await.map_err(Error::Transport)
    }

    async fn receive_control(&mut self) -> Result<Message, Error<T::Error>> {
        let frame = self.receive_frame().await?;
        self.charge(frame.len())?;
        self.admit(decode_frame(&frame, self.config)?, frame.len())
    }

    async fn send_frame(&mut self, tag: u8, part: &[u8]) -> Result<(), Error<T::Error>> {
        if part.len() >= self.config.max_frame_bytes {
            return Err(Error::FrameTooLarge);
        }
        let mut frame = Vec::with_capacity(part.len() + 1);
        frame.push(tag);
        frame.extend_from_slice(part);
        self.transport.send(frame).await.map_err(Error::Transport)
    }

    async fn receive_frame(&mut self) -> Result<Vec<u8>, Error<T::Error>> {
        let frame = self.transport.receive().await.map_err(Error::Transport)?;
        if frame.len() > self.config.max_frame_bytes {
            return Err(Error::FrameTooLarge);
        }
        Ok(frame)
    }
}

pub const fn rejection<E>(error: &Error<E>) -> Option<Rejection> {
    let reason = match error {
        Error::Transport(_) | Error::Rejected(_) => return None,
        Error::PreApply(_) => Rejection::Access,
        Error::Interrupted => Rejection::Interrupted,
        Error::Capacity { .. } | Error::SessionTooLarge { .. } => Rejection::Capacity,
        Error::Codec(_) | Error::InvalidFrame | Error::UnexpectedMessage | Error::FrameTooLarge => {
            Rejection::Protocol
        }
        Error::Validation(_) | Error::BatchRejected(_) => Rejection::Validation,
        Error::Storage(_) => Rejection::Storage,
    };
    Some(reason)
}

pub const fn charge<E>(max: usize, size: usize) -> Result<(), Error<E>> {
    if size > max {
        return Err(Error::SessionTooLarge { size, max });
    }
    Ok(())
}

pub fn measure<E>(value: &impl serde::Serialize) -> Result<usize, Error<E>> {
    serialized_size(value).map_err(|error| Error::Codec(error.to_string()))
}

pub fn allocated<T>(items: &Vec<T>, nested: impl Fn(&T) -> usize) -> usize {
    items.iter().fold(
        items.capacity().saturating_mul(size_of::<T>()),
        |bytes, item| bytes.saturating_add(nested(item)),
    )
}

pub fn decoded_bytes(message: &Message) -> usize {
    match message {
        Message::Continue {
            point: Some(point), ..
        } => point.through.capacity(),
        Message::Keys { keys, .. } => allocated(keys, String::capacity),
        Message::Manifest { entries: items, .. } => allocated(items, |item| item.id.capacity()),
        Message::Heads(items) => allocated(items, |item| {
            item.id
                .capacity()
                .saturating_add(allocated(&item.heads, |_| 0))
        }),
        Message::Snapshots(items) => allocated(items, |item| {
            item.key
                .id
                .capacity()
                .saturating_add(item.payload.capacity())
        }),
        Message::Changes(items) => allocated(items, |item| {
            item.id
                .capacity()
                .saturating_add(allocated(&item.changes, |change| {
                    change
                        .payload
                        .capacity()
                        .saturating_add(allocated(&change.deps, |_| 0))
                }))
        }),
        _ => 0,
    }
}
