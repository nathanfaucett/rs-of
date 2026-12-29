use kv_store::{MAX_CHANGE_BYTES, MAX_HISTORY_BYTES};

use super::Error;

// Automerge's public save_after output is a sequence of uncompressed Change chunks.
// Check that shape before passing peer bytes to Automerge's loader.
const CHANGE_HEADER: usize = 9;
const AUTOMERGE_MAGIC: [u8; 4] = [0x85, 0x6f, 0x4a, 0x83];
const CHANGE: u8 = 1;

pub fn validate<E>(mut bytes: &[u8], single: bool) -> Result<(), Error<E>> {
    let max = if single {
        MAX_CHANGE_BYTES
    } else {
        MAX_HISTORY_BYTES
    };
    if bytes.len() > max {
        return Err(Error::Capacity {
            item: "native history bytes",
            max,
        });
    }
    if bytes.is_empty() {
        return Err(Error::InvalidFrame);
    }
    while !bytes.is_empty() {
        if !bytes.starts_with(&AUTOMERGE_MAGIC) || bytes.get(8) != Some(&CHANGE) {
            return Err(Error::InvalidFrame);
        }
        let (len, body) = postcard::take_from_bytes::<usize>(&bytes[CHANGE_HEADER..])
            .map_err(|_error| Error::InvalidFrame)?;
        let rest = body.get(len..).ok_or(Error::InvalidFrame)?;
        if bytes.len() - rest.len() > MAX_CHANGE_BYTES {
            return Err(Error::Capacity {
                item: "change bytes",
                max: MAX_CHANGE_BYTES,
            });
        }
        if single && !rest.is_empty() {
            return Err(Error::InvalidFrame);
        }
        bytes = rest;
    }
    Ok(())
}
