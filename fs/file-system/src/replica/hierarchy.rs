use std::collections::BTreeMap;
use std::{fmt::Debug, iter::successors};

use ofdb_kv::{Database, Value};
use ofdb_platform::{MaybeSend, MaybeSync};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{
    Entry, Error, FileKind, FileMeta,
    path::{CONFLICT_FILE, file},
};

use super::{ReplicaAccess, metadata_error, validate_metadata, within};

pub fn metadata_key(path: &str, kind: FileKind) -> String {
    match kind {
        FileKind::Directory => format!("{path}/"),
        FileKind::File => conflict_parent(path).unwrap_or(path).to_owned(),
    }
}

pub fn conflict_parent(path: &str) -> Option<&str> {
    path.strip_suffix(CONFLICT_FILE)?.strip_suffix('/')
}

fn conflict_path(path: &str) -> String {
    format!("{path}/{CONFLICT_FILE}")
}

#[must_use]
pub fn entry_key(key: &str) -> (&str, FileKind) {
    key.strip_suffix('/')
        .map_or((key, FileKind::File), |path| (path, FileKind::Directory))
}

/// The path and each of its parents, nearest first. A retirement marker on any of them hides it.
pub fn self_and_ancestors(path: &str) -> impl Iterator<Item = &str> {
    successors(Some(path), |path| {
        path.rsplit_once('/').map(|(parent, _)| parent)
    })
}

/// Whether a move published its destination, which hides the source entry.
pub async fn moved_away(database: &Database, moved_to: &MoveDestination) -> Result<bool, Error> {
    Ok(database
        .generation(&moved_to.key)
        .await
        .map_err(metadata_error)?
        >= Some(moved_to.generation))
}

/// An entry read. The inner error is an invalid entry, which a listing skips. Callers propagate the
/// outer storage error.
type Checked<PeerId> = Result<Option<FileMeta<PeerId>>, Error>;

#[derive(Debug, Deserialize, Serialize)]
pub struct MoveDestination {
    pub key: String,
    pub generation: Uuid,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(bound(deserialize = "PeerId: Ord + Deserialize<'de>"))]
pub struct Record<PeerId> {
    #[serde(flatten)]
    pub meta: FileMeta<PeerId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<MoveDestination>,
}

/// Decodes an entry and validates its key, metadata, and any move destination.
/// # Errors
/// Returns an error for an invalid File Entry.
pub fn parse_entry<PeerId: Ord + DeserializeOwned>(
    key: &str,
    value: Value,
    valid_provider: Option<fn(&PeerId) -> bool>,
) -> Result<Record<PeerId>, Error> {
    let (path, kind) = entry_key(key);
    let record: Record<PeerId> = super::decode_metadata(value)
        .map_err(|error| metadata_error(format_args!("{path}: {error}")))?;
    validate_metadata(path, &record.meta, valid_provider)
        .map_err(|error| metadata_error(format_args!("{path}: {error}")))?;
    if record.meta.kind != kind || conflict_parent(path).is_some() {
        return Err(metadata_error(format_args!(
            "{path}: invalid File Entry key"
        )));
    }
    if let Some(destination) = &record.moved_to {
        let (to, to_kind) = entry_key(&destination.key);
        file(to)?;
        if to_kind != kind
            || conflict_parent(to).is_some()
            || destination.key == key
            || destination.generation.get_version_num() != 7
        {
            return Err(metadata_error(format_args!(
                "{path}: invalid move destination"
            )));
        }
    }
    Ok(record)
}

impl<PeerId> ReplicaAccess<'_, PeerId>
where
    PeerId: Clone + Debug + Ord + Serialize + DeserializeOwned + MaybeSend + MaybeSync + 'static,
{
    pub async fn retired_path(&self, path: &str) -> Result<bool, Error> {
        for path in self_and_ancestors(path) {
            if self.is_retired(path).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    async fn read_raw(&self, key: &str) -> Result<Checked<PeerId>, Error> {
        let Some(value) = self.raw(key).await? else {
            return Ok(Ok(None));
        };
        self.read_record(key, value).await
    }

    async fn read_record(&self, key: &str, value: Value) -> Result<Checked<PeerId>, Error> {
        let record = match parse_entry(key, value, self.valid_provider) {
            Ok(record) => record,
            Err(invalid) => return Ok(Err(invalid)),
        };
        if let Some(destination) = record.moved_to
            && (self.batch().has_new_generation(&destination.key)
                || moved_away(self.database(), &destination).await?)
        {
            return Ok(Ok(None));
        }
        Ok(Ok(Some(record.meta)))
    }

    fn implied_directory(&self, path: &str) -> FileMeta<PeerId> {
        let hash = Sha256::digest(path.as_bytes());
        let mut id = [0; 16];
        id.copy_from_slice(&hash[..16]);
        let id = uuid::Builder::from_custom_bytes(id).into_uuid();
        let mut meta = FileMeta::directory(id, self.node_id.clone());
        meta.revision = id;
        meta.providers.clear();
        meta
    }

    async fn has_descendants(&self, prefix: &str) -> Result<bool, Error> {
        let upper = format!("{}0", entry_key(prefix).0);
        let mut lower = format!("{prefix}\0");
        while let Some((key, value)) = self.first_row(&lower, Some(&upper)).await? {
            if let Some(value) = value
                && matches!(self.read_record(&key, value).await?, Ok(Some(_)))
                && !self.retired_path(entry_key(&key).0).await?
            {
                return Ok(true);
            }
            lower = format!("{key}\0");
        }
        Ok(false)
    }

    async fn read_directory(&self, path: &str) -> Result<Checked<PeerId>, Error> {
        let key = metadata_key(path, FileKind::Directory);
        match self.read_raw(&key).await? {
            Ok(None) => Ok(Ok(self
                .has_descendants(&key)
                .await?
                .then(|| self.implied_directory(path)))),
            checked => Ok(checked),
        }
    }

    async fn lookup(&self, path: &str) -> Result<Checked<PeerId>, Error> {
        if path.is_empty() || self.retired_path(path).await? {
            return Ok(Ok(None));
        }
        if let Some(parent) = conflict_parent(path) {
            return match self.read_directory(parent).await? {
                Ok(Some(_)) => self.read_raw(parent).await,
                directory => Ok(directory.map(|_| None)),
            };
        }
        match self.read_directory(path).await? {
            Ok(None) => self.read_raw(path).await,
            directory => Ok(directory),
        }
    }

    pub async fn resolve(&self, path: &str) -> Result<Option<FileMeta<PeerId>>, Error> {
        self.lookup(path).await?
    }

    async fn first_row(
        &self,
        lower: &str,
        upper: Option<&str>,
    ) -> Result<Option<(String, Option<Value>)>, Error> {
        let stored = self
            .database()
            .read_range_page(lower, upper, 1)
            .await
            .map_err(metadata_error)?
            .pop();
        let written = self.batch().first(lower, upper);
        Ok(match (stored, written) {
            (Some(stored), Some(written)) if stored.0 < written.0 => Some(stored),
            (stored, written) => written.or(stored),
        })
    }

    pub async fn list_prefix(&self, path: &str) -> Result<Vec<Entry<PeerId>>, Error> {
        let prefix = if path.is_empty() {
            String::new()
        } else {
            format!("{path}/")
        };
        let end = (!path.is_empty()).then(|| format!("{path}0"));
        let mut lower = prefix.clone();
        let mut entries = Vec::new();
        let mut root_after_internal = false;
        loop {
            let upper = if path.is_empty() && !root_after_internal {
                Some("/")
            } else {
                end.as_deref()
            };
            let Some((key, _)) = self.first_row(&lower, upper).await? else {
                if path.is_empty() && !root_after_internal {
                    "0".clone_into(&mut lower);
                    root_after_internal = true;
                    continue;
                }
                break;
            };
            let raw_path = entry_key(&key).0;
            let Some(suffix) = raw_path.strip_prefix(&prefix) else {
                lower = format!("{key}\0");
                continue;
            };
            let name = suffix.split('/').next().expect("path component");
            let child = format!("{prefix}{name}");
            if let Ok(Some(meta)) = self.lookup(&child).await? {
                entries.push(Entry {
                    path: child.clone(),
                    meta,
                });
            }
            // The next valid component can sort between this name and its subtree.
            // Skip the subtree only once the cursor reaches its slash.
            lower = if key.starts_with(&format!("{child}/")) {
                format!("{child}0")
            } else {
                format!("{key}\0")
            };
        }
        if !path.is_empty()
            && let Ok(Some(meta)) = self.read_raw(path).await?
        {
            entries.push(Entry {
                path: conflict_path(path),
                meta,
            });
        }
        entries.sort_by(|left, right| left.path.cmp(&right.path));
        entries.dedup_by(|right, left| right.path == left.path);
        Ok(entries)
    }

    pub async fn scan_tree(
        &self,
        scope: &str,
    ) -> Result<Vec<(String, Result<FileMeta<PeerId>, Error>)>, Error> {
        if conflict_parent(scope).is_some() {
            return Ok(self
                .resolve(scope)
                .await?
                .into_iter()
                .map(|meta| (scope.to_owned(), Ok(meta)))
                .collect());
        }
        let prefix = if scope.is_empty() {
            String::new()
        } else {
            format!("{scope}/")
        };
        let mut rows: BTreeMap<_, _> = self
            .metadata()
            .scan_prefix(&prefix)
            .await
            .map_err(metadata_error)?
            .into_iter()
            .collect();
        self.batch().overlay_prefix(&prefix, &mut rows);
        if !scope.is_empty()
            && let Some(value) = self.raw(scope).await?
        {
            rows.insert(scope.to_owned(), value);
        }
        let mut directories: BTreeMap<String, Result<FileMeta<PeerId>, Error>> = BTreeMap::new();
        let mut files = BTreeMap::new();
        for (key, value) in rows {
            if key.starts_with('/') {
                continue;
            }
            let (path, kind) = entry_key(&key);
            if self.retired_path(path).await? {
                continue;
            }
            let meta = match self.read_record(&key, value).await? {
                Ok(Some(meta)) => Ok(meta),
                Ok(None) => continue,
                Err(error) => Err(error),
            };
            if meta.is_ok() {
                let mut child = path;
                while let Some((parent, _)) = child.rsplit_once('/') {
                    if !within(scope, parent) {
                        break;
                    }
                    directories
                        .entry(parent.to_owned())
                        .and_modify(|meta| {
                            if meta.is_err() {
                                *meta = Ok(self.implied_directory(parent));
                            }
                        })
                        .or_insert_with(|| Ok(self.implied_directory(parent)));
                    child = parent;
                }
            }
            match kind {
                FileKind::File => files.insert(path.to_owned(), meta),
                FileKind::Directory => directories.insert(path.to_owned(), meta),
            };
        }
        for (path, meta) in files {
            let path = if directories.get(&path).is_some_and(Result::is_ok) {
                conflict_path(&path)
            } else {
                path
            };
            directories.insert(path, meta);
        }
        Ok(directories.into_iter().collect())
    }

    pub async fn affected_files(
        &self,
        path: &str,
        include_ancestors: bool,
    ) -> Result<Vec<Entry<PeerId>>, Error> {
        let mut files = Vec::new();
        let paths = successors(Some(path), |path| {
            if include_ancestors {
                path.rsplit_once('/').map(|(parent, _)| parent)
            } else {
                None
            }
        });
        for path in paths {
            if let Ok(Some(meta)) = self.read_raw(path).await?
                && !self.retired_path(path).await?
            {
                let path = if self.read_directory(path).await??.is_some() {
                    conflict_path(path)
                } else {
                    path.to_owned()
                };
                files.push(Entry { path, meta });
            }
        }
        Ok(files)
    }
}
