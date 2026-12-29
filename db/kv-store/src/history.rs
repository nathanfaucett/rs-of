/// A native Automerge change, independent of physical snapshot/delta records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeChange {
    pub hash: [u8; 32],
    pub deps: Vec<[u8; 32]>,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeSummary {
    pub hash: [u8; 32],
    pub deps: Vec<[u8; 32]>,
}

/// History and generation read from one transaction snapshot, in dependency order.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct KvHistory {
    pub id: Vec<u8>,
    pub heads: Vec<[u8; 32]>,
    pub changes: Vec<ChangeSummary>,
}

/// Hash-only inventory for sync negotiation; it does not decode the stored value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KvHistoryInventory {
    pub id: Vec<u8>,
    pub head_digest: [u8; 32],
    pub hashes: Vec<[u8; 32]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeApply {
    Applied,
    MissingDependencies,
}

/// Current generation and compact digest of its native heads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KvHistorySummary {
    pub id: Vec<u8>,
    pub head_digest: [u8; 32],
}

/// The data needed to advance the remote history from an observed frontier.
#[derive(Debug)]
pub enum HistoryExport {
    Unchanged,
    Changes {
        id: Vec<u8>,
        changes: Vec<NativeChange>,
    },
    Snapshot {
        key: btree_automerge::DocumentChangeKey,
        payload: Vec<u8>,
    },
}
