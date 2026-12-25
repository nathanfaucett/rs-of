use std::io;

use redis_protocol::resp2::{
    decode::decode,
    encode::encode,
    types::{OwnedFrame as Frame, Resp2Frame},
};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const MAX_VALUE: usize = 64 * 1024;
pub const MAX_KEY: usize = 1024;
const MAX_FRAME: usize = 68 * 1024;
const MAX_ARGS: usize = 16;
const MAX_HEADER: u64 = 12;

pub async fn read(reader: &mut (impl AsyncBufRead + Unpin)) -> io::Result<Option<Vec<Vec<u8>>>> {
    let mut wire = Vec::new();
    let Some(count) = header(reader, &mut wire, b'*').await? else {
        return Ok(None);
    };
    if !(1..=MAX_ARGS).contains(&count) {
        return Err(invalid_frame());
    }
    for _ in 0..count {
        let length = header(reader, &mut wire, b'$')
            .await?
            .ok_or_else(invalid_frame)?;
        if length > MAX_VALUE || wire.len() + length + 2 > MAX_FRAME {
            return Err(invalid_frame());
        }
        let start = wire.len();
        wire.resize(start + length + 2, 0);
        reader.read_exact(&mut wire[start..]).await?;
        if !wire.ends_with(b"\r\n") {
            return Err(invalid_frame());
        }
    }
    let Some((Frame::Array(fields), consumed)) =
        decode(&wire).map_err(|_malformed| invalid_frame())?
    else {
        return Err(invalid_frame());
    };
    if consumed != wire.len() {
        return Err(invalid_frame());
    }
    fields
        .into_iter()
        .map(|field| match field {
            Frame::BulkString(bytes) => Ok(bytes),
            _ => Err(invalid_frame()),
        })
        .collect::<io::Result<Vec<_>>>()
        .map(Some)
}

async fn header(
    reader: &mut (impl AsyncBufRead + Unpin),
    wire: &mut Vec<u8>,
    tag: u8,
) -> io::Result<Option<usize>> {
    let start = wire.len();
    if reader.take(MAX_HEADER).read_until(b'\n', wire).await? == 0 {
        return Ok(None);
    }
    let digits = wire[start..]
        .strip_prefix(&[tag])
        .and_then(|line| line.strip_suffix(b"\r\n"))
        .filter(|digits| digits.iter().all(u8::is_ascii_digit))
        .ok_or_else(invalid_frame)?;
    str::from_utf8(digits)
        .ok()
        .and_then(|digits| digits.parse().ok())
        .map(Some)
        .ok_or_else(invalid_frame)
}

fn invalid_frame() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid or oversized RESP2 request",
    )
}

pub async fn write(writer: &mut (impl AsyncWrite + Unpin), frame: Frame) -> io::Result<()> {
    let mut wire = vec![0; frame.encode_len(false)];
    let size = encode(&mut wire, &frame, false).map_err(io::Error::other)?;
    writer.write_all(&wire[..size]).await
}
