use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum FileKind {
    File,
    Directory,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(bound(deserialize = "PeerId: Ord + Deserialize<'de>"))]
pub struct FileMeta<PeerId = Uuid> {
    pub file_id: Uuid,
    pub revision: Uuid,
    /// SHA-256 of the full revision bytes; absent only for directories.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub content_digest: Option<[u8; 32]>,
    pub kind: FileKind,

    pub providers: BTreeSet<PeerId>,
    pub local: bool,
    pub mode: u32,
    pub owner: String,
    pub group: String,
}

/// Public file metadata for the filesystem API (excludes sync fields).
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct FileEntryMeta {
    pub file_id: Uuid,
    pub revision: Uuid,
    pub kind: FileKind,
    pub mode: u32,
}

impl<PeerId: Ord> FileMeta<PeerId> {
    /// Creates metadata for an empty regular file.
    pub fn file(file_id: Uuid, node_id: PeerId) -> Self {
        Self {
            content_digest: Some(Sha256::digest([]).into()),
            ..Self::new(file_id, node_id, FileKind::File)
        }
    }

    pub fn directory(file_id: Uuid, node_id: PeerId) -> Self {
        Self::new(file_id, node_id, FileKind::Directory)
    }

    fn new(file_id: Uuid, node_id: PeerId, kind: FileKind) -> Self {
        Self {
            file_id,
            revision: Uuid::now_v7(),
            content_digest: None,
            kind,

            providers: BTreeSet::from([node_id]),
            local: true,
            mode: match kind {
                FileKind::File => 0o644,
                FileKind::Directory => 0o755,
            },
            owner: String::new(),
            group: String::new(),
        }
    }
}
