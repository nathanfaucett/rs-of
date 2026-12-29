use core::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use engine::{DocumentDigest, EngineError, EngineResult};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use value::Value;

pub const MAX_TOMBSTONE_COLUMN_BYTES: usize = 256;

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct TombstoneClaims {
    pub schema_ids: Vec<Uuid>,
    pub columns: Vec<(String, u64, Vec<u8>, Value)>,
    pub mutated_columns: Vec<String>,
    pub unedited_insert: bool,
}

impl TombstoneClaims {
    pub fn canonicalize(&mut self) {
        self.schema_ids.sort_unstable();
        self.schema_ids.dedup();
        self.mutated_columns.sort_unstable();
        self.mutated_columns.dedup();
        let mut by_name: BTreeMap<String, (u64, Vec<u8>, Value)> = BTreeMap::new();
        for (name, lamport, actor, value) in self.columns.drain(..) {
            match by_name.get(&name) {
                Some((existing_lamport, existing_actor, existing_value)) => {
                    let replace = (lamport, actor.as_slice())
                        .cmp(&(*existing_lamport, existing_actor.as_slice()))
                        .then_with(|| {
                            postcard::to_allocvec(&value)
                                .unwrap_or_default()
                                .cmp(&postcard::to_allocvec(existing_value).unwrap_or_default())
                        })
                        .is_gt();
                    if replace {
                        by_name.insert(name, (lamport, actor, value));
                    }
                }
                None => {
                    by_name.insert(name, (lamport, actor, value));
                }
            }
        }
        self.columns = by_name
            .into_iter()
            .map(|(name, (lamport, actor, value))| (name, lamport, actor, value))
            .collect();
    }

    #[must_use]
    pub fn merge(&self, other: &Self) -> Self {
        let mut schema_ids: Vec<Uuid> = self
            .schema_ids
            .iter()
            .chain(&other.schema_ids)
            .copied()
            .collect();
        schema_ids.sort_unstable();
        schema_ids.dedup();

        let mut mutated: BTreeSet<String> = self
            .mutated_columns
            .iter()
            .chain(&other.mutated_columns)
            .cloned()
            .collect();

        let mut left_by_name: BTreeMap<&str, (u64, &[u8], &Value)> = BTreeMap::new();
        for (name, lamport, actor, value) in &self.columns {
            left_by_name.insert(name.as_str(), (*lamport, actor.as_slice(), value));
        }
        let mut right_by_name: BTreeMap<&str, (u64, &[u8], &Value)> = BTreeMap::new();
        for (name, lamport, actor, value) in &other.columns {
            right_by_name.insert(name.as_str(), (*lamport, actor.as_slice(), value));
        }
        let all_names: BTreeSet<&str> = left_by_name
            .keys()
            .chain(right_by_name.keys())
            .copied()
            .collect();
        let mut columns = Vec::with_capacity(all_names.len());
        for name in all_names {
            match (left_by_name.get(name), right_by_name.get(name)) {
                (Some(left), Some(right)) => {
                    if left.2 != right.2 {
                        mutated.insert(name.to_owned());
                    }
                    let winner = if (right.0, right.1)
                        .cmp(&(left.0, left.1))
                        .then_with(|| {
                            postcard::to_allocvec(right.2)
                                .unwrap_or_default()
                                .cmp(&postcard::to_allocvec(left.2).unwrap_or_default())
                        })
                        .is_gt()
                    {
                        right
                    } else {
                        left
                    };
                    columns.push((
                        name.to_owned(),
                        winner.0,
                        winner.1.to_vec(),
                        winner.2.clone(),
                    ));
                }
                (Some(only), None) | (None, Some(only)) => {
                    columns.push((name.to_owned(), only.0, only.1.to_vec(), only.2.clone()));
                }
                (None, None) => {}
            }
        }
        let mutated_columns: Vec<String> = mutated.into_iter().collect();
        let unedited_insert = self.unedited_insert
            && other.unedited_insert
            && mutated_columns.is_empty()
            && self.columns == other.columns;
        let mut merged = Self {
            schema_ids,
            columns,
            mutated_columns,
            unedited_insert,
        };
        merged.canonicalize();
        merged
    }

    #[must_use]
    pub fn extends(&self, older: &Self) -> bool {
        if !older
            .schema_ids
            .iter()
            .all(|id| self.schema_ids.contains(id))
        {
            return false;
        }
        if !older
            .mutated_columns
            .iter()
            .all(|col| self.mutated_columns.contains(col))
        {
            return false;
        }
        older.columns.iter().all(|(col, lamport, actor, value)| {
            self.columns
                .iter()
                .find(|(candidate, _, _, _)| candidate == col)
                .is_some_and(|(_, self_lamport, self_actor, self_value)| {
                    match (*self_lamport, self_actor.as_slice()).cmp(&(*lamport, actor.as_slice()))
                    {
                        Ordering::Greater => true,
                        Ordering::Equal => self_value == value,
                        Ordering::Less => false,
                    }
                })
        })
    }

    #[must_use]
    pub fn value_for(&self, column: &str) -> Option<&Value> {
        self.columns
            .iter()
            .find(|(name, _, _, _)| name == column)
            .map(|(_, _, _, value)| value)
    }
}

#[must_use]
pub fn is_small_tombstone_value(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Uuid(_) | Value::Bool(_) | Value::Integer(_) | Value::Float(_) | Value::Type(_) => {
            true
        }
        Value::Text(text) => text.len() <= MAX_TOMBSTONE_COLUMN_BYTES,
        Value::Blob(bytes) => bytes.len() <= MAX_TOMBSTONE_COLUMN_BYTES,
        Value::Json(_) => postcard::to_allocvec(value)
            .is_ok_and(|bytes| bytes.len() <= MAX_TOMBSTONE_COLUMN_BYTES),
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
pub struct RowMetadata {
    pub version: u8,
    pub deleted: bool,
    pub drop_events: Vec<Uuid>,
    pub observed_drops: Vec<Uuid>,
    pub tombstone: Option<TombstoneClaims>,
}

impl Default for RowMetadata {
    fn default() -> Self {
        Self {
            version: 1,
            deleted: false,
            drop_events: Vec::new(),
            observed_drops: Vec::new(),
            tombstone: None,
        }
    }
}

impl RowMetadata {
    #[must_use]
    pub const fn is_default_live(&self) -> bool {
        self.version == 1
            && !self.deleted
            && self.drop_events.is_empty()
            && self.observed_drops.is_empty()
            && self.tombstone.is_none()
    }

    pub fn canonicalize(&mut self) {
        self.drop_events.sort_unstable();
        self.drop_events.dedup();
        self.observed_drops.sort_unstable();
        self.observed_drops.dedup();
        if let Some(tombstone) = self.tombstone.as_mut() {
            tombstone.canonicalize();
        }
    }

    /// Encodes canonical metadata; default live metadata encodes as empty bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if postcard serialization fails.
    pub fn to_canonical_bytes(&self) -> EngineResult<Vec<u8>> {
        let mut canonical = self.clone();
        canonical.canonicalize();
        if canonical.is_default_live() {
            return Ok(Vec::new());
        }
        postcard::to_allocvec(&canonical).map_err(EngineError::custom)
    }

    /// Decodes canonical metadata; empty bytes represent default live metadata.
    ///
    /// # Errors
    ///
    /// Returns an error if the bytes are malformed or contain trailing data.
    pub fn from_canonical_bytes(bytes: &[u8]) -> EngineResult<Self> {
        if bytes.is_empty() {
            return Ok(Self::default());
        }
        let (mut metadata, remaining): (Self, _) =
            postcard::take_from_bytes(bytes).map_err(EngineError::custom)?;
        if !remaining.is_empty() {
            return Err(EngineError::custom("Trailing bytes in row metadata"));
        }
        metadata.canonicalize();
        Ok(metadata)
    }

    #[must_use]
    pub fn merge(&self, incoming: &Self) -> Self {
        let tombstone = match (&self.tombstone, &incoming.tombstone) {
            (Some(left), Some(right)) => Some(left.merge(right)),
            (Some(only), None) | (None, Some(only)) => Some(only.clone()),
            (None, None) => None,
        };
        let mut merged = Self {
            version: self.version.max(incoming.version),
            deleted: self.deleted || incoming.deleted,
            drop_events: self
                .drop_events
                .iter()
                .chain(&incoming.drop_events)
                .copied()
                .collect(),
            observed_drops: self
                .observed_drops
                .iter()
                .chain(&incoming.observed_drops)
                .copied()
                .collect(),
            tombstone,
        };
        merged.canonicalize();
        merged
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub struct RowSummary {
    pub heads: Vec<[u8; 32]>,
    pub metadata: RowMetadata,
    pub delta_count: u32,
    pub delta_bytes: u64,
}

impl RowSummary {
    pub fn canonicalize(&mut self) {
        self.heads.sort_unstable();
        self.heads.dedup();
        self.metadata.canonicalize();
    }

    /// Computes the canonical document digest from heads and canonical metadata.
    ///
    /// # Errors
    ///
    /// Returns an error if canonical metadata serialization fails.
    pub fn digest(&self) -> EngineResult<DocumentDigest> {
        let metadata = self.metadata.to_canonical_bytes()?;
        Ok(DocumentDigest::from_heads_and_metadata(
            &self.heads,
            &metadata,
        ))
    }

    /// Serializes this summary in canonical order.
    ///
    /// # Errors
    ///
    /// Returns an error if postcard serialization fails.
    pub fn to_bytes(&self) -> EngineResult<Vec<u8>> {
        let mut canonical = self.clone();
        canonical.canonicalize();
        postcard::to_allocvec(&canonical).map_err(EngineError::custom)
    }

    /// Decodes a summary record from ordered storage.
    ///
    /// # Errors
    ///
    /// Returns an error if bytes are malformed or contain trailing bytes.
    pub fn from_bytes(bytes: &[u8]) -> EngineResult<Self> {
        let (mut summary, remaining): (Self, _) =
            postcard::take_from_bytes(bytes).map_err(EngineError::custom)?;
        if !remaining.is_empty() {
            return Err(EngineError::custom("Trailing bytes in row summary"));
        }
        summary.canonicalize();
        Ok(summary)
    }
}
