//! WebAssembly surface for the File System.
//!
//! Every operation is asynchronous and returns a promise. Synchronization uses dedicated
//! ordered-frame transports with an explicit activity callback.

use std::cell::RefCell;

use futures_util::future::{AbortHandle, Abortable};
use serde::Serialize;
use tokio::sync::broadcast;
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::browser_sync::FrameTransport;
use crate::{
    ContentChanges, ContentWork, Entry, Error, FileEntryMeta, FileSystem, Residency, ScanPage,
    exchange_ordered_metadata_selected, fetch_ordered_file, serve_ordered_file,
    sync::ordered::fetch_ordered_file_from_provider,
};
impl From<Error> for JsValue {
    fn from(error: Error) -> JsValue {
        let kind = match &error {
            Error::InvalidPath
            | Error::InvalidResourceId
            | Error::InvalidChunkSize
            | Error::InvalidScanCursor
            | Error::ContentIntegrity
            | Error::SyncValidation(_) => "validation",
            Error::NotFound
            | Error::NotDirectory
            | Error::IsDirectory
            | Error::DirectoryNotEmpty
            | Error::TypeConflict
            | Error::AlreadyExists
            | Error::StaleRevision => "rejected",
            Error::PermissionDenied => "denied",
            Error::PassthroughWrite => "unsupported",
            Error::InvalidReadLength
            | Error::InvalidScanLimit
            | Error::SyncSessionTooLarge { .. }
            | Error::SyncFrameTooLarge
            | Error::SyncCapacity { .. }
            | Error::ContentTooLarge => "limit-exceeded",
            Error::Offline | Error::Cancelled | Error::NoPeers | Error::NoReachableProvider => {
                "connect"
            }
            Error::InvalidSyncFrame(_) => "protocol",
            Error::ContentUnavailable | Error::Io(_) | Error::Metadata(_) => "storage",
        };
        let value = js_error(kind, &error.to_string());
        if matches!(&error, Error::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock) {
            set_error_property(&value, "code", "root-locked");
        }
        value
    }
}

fn set_error_property(error: &JsValue, key: &str, value: &str) {
    js_sys::Reflect::set(error, &JsValue::from_str(key), &JsValue::from_str(value))
        .expect("a new error accepts structured properties");
}

fn js_error(kind: &str, message: &str) -> JsValue {
    let error = js_sys::Error::new(message).into();
    set_error_property(&error, "kind", kind);
    error
}

fn error_value(error: Error) -> JsValue {
    error.into()
}

fn json_error(context: &str, error: impl std::fmt::Display) -> JsValue {
    js_error("internal", &format!("{context}: {error}"))
}

fn js_value(value: &impl Serialize) -> Result<JsValue, JsValue> {
    serde_wasm_bindgen::to_value(value).map_err(|error| json_error("serialization failed", error))
}

/// Peer identifier type for the browser surface.
pub type PeerId = String;

#[wasm_bindgen(typescript_custom_section)]
const FILE_SYSTEM_TYPES: &str = r#"
export type FileSystemErrorKind = "validation" | "rejected" | "denied" | "unsupported" | "limit-exceeded"
  | "storage" | "timeout" | "connect" | "transport" | "protocol" | "internal";

export interface FileSystemError extends Error {
  readonly kind: FileSystemErrorKind;
  readonly code?: "root-locked";
}

export type Residency = "full" | "passthrough";

export interface FileMeta {
  file_id: string;
  revision: string;
  kind: "File" | "Directory";
  mode: number;
}

export interface Entry {
  path: string;
  meta: FileMeta;
}

export interface ContentCandidate {
  path: string;
  revision: string;
  hasContent: boolean;
}

export interface ContentSelection {
  files: ContentCandidate[];
  full: boolean;
  visited: number;
  more?: boolean;
}

export interface ScanPage {
  entries: Entry[];
  next?: string;
}
"#;

/// Public entry for WASM serialization (excludes sync fields).
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WasmEntry {
    pub path: String,
    pub meta: FileEntryMeta,
}

/// Public scan page for WASM serialization (excludes sync fields).
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WasmScanPage {
    pub entries: Vec<WasmEntry>,
    pub next: Option<String>,
}

/// Subscription lifetime; freeing this handle stops wakeups.
#[derive(Debug)]
#[wasm_bindgen]
pub struct MetadataChangeWatch(AbortHandle);

impl Drop for MetadataChangeWatch {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentCandidate<'a> {
    path: &'a str,
    revision: Uuid,
    has_content: bool,
}

#[derive(Serialize)]
struct ContentSelection<'a> {
    files: Vec<ContentCandidate<'a>>,
    full: bool,
    visited: usize,
    #[serde(skip_serializing_if = "core::ops::Not::not")]
    more: bool,
}

/// Attachment-local checkpoint and fence for changes during metadata exchange.
#[derive(Debug)]
#[wasm_bindgen]
pub struct ContentSyncCursor {
    changes: ContentChanges,
    metadata: ContentChanges,
    local: broadcast::Receiver<()>,
    work: Option<ContentWork<String>>,
    after: Option<String>,
}

#[wasm_bindgen]
impl ContentSyncCursor {
    /// Starts a metadata exchange with a fresh local change fence.
    pub fn begin(&mut self) {
        self.local = self.local.resubscribe();
        self.work = None;
        self.after = None;
    }

    /// Reports local edits made since the metadata exchange began.
    pub fn local_changed(&mut self) -> bool {
        !matches!(
            self.local.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        )
    }

    /// Advances only through the selected checkpoint.
    pub fn acknowledge(&mut self) {
        if self.after.is_none()
            && let Some(work) = self.work.take()
        {
            self.changes.acknowledge(&work);
        }
    }
}

/// An open File System in the browser.
#[wasm_bindgen]
pub struct FileSystemHandle {
    inner: RefCell<Option<FileSystem<String>>>,
}

impl FileSystemHandle {
    /// Clones the filesystem out of the cell so no borrow is held across an await.
    fn borrowed(&self) -> Result<FileSystem<String>, JsValue> {
        self.inner
            .borrow()
            .as_ref()
            .cloned()
            .ok_or_else(|| js_error("rejected", "filesystem is closed"))
    }

    async fn open_root(
        root: String,
        node_id: String,
        valid_provider: Option<fn(&String) -> bool>,
    ) -> Result<Self, JsValue> {
        let mut file_system = FileSystem::open_browser(root, node_id)
            .await
            .map_err(error_value)?;
        file_system.valid_provider = valid_provider;
        Ok(Self {
            inner: RefCell::new(Some(file_system)),
        })
    }

    fn sync_handle(&self) -> Result<FileSystem<String>, JsValue> {
        let fs = self.borrowed()?;
        if fs.valid_provider.is_none() {
            return Err(js_error(
                "unsupported",
                "local-only filesystem cannot synchronize",
            ));
        }
        Ok(fs)
    }
}

#[wasm_bindgen]
impl FileSystemHandle {
    /// Opens a synchronizing browser File System with a lowercase hex Ed25519 public key.
    pub async fn open(root: String, node_id: String) -> Result<FileSystemHandle, JsValue> {
        if !valid_peer(&node_id) {
            return Err(js_error(
                "validation",
                "peer ID must be a lowercase hex Ed25519 public key",
            ));
        }
        Self::open_root(root, node_id, Some(valid_peer)).await
    }

    /// Opens a browser File System that cannot synchronize.
    pub async fn open_local(root: String) -> Result<FileSystemHandle, JsValue> {
        Self::open_root(root, "local".to_owned(), None).await
    }

    #[wasm_bindgen(unchecked_return_type = "Residency")]
    pub async fn residency(&self, path: String) -> Result<String, JsValue> {
        let file_system = self.borrowed()?;
        Ok(match file_system.residency(&path).map_err(error_value)? {
            Residency::Full => "full".to_owned(),
            Residency::Passthrough => "passthrough".to_owned(),
        })
    }

    pub async fn set_residency(
        &self,
        path: String,
        #[wasm_bindgen(unchecked_param_type = "Residency")] residency: String,
    ) -> Result<(), JsValue> {
        let residency = match residency.as_str() {
            "full" => Residency::Full,
            "passthrough" => Residency::Passthrough,
            _ => return Err(js_error("validation", "unknown residency")),
        };
        let file_system = self.borrowed()?;
        file_system
            .set_residency(&path, residency)
            .await
            .map_err(error_value)
    }

    #[wasm_bindgen(unchecked_return_type = "Entry")]
    pub async fn entry(&self, path: String) -> Result<JsValue, JsValue> {
        let file_system = self.borrowed()?;
        let entry: Entry<PeerId> = file_system.entry(&path).await.map_err(error_value)?;
        let wasm_entry = WasmEntry {
            path: entry.path,
            meta: FileEntryMeta {
                file_id: entry.meta.file_id,
                revision: entry.meta.revision,
                kind: entry.meta.kind,
                mode: entry.meta.mode,
            },
        };
        js_value(&wasm_entry)
    }

    pub async fn read(&self, path: String) -> Result<Vec<u8>, JsValue> {
        let file_system = self.borrowed()?;
        file_system.read(&path).await.map_err(error_value)
    }

    #[wasm_bindgen(unchecked_return_type = "Entry")]
    pub async fn create_file(&self, path: String) -> Result<JsValue, JsValue> {
        let file_system = self.borrowed()?;
        let entry = file_system.create_file(&path).await.map_err(error_value)?;
        let wasm_entry = WasmEntry {
            path: entry.path,
            meta: FileEntryMeta {
                file_id: entry.meta.file_id,
                revision: entry.meta.revision,
                kind: entry.meta.kind,
                mode: entry.meta.mode,
            },
        };
        js_value(&wasm_entry)
    }

    #[wasm_bindgen(unchecked_return_type = "Entry")]
    pub async fn write(&self, path: String, data: Vec<u8>) -> Result<JsValue, JsValue> {
        let file_system = self.borrowed()?;
        let entry = file_system.write(&path, &data).await.map_err(error_value)?;
        let wasm_entry = WasmEntry {
            path: entry.path,
            meta: FileEntryMeta {
                file_id: entry.meta.file_id,
                revision: entry.meta.revision,
                kind: entry.meta.kind,
                mode: entry.meta.mode,
            },
        };
        js_value(&wasm_entry)
    }

    pub async fn write_at(
        &self,
        path: String,
        expected_revision: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<u32, JsValue> {
        let expected_revision = parse_uuid(&expected_revision)?;
        let file_system = self.borrowed()?;
        file_system
            .write_at(&path, expected_revision, offset, data.into())
            .await
            .map_err(error_value)
    }

    /// Resizes a Full-resident file at its current revision and returns the new revision.
    ///
    /// # Errors
    ///
    /// Rejects invalid or stale revisions, non-files, and files that cannot be resized locally.
    pub async fn truncate(
        &self,
        path: String,
        expected_revision: String,
        length: u64,
    ) -> Result<String, JsValue> {
        let expected_revision = parse_uuid(&expected_revision)?;
        let revision = self
            .borrowed()?
            .truncate(&path, expected_revision, length)
            .await
            .map_err(error_value)?;
        Ok(revision.to_string())
    }

    pub async fn append(&self, path: String, data: Vec<u8>) -> Result<(), JsValue> {
        let file_system = self.borrowed()?;
        file_system.append(&path, &data).await.map_err(error_value)
    }

    #[wasm_bindgen(unchecked_return_type = "Entry")]
    pub async fn create_dir(&self, path: String) -> Result<JsValue, JsValue> {
        let file_system = self.borrowed()?;
        let entry = file_system.create_dir(&path).await.map_err(error_value)?;
        let wasm_entry = WasmEntry {
            path: entry.path,
            meta: FileEntryMeta {
                file_id: entry.meta.file_id,
                revision: entry.meta.revision,
                kind: entry.meta.kind,
                mode: entry.meta.mode,
            },
        };
        js_value(&wasm_entry)
    }

    #[wasm_bindgen(unchecked_return_type = "Entry[]")]
    pub async fn list(&self, path: String) -> Result<JsValue, JsValue> {
        let file_system = self.borrowed()?;
        let entries: Vec<Entry<PeerId>> = file_system.list(&path).await.map_err(error_value)?;
        let wasm_entries: Vec<WasmEntry> = entries
            .into_iter()
            .map(|entry| WasmEntry {
                path: entry.path,
                meta: FileEntryMeta {
                    file_id: entry.meta.file_id,
                    revision: entry.meta.revision,
                    kind: entry.meta.kind,
                    mode: entry.meta.mode,
                },
            })
            .collect();
        js_value(&wasm_entries)
    }

    #[wasm_bindgen(unchecked_return_type = "ScanPage")]
    pub async fn scan(
        &self,
        path: String,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<JsValue, JsValue> {
        let file_system = self.borrowed()?;
        let page: ScanPage<PeerId> = file_system
            .scan(&path, cursor.as_deref(), limit)
            .await
            .map_err(error_value)?;
        let wasm_page = WasmScanPage {
            entries: page
                .entries
                .into_iter()
                .map(|entry| WasmEntry {
                    path: entry.path,
                    meta: FileEntryMeta {
                        file_id: entry.meta.file_id,
                        revision: entry.meta.revision,
                        kind: entry.meta.kind,
                        mode: entry.meta.mode,
                    },
                })
                .collect(),
            next: page.next,
        };
        js_value(&wasm_page)
    }

    pub async fn delete(&self, path: String) -> Result<(), JsValue> {
        let file_system = self.borrowed()?;
        file_system.delete(&path).await.map_err(error_value)
    }

    #[wasm_bindgen(js_name = retireFile)]
    pub async fn retire_file(&self, path: String) -> Result<(), JsValue> {
        let file_system = self.borrowed()?;
        file_system.retire_file(&path).await.map_err(error_value)
    }

    pub async fn rename(&self, from: String, to: String) -> Result<(), JsValue> {
        let file_system = self.borrowed()?;
        file_system.rename(&from, &to).await.map_err(error_value)
    }

    /// Checks whether the current file revision is stored locally without reading its bytes.
    ///
    /// # Errors
    ///
    /// Returns false for an absent or stale entry. Invalid paths, directories,
    /// closed handles, and storage failures return an error.
    pub async fn has_content(&self, path: String) -> Result<bool, JsValue> {
        self.borrowed()?
            .has_content(&path)
            .await
            .map_err(error_value)
    }

    /// Returns the byte length of the current local revision without fetching content.
    ///
    /// # Errors
    ///
    /// Rejects closed handles, non-files, and missing or inaccessible local content.
    pub async fn local_content_len(&self, path: String) -> Result<u64, JsValue> {
        self.borrowed()?
            .local_content_len(&path)
            .await
            .map_err(error_value)
    }

    pub async fn revision(&self, path: String) -> Result<String, JsValue> {
        let file_system = self.borrowed()?;
        file_system
            .revision(&path)
            .await
            .map(|revision| revision.to_string())
            .map_err(error_value)
    }

    /// Opens a content cursor for one attachment.
    ///
    /// # Errors
    ///
    /// Returns an error if the filesystem is closed or unavailable.
    pub async fn open_content_cursor(&self) -> Result<ContentSyncCursor, JsValue> {
        let fs = self.sync_handle()?;
        Ok(ContentSyncCursor {
            changes: fs.content_changes().await.map_err(error_value)?,
            metadata: fs.content_changes().await.map_err(error_value)?,
            local: fs.subscribe_metadata_changes(),
            work: None,
            after: None,
        })
    }

    /// Selects current Content Revisions without reading file bytes.
    ///
    /// # Errors
    ///
    /// Returns an error for unavailable metadata or content storage.
    #[wasm_bindgen(unchecked_return_type = "ContentSelection")]
    pub async fn select_content(
        &self,
        cursor: &mut ContentSyncCursor,
        verify: bool,
    ) -> Result<JsValue, JsValue> {
        let fs = self.sync_handle()?;
        let mut work = fs
            .content_work_after(&mut cursor.changes, verify, cursor.after.as_deref())
            .await
            .map_err(error_value)?;
        let access = fs.access().await.map_err(error_value)?;
        let mut files = Vec::with_capacity(work.files.len());
        for entry in &work.files {
            files.push(ContentCandidate {
                path: &entry.path,
                revision: entry.meta.revision,
                has_content: access.has_entry_content(entry).await.map_err(error_value)?,
            });
        }
        let selection = js_value(&ContentSelection {
            files,
            full: work.full,
            visited: work.visited,
            more: work.next.is_some(),
        })?;
        let first = cursor.after.is_none();
        cursor.after = work.next.take();
        if first {
            work.files.clear();
            cursor.work = Some(work);
        }
        Ok(selection)
    }

    /// Checks whether the selected path still refers to the same Content Revision.
    ///
    /// # Errors
    ///
    /// Returns an error if metadata is unavailable.
    pub async fn content_is_current(
        &self,
        path: String,
        revision: String,
    ) -> Result<bool, JsValue> {
        match self.sync_handle()?.revision(&path).await {
            Ok(current) => Ok(Uuid::parse_str(&revision) == Ok(current)),
            Err(Error::NotFound | Error::IsDirectory) => Ok(false),
            Err(error) => Err(error_value(error)),
        }
    }

    /// Exchanges metadata with one peer on a dedicated ordered connection.
    ///
    /// # Errors
    ///
    /// Returns an error if the connection is denied, the frame is invalid, or storage fails.
    #[allow(
        clippy::future_not_send,
        reason = "browser JS promises stay on the calling thread"
    )]
    pub async fn exchange_metadata(
        &self,
        peer: String,
        frames: FrameTransport,
        initiator: bool,
    ) -> Result<(), JsValue> {
        exchange_metadata(self.sync_handle()?, peer, frames, initiator, None).await
    }

    /// Exchanges metadata selected by the attachment's committed changes.
    ///
    /// # Errors
    ///
    /// Returns an error if the checkpoint is foreign, access is denied, or reconciliation fails.
    #[allow(
        clippy::future_not_send,
        reason = "browser JS promises stay on the calling thread"
    )]
    pub async fn exchange_selected_metadata(
        &self,
        peer: String,
        frames: FrameTransport,
        initiator: bool,
        cursor: &mut ContentSyncCursor,
    ) -> Result<(), JsValue> {
        exchange_metadata(
            self.sync_handle()?,
            peer,
            frames,
            initiator,
            Some(&mut cursor.metadata),
        )
        .await
    }

    /// Pulls one file revision from a listed provider over a separate ordered file session.
    ///
    /// # Errors
    ///
    /// Returns an error if the peer cannot supply the revision or content cannot be stored.
    #[allow(
        clippy::future_not_send,
        reason = "browser JS promises stay on the calling thread"
    )]
    pub async fn fetch_file(
        &self,
        path: String,
        peer: String,
        frames: FrameTransport,
    ) -> Result<(), JsValue> {
        let control = frames.control();
        crate::browser_sync::run_with_deadline(
            &control,
            fetch_ordered_file_from_provider(
                &self.sync_handle()?,
                &path,
                peer,
                frames,
                control.clone(),
            ),
        )
        .await
        .map_err(error_value)
    }

    /// Fetches the current revision from this exact connection, even if the peer is not a listed provider.
    ///
    /// # Errors
    ///
    /// Returns an error if the handle is closed, the fetch is denied, or the revision cannot be fetched.
    #[allow(
        clippy::future_not_send,
        reason = "browser JS promises stay on the calling thread"
    )]
    pub async fn fetch_file_from(
        &self,
        path: String,
        peer: String,
        frames: FrameTransport,
    ) -> Result<(), JsValue> {
        let control = frames.control();
        crate::browser_sync::run_with_deadline(
            &control,
            fetch_ordered_file(&self.sync_handle()?, &path, peer, frames, control.clone()),
        )
        .await
        .map_err(error_value)
    }

    /// Serves a read-only file session for the explicitly selected path.
    ///
    /// # Errors
    ///
    /// Returns an error if the peer is denied, the request fails, or the connection closes early.
    #[allow(
        clippy::future_not_send,
        reason = "browser JS promises stay on the calling thread"
    )]
    pub async fn serve_file(
        &self,
        path: String,
        peer: String,
        frames: FrameTransport,
    ) -> Result<(), JsValue> {
        let control = frames.control();
        crate::browser_sync::run_with_deadline(
            &control,
            serve_ordered_file(&self.sync_handle()?, &path, peer, frames, control.clone()),
        )
        .await
        .map_err(error_value)
    }

    /// Observes coalesced local metadata changes. The notification carries no path or
    /// revision, so a lagged listener reconciles again; it is not durable replay.
    ///
    /// # Errors
    ///
    /// Returns an error if the handle is closed.
    pub fn watch_metadata_changes(
        &self,
        listener: js_sys::Function,
    ) -> Result<MetadataChangeWatch, JsValue> {
        let mut changes = self.borrowed()?.subscribe_metadata_changes();
        let (handle, registration) = AbortHandle::new_pair();
        let cancellation = handle.clone();
        wasm_bindgen_futures::spawn_local(async move {
            let task = async move {
                loop {
                    // A lagged listener must reconcile again to see the current state.
                    match changes.recv().await {
                        Ok(()) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => break,
                    }
                    if cancellation.is_aborted() {
                        break;
                    }
                    let _ = listener.call0(&JsValue::UNDEFINED);
                }
            };
            let _ = Abortable::new(task, registration).await;
        });
        Ok(MetadataChangeWatch(handle))
    }

    /// Closes this filesystem, releasing its exclusive ownership lock.
    pub fn close(&self) {
        self.inner.borrow_mut().take();
    }
}

#[allow(
    clippy::future_not_send,
    reason = "browser JS promises stay on the calling thread"
)]
async fn exchange_metadata(
    fs: FileSystem<String>,
    peer: String,
    frames: FrameTransport,
    initiator: bool,
    changes: Option<&mut ContentChanges>,
) -> Result<(), JsValue> {
    let control = frames.control();
    let role = if initiator {
        ofdb_kv::SyncRole::Initiator
    } else {
        ofdb_kv::SyncRole::Responder
    };
    crate::browser_sync::run_with_deadline(
        &control,
        exchange_ordered_metadata_selected(
            &fs,
            peer,
            frames,
            control.clone(),
            role,
            Default::default(),
            changes,
        ),
    )
    .await
    .map_err(error_value)
}

#[allow(
    clippy::ptr_arg,
    reason = "provider validator takes the stored peer type"
)]
fn valid_peer(peer: &String) -> bool {
    peer.parse::<iroh_base::PublicKey>()
        .is_ok_and(|key| key.to_string() == *peer && !key.as_verifying_key().is_weak())
}

fn parse_uuid(value: &str) -> Result<Uuid, JsValue> {
    Uuid::parse_str(value).map_err(|_error| js_error("validation", "invalid revision"))
}
