use std::io::{self, ErrorKind};

use sha2::{Digest, Sha256};

struct Security<'a> {
    fingerprint: [u8; 32],
    ufrag: &'a str,
    password: &'a str,
}

fn unique<'a>(value: &mut Option<&'a str>, candidate: &'a str) -> io::Result<()> {
    if value.replace(candidate).is_some() || candidate.is_empty() {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(())
}

fn parse(sdp: &str) -> io::Result<Security<'_>> {
    if sdp.len() > 16 * 1024 {
        return Err(ErrorKind::InvalidData.into());
    }
    let (mut media, mut fingerprint, mut ufrag, mut password) = (None, None, None, None);
    for line in sdp.lines() {
        if let Some(value) = line.strip_prefix("m=") {
            unique(&mut media, value)?;
        } else if let Some(value) = line.strip_prefix("a=fingerprint:") {
            unique(&mut fingerprint, value)?;
        } else if let Some(value) = line.strip_prefix("a=ice-ufrag:") {
            unique(&mut ufrag, value)?;
        } else if let Some(value) = line.strip_prefix("a=ice-pwd:") {
            unique(&mut password, value)?;
        }
    }
    let mut media = media
        .ok_or(ErrorKind::InvalidData)?
        .split_ascii_whitespace();
    if media.next() != Some("application")
        || media.next().is_none_or(|port| port == "0")
        || media.next() != Some("UDP/DTLS/SCTP")
        || media.next() != Some("webrtc-datachannel")
        || media.next().is_some()
    {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut fingerprint = fingerprint
        .ok_or(ErrorKind::InvalidData)?
        .strip_prefix("sha-256 ")
        .ok_or(ErrorKind::InvalidData)?
        .split(':');
    let mut decoded = [0; 32];
    for byte in &mut decoded {
        let octet = fingerprint
            .next()
            .filter(|s| s.len() == 2 && s.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or(ErrorKind::InvalidData)?;
        *byte = u8::from_str_radix(octet, 16).map_err(|_error| ErrorKind::InvalidData)?;
    }
    if fingerprint.next().is_some() {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(Security {
        fingerprint: decoded,
        ufrag: ufrag.ok_or(ErrorKind::InvalidData)?,
        password: password.ok_or(ErrorKind::InvalidData)?,
    })
}

pub fn derive(offer: &str, answer: &str) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    hash.update(b"of-chain/webrtc-dtls-sdp\x01");
    for desc in [offer, answer] {
        let security = parse(desc)?;
        hash.update(security.fingerprint);
        for value in [security.ufrag, security.password] {
            hash.update(
                u16::try_from(value.len())
                    .map_err(io::Error::other)?
                    .to_be_bytes(),
            );
            hash.update(value);
        }
    }
    Ok(hash.finalize().into())
}

#[cfg(any(
    feature = "webrtc-native",
    all(feature = "webrtc-browser", target_arch = "wasm32")
))]
pub fn validate(sdp: &str) -> io::Result<()> {
    parse(sdp).map(|_| ())
}
