use crate::Uuid;

/// The two separate filesystem exchanges on a single-use WebRTC channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilesystemExchange {
    Metadata,
    Content,
}

impl FilesystemExchange {
    #[must_use]
    pub fn claim(self, store: Uuid) -> [u8; 19] {
        let mut claim = [0; 19];
        claim[0] = b'F';
        claim[1] = 1;
        claim[2] = match self {
            Self::Metadata => 0,
            Self::Content => 1,
        };
        claim[3..].copy_from_slice(store.as_bytes());
        claim
    }
}
