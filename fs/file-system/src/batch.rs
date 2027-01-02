use std::{
    collections::{BTreeMap, BTreeSet},
    mem::take,
    ops::Bound,
};

use ofdb_kv::Value;
use uuid::Uuid;

use crate::{FileMeta, content::StagedObject};

/// Metadata writes that one KV commit publishes, with the view that they produce.
/// Reads merge this view over the committed metadata.
pub struct Batch<PeerId> {
    rows: BTreeMap<String, Row>,
    writes: Vec<Write<PeerId>>,
    stages: Vec<Stage>,
    /// Paths that must still have Full Residency at commit.
    paths: BTreeSet<String>,
    /// State before the running operation. An operation that fails or is dropped is undone.
    savepoint: Option<Savepoint>,
}

impl<PeerId> Default for Batch<PeerId> {
    fn default() -> Self {
        Self {
            rows: BTreeMap::new(),
            writes: Vec::new(),
            stages: Vec::new(),
            paths: BTreeSet::new(),
            savepoint: None,
        }
    }
}

#[derive(Clone)]
pub struct Row {
    pub value: Option<Value>,
    revision: Option<Uuid>,
    /// The entry is a move record, so a later write must replace its Generation.
    moved: bool,
    /// The write starts a Generation later than every committed one.
    new_generation: bool,
}

struct Savepoint {
    paths: Vec<String>,
    rows: Vec<(String, Option<Row>)>,
    writes: usize,
    stages: usize,
}

/// A published Content Revision that is removed again unless its metadata commits.
pub struct Stage {
    pub content: Box<dyn StagedObject>,
    pub file_id: Uuid,
    pub revision: Uuid,
    pub digest: [u8; 32],
}

pub enum Write<PeerId> {
    Put {
        key: String,
        meta: FileMeta<PeerId>,
        value: Value,
        /// Deletes the current record first, which starts a new Generation.
        replace: bool,
    },
    Move {
        source: String,
        destination: String,
        previous: FileMeta<PeerId>,
        meta: FileMeta<PeerId>,
        value: Value,
    },
    Mark {
        key: String,
        value: Value,
    },
    Delete(String),
}

/// Work that a successful commit publishes.
pub struct Pending<PeerId> {
    pub writes: Vec<Write<PeerId>>,
    pub stages: Vec<Stage>,
    pub paths: BTreeSet<String>,
}

impl<PeerId> Batch<PeerId> {
    /// Returns the written record. Its value is absent if the write deleted it.
    pub(crate) fn get(&self, key: &str) -> Option<Row> {
        self.rows.get(key).cloned()
    }

    pub(crate) fn is_moved(&self, key: &str) -> Option<bool> {
        self.rows.get(key).map(|row| row.moved)
    }

    pub(crate) fn has_new_generation(&self, key: &str) -> bool {
        self.rows.get(key).is_some_and(|row| row.new_generation)
    }

    pub(crate) fn first(
        &self,
        lower: &str,
        upper: Option<&str>,
    ) -> Option<(String, Option<Value>)> {
        if upper.is_some_and(|upper| lower >= upper) {
            return None;
        }
        self.rows
            .range::<str, _>((
                Bound::Included(lower),
                upper.map_or(Bound::Unbounded, Bound::Excluded),
            ))
            .next()
            .map(|(key, row)| (key.clone(), row.value.clone()))
    }

    pub(crate) fn overlay_prefix(&self, prefix: &str, rows: &mut BTreeMap<String, Value>) {
        for (key, row) in self
            .rows
            .range::<str, _>((Bound::Included(prefix), Bound::Unbounded))
            .take_while(|(key, _)| key.starts_with(prefix))
        {
            match &row.value {
                Some(value) => rows.insert(key.clone(), value.clone()),
                None => rows.remove(key),
            };
        }
    }

    /// Adds one write. `live` tells whether the written key holds a value now.
    pub(crate) fn push(&mut self, write: Write<PeerId>, live: bool) {
        let row = |value: &Value, revision, new_generation| Row {
            value: Some(value.clone()),
            revision,
            moved: false,
            new_generation,
        };
        match &write {
            Write::Put {
                key,
                meta,
                value,
                replace,
            } => {
                let new = *replace || !live || self.has_new_generation(key);
                self.set(key.clone(), row(value, Some(meta.revision), new));
            }
            Write::Move {
                source,
                destination,
                meta,
                value,
                ..
            } => {
                let new_generation = self.has_new_generation(source);
                self.set(destination.clone(), row(value, Some(meta.revision), true));
                self.set(
                    source.clone(),
                    Row {
                        value: None,
                        revision: None,
                        moved: true,
                        new_generation,
                    },
                );
            }
            Write::Mark { key, value } => self.set(key.clone(), row(value, None, !live)),
            Write::Delete(key) => {
                let new_generation = self.has_new_generation(key);
                self.set(
                    key.clone(),
                    Row {
                        value: None,
                        revision: None,
                        moved: false,
                        new_generation,
                    },
                );
            }
        }
        self.writes.push(write);
    }

    fn set(&mut self, key: String, row: Row) {
        let previous = self.rows.insert(key.clone(), row);
        if let Some(savepoint) = &mut self.savepoint {
            savepoint.rows.push((key, previous));
        }
    }

    pub(crate) fn add_stage(&mut self, stage: Stage) {
        self.stages.push(stage);
    }

    pub(crate) fn require_full(&mut self, path: &str) {
        if self.paths.insert(path.to_owned())
            && let Some(savepoint) = &mut self.savepoint
        {
            savepoint.paths.push(path.to_owned());
        }
    }

    /// Starts one operation. An earlier operation that did not finish is undone.
    pub(crate) fn begin(&mut self) {
        self.undo();
        self.savepoint = Some(Savepoint {
            paths: Vec::new(),
            rows: Vec::new(),
            writes: self.writes.len(),
            stages: self.stages.len(),
        });
    }

    /// Ends one operation. A failed operation is undone.
    pub(crate) fn settle(&mut self, succeeded: bool) {
        if succeeded {
            self.savepoint = None;
        } else {
            self.undo();
        }
    }

    fn undo(&mut self) {
        let Some(savepoint) = self.savepoint.take() else {
            return;
        };
        for (key, row) in savepoint.rows.into_iter().rev() {
            match row {
                Some(row) => self.rows.insert(key, row),
                None => self.rows.remove(&key),
            };
        }
        for path in savepoint.paths {
            self.paths.remove(&path);
        }
        self.writes.truncate(savepoint.writes);
        self.stages.truncate(savepoint.stages);
    }

    /// Takes the work to commit. Revisions that a later write replaced are discarded.
    pub(crate) fn take(&mut self) -> Pending<PeerId> {
        self.undo();
        let current: BTreeSet<_> = take(&mut self.rows)
            .into_values()
            .filter_map(|row| row.revision)
            .collect();
        let mut stages = take(&mut self.stages);
        stages.retain(|stage| current.contains(&stage.revision));
        Pending {
            writes: take(&mut self.writes),
            stages,
            paths: take(&mut self.paths),
        }
    }
}
