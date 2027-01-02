//! WebAssembly surface for the File System.
//!
//! Every operation is asynchronous and returns a promise. Synchronization uses dedicated
//! ordered-frame transports with an explicit activity callback.

use std::cell::RefCell;

use futures_util::future::{AbortHandle, Abortable};
use ofdb_kv::SyncRole;
use serde::Serialize;
use tokio::sync::broadcast;
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::browser_sync::{FrameTransport, run_with_deadline};
use crate::{
    ContentChanges, ContentWork, Entry, Error, FileClient, FileEntryMeta, FileSystem,
    FileTransaction, Residency, ScanPage, SyncError,
};

impl From<Error> for JsValue {
    fn from(error: Error) -> JsValue {
        let value = js_error(error.kind().as_str(), &error.to_string());
        if matches!(&error, Error::Io(io) if io.kind() == std::io::ErrorKind::WouldBlock) {
            set_error_property(&value, "code", &"root-locked".into());
        }
        value
    }
}

impl From<SyncError> for JsValue {
    fn from(error: SyncError) -> JsValue {
        let retryable = error.is_retryable();
        let value = error.into_cause().into();
        set_error_property(&value, "retryable", &retryable.into());
        value
    }
}

fn set_error_property(error: &JsValue, key: &str, value: &JsValue) {
    js_sys::Reflect::set(error, &JsValue::from_str(key), value)
        .expect("a new error accepts structured properties");
}

fn js_error(kind: &str, message: &str) -> JsValue {
    let error = js_sys::Error::new(message).into();
    set_error_property(&error, "kind", &kind.into());
    error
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

/** A failed synchronization session. Work that committed before the failure stays. */
export interface SyncError extends FileSystemError {
  /** A later session can succeed without a change of data, limits, or access. */
  readonly retryable: boolean;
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

#[derive(Serialize)]
struct WasmEntry {
    path: String,
    meta: FileEntryMeta,
}

impl From<Entry<PeerId>> for WasmEntry {
    fn from(entry: Entry<PeerId>) -> Self {
        Self {
            path: entry.path,
            meta: FileEntryMeta {
                file_id: entry.meta.file_id,
                revision: entry.meta.revision,
                kind: entry.meta.kind,
                mode: entry.meta.mode,
            },
        }
    }
}

#[derive(Serialize)]
struct WasmScanPage {
    entries: Vec<WasmEntry>,
    next: Option<String>,
}

fn entry_value(entry: Entry<PeerId>) -> Result<JsValue, JsValue> {
    js_value(&WasmEntry::from(entry))
}

fn entries_value(entries: Vec<Entry<PeerId>>) -> Result<JsValue, JsValue> {
    js_value(&entries.into_iter().map(WasmEntry::from).collect::<Vec<_>>())
}

fn page_value(page: ScanPage<PeerId>) -> Result<JsValue, JsValue> {
    js_value(&WasmScanPage {
        entries: page.entries.into_iter().map(WasmEntry::from).collect(),
        next: page.next,
    })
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

/// An open File System in the browser.
#[derive(Debug)]
#[wasm_bindgen]
pub struct FileSystemHandle {
    inner: FileSystem<PeerId>,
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
        let inner = FileSystem::open_browser(root, node_id, Some(valid_peer)).await?;
        Ok(Self { inner })
    }

    /// Opens a browser File System that cannot synchronize.
    #[wasm_bindgen(js_name = openLocal)]
    pub async fn open_local(root: String) -> Result<FileSystemHandle, JsValue> {
        let inner = FileSystem::open_browser_local(root).await?;
        Ok(Self { inner })
    }

    /// Opens an empty File System that ends when it closes. It cannot synchronize.
    #[wasm_bindgen(js_name = inMemory)]
    pub fn in_memory() -> FileSystemHandle {
        Self {
            inner: FileSystem::in_memory(),
        }
    }

    /// Creates a handle for path operations.
    pub fn client(&self) -> FileClientHandle {
        FileClientHandle(self.inner.client())
    }

    #[wasm_bindgen(unchecked_return_type = "Residency")]
    pub async fn residency(&self, path: String) -> Result<String, JsValue> {
        Ok(match self.inner.residency(&path)? {
            Residency::Full => "full".to_owned(),
            Residency::Passthrough => "passthrough".to_owned(),
        })
    }

    #[wasm_bindgen(js_name = setResidency)]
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
        Ok(self.inner.set_residency(&path, residency).await?)
    }

    /// Starts synchronization with one peer.
    ///
    /// # Errors
    ///
    /// Returns an error if the File System is closed or cannot synchronize.
    pub async fn attach(&self, peer: String) -> Result<SyncAttachmentHandle, JsValue> {
        Ok(SyncAttachmentHandle {
            files: self.inner.clone(),
            peer,
            progress: RefCell::new(Some(Progress {
                changes: self.inner.content_changes().await?,
                metadata: self.inner.content_changes().await?,
                local: self.inner.subscribe_metadata_changes()?,
                work: None,
                after: None,
            })),
        })
    }

    /// Observes coalesced local metadata changes. The notification carries no path or
    /// revision, so a lagged listener reconciles again; it is not durable replay.
    ///
    /// # Errors
    ///
    /// Returns an error if the handle is closed.
    #[wasm_bindgen(js_name = watchMetadataChanges)]
    pub fn watch_metadata_changes(
        &self,
        listener: js_sys::Function,
    ) -> Result<MetadataChangeWatch, JsValue> {
        let mut changes = self.inner.subscribe_metadata_changes()?;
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

    /// Rejects new calls of every handle of this File System. The root lock is released
    /// after admitted calls settle.
    pub fn close(&self) {
        self.inner.close();
    }
}

/// Path operations on an open File System.
#[derive(Debug)]
#[wasm_bindgen]
pub struct FileClientHandle(FileClient<PeerId>);

/// Mutations that commit together. One call runs at a time.
#[derive(Debug)]
#[wasm_bindgen]
pub struct FileTransactionHandle(RefCell<Option<FileTransaction<PeerId>>>);

#[wasm_bindgen]
impl FileClientHandle {
    #[wasm_bindgen(unchecked_return_type = "Entry")]
    pub async fn entry(&self, path: String) -> Result<JsValue, JsValue> {
        entry_value(self.0.entry(&path).await?)
    }

    #[wasm_bindgen(js_name = hasContent)]
    pub async fn has_content(&self, path: String) -> Result<bool, JsValue> {
        Ok(self.0.has_content(&path).await?)
    }

    pub async fn read(&self, path: String) -> Result<Vec<u8>, JsValue> {
        Ok(self.0.read(&path).await?)
    }

    #[wasm_bindgen(js_name = createFile, unchecked_return_type = "Entry")]
    pub async fn create_file(&self, path: String) -> Result<JsValue, JsValue> {
        entry_value(self.0.create_file(&path).await?)
    }

    #[wasm_bindgen(unchecked_return_type = "Entry")]
    pub async fn write(&self, path: String, data: Vec<u8>) -> Result<JsValue, JsValue> {
        entry_value(self.0.write(&path, &data).await?)
    }

    #[wasm_bindgen(js_name = writeAt)]
    pub async fn write_at(
        &self,
        path: String,
        expected_revision: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<String, JsValue> {
        Ok(self
            .0
            .write_at(&path, parse_uuid(&expected_revision)?, offset, data.into())
            .await?
            .to_string())
    }

    pub async fn truncate(
        &self,
        path: String,
        expected_revision: String,
        length: u64,
    ) -> Result<String, JsValue> {
        Ok(self
            .0
            .truncate(&path, parse_uuid(&expected_revision)?, length)
            .await?
            .to_string())
    }

    pub async fn append(&self, path: String, data: Vec<u8>) -> Result<(), JsValue> {
        Ok(self.0.append(&path, &data).await?)
    }

    #[wasm_bindgen(js_name = createDir, unchecked_return_type = "Entry")]
    pub async fn create_dir(&self, path: String) -> Result<JsValue, JsValue> {
        entry_value(self.0.create_dir(&path).await?)
    }

    #[wasm_bindgen(unchecked_return_type = "Entry[]")]
    pub async fn list(&self, path: String) -> Result<JsValue, JsValue> {
        entries_value(self.0.list(&path).await?)
    }

    #[wasm_bindgen(unchecked_return_type = "ScanPage")]
    pub async fn scan(
        &self,
        path: String,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<JsValue, JsValue> {
        page_value(self.0.scan(&path, cursor.as_deref(), limit).await?)
    }

    pub async fn delete(&self, path: String) -> Result<(), JsValue> {
        Ok(self.0.delete(&path).await?)
    }

    #[wasm_bindgen(js_name = retireFile)]
    pub async fn retire_file(&self, path: String) -> Result<(), JsValue> {
        Ok(self.0.retire_file(&path).await?)
    }

    pub async fn rename(&self, from: String, to: String) -> Result<(), JsValue> {
        Ok(self.0.rename(&from, &to).await?)
    }

    #[wasm_bindgen(js_name = isDirectory)]
    pub async fn is_directory(&self, path: String) -> Result<bool, JsValue> {
        Ok(self.0.is_directory(&path).await?)
    }

    pub async fn revision(&self, path: String) -> Result<String, JsValue> {
        Ok(self.0.revision(&path).await?.to_string())
    }

    /// Returns the byte length of the current local revision without fetching content.
    #[wasm_bindgen(js_name = localContentLen)]
    pub async fn local_content_len(&self, path: String) -> Result<u64, JsValue> {
        Ok(self.0.local_content_len(&path).await?)
    }

    /// Starts a transaction at the current root revision.
    pub async fn begin(&self) -> Result<FileTransactionHandle, JsValue> {
        let transaction = self.0.transaction().await?;
        Ok(FileTransactionHandle(RefCell::new(Some(transaction))))
    }

    /// Releases this handle.
    pub fn close(self) {}
}

impl FileTransactionHandle {
    /// Takes the transaction for one call, so that no borrow crosses an await.
    fn take(&self) -> Result<FileTransaction<PeerId>, JsValue> {
        self.0
            .borrow_mut()
            .take()
            .ok_or_else(|| js_error("rejected", "transaction is busy or complete"))
    }
}

#[wasm_bindgen]
impl FileTransactionHandle {
    #[wasm_bindgen(unchecked_return_type = "Entry")]
    pub async fn entry(&self, path: String) -> Result<JsValue, JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.entry(&path).await;
        self.0.replace(Some(transaction));
        entry_value(result?)
    }

    #[wasm_bindgen(js_name = hasContent)]
    pub async fn has_content(&self, path: String) -> Result<bool, JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.has_content(&path).await;
        self.0.replace(Some(transaction));
        Ok(result?)
    }

    pub async fn read(&self, path: String) -> Result<Vec<u8>, JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.read(&path).await;
        self.0.replace(Some(transaction));
        Ok(result?)
    }

    #[wasm_bindgen(js_name = createFile, unchecked_return_type = "Entry")]
    pub async fn create_file(&self, path: String) -> Result<JsValue, JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.create_file(&path).await;
        self.0.replace(Some(transaction));
        entry_value(result?)
    }

    #[wasm_bindgen(unchecked_return_type = "Entry")]
    pub async fn write(&self, path: String, data: Vec<u8>) -> Result<JsValue, JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.write(&path, &data).await;
        self.0.replace(Some(transaction));
        entry_value(result?)
    }

    #[wasm_bindgen(js_name = writeAt)]
    pub async fn write_at(
        &self,
        path: String,
        expected_revision: String,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<String, JsValue> {
        let expected_revision = parse_uuid(&expected_revision)?;
        let mut transaction = self.take()?;
        let result = transaction
            .write_at(&path, expected_revision, offset, data.into())
            .await;
        self.0.replace(Some(transaction));
        Ok(result?.to_string())
    }

    pub async fn truncate(
        &self,
        path: String,
        expected_revision: String,
        length: u64,
    ) -> Result<String, JsValue> {
        let expected_revision = parse_uuid(&expected_revision)?;
        let mut transaction = self.take()?;
        let result = transaction.truncate(&path, expected_revision, length).await;
        self.0.replace(Some(transaction));
        Ok(result?.to_string())
    }

    pub async fn append(&self, path: String, data: Vec<u8>) -> Result<(), JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.append(&path, &data).await;
        self.0.replace(Some(transaction));
        Ok(result?)
    }

    #[wasm_bindgen(js_name = createDir, unchecked_return_type = "Entry")]
    pub async fn create_dir(&self, path: String) -> Result<JsValue, JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.create_dir(&path).await;
        self.0.replace(Some(transaction));
        entry_value(result?)
    }

    #[wasm_bindgen(unchecked_return_type = "Entry[]")]
    pub async fn list(&self, path: String) -> Result<JsValue, JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.list(&path).await;
        self.0.replace(Some(transaction));
        entries_value(result?)
    }

    #[wasm_bindgen(unchecked_return_type = "ScanPage")]
    pub async fn scan(
        &self,
        path: String,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<JsValue, JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.scan(&path, cursor.as_deref(), limit).await;
        self.0.replace(Some(transaction));
        page_value(result?)
    }

    pub async fn delete(&self, path: String) -> Result<(), JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.delete(&path).await;
        self.0.replace(Some(transaction));
        Ok(result?)
    }

    #[wasm_bindgen(js_name = retireFile)]
    pub async fn retire_file(&self, path: String) -> Result<(), JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.retire_file(&path).await;
        self.0.replace(Some(transaction));
        Ok(result?)
    }

    pub async fn rename(&self, from: String, to: String) -> Result<(), JsValue> {
        let mut transaction = self.take()?;
        let result = transaction.rename(&from, &to).await;
        self.0.replace(Some(transaction));
        Ok(result?)
    }

    pub async fn commit(&self) -> Result<(), JsValue> {
        let transaction = self.take()?;
        Ok(transaction.commit().await?)
    }

    pub async fn rollback(&self) -> Result<(), JsValue> {
        let transaction = self.take()?;
        Ok(transaction.rollback().await?)
    }

    /// Releases this handle. Discards mutations that did not commit.
    pub fn close(self) {}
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

/// Checkpoints of one attachment and its fence for changes during metadata exchange.
#[derive(Debug)]
struct Progress {
    changes: ContentChanges,
    metadata: ContentChanges,
    local: broadcast::Receiver<()>,
    work: Option<ContentWork<PeerId>>,
    after: Option<String>,
}

/// Synchronization of one File System with one peer. It keeps the progress between
/// connections and does not keep the File System open.
#[derive(Debug)]
#[wasm_bindgen]
pub struct SyncAttachmentHandle {
    files: FileSystem<PeerId>,
    peer: PeerId,
    progress: RefCell<Option<Progress>>,
}

impl SyncAttachmentHandle {
    /// Takes the progress for one call, so that no borrow crosses an await.
    fn take(&self) -> Result<Progress, JsValue> {
        self.progress
            .borrow_mut()
            .take()
            .ok_or_else(|| js_error("rejected", "synchronization attachment is busy"))
    }
}

#[allow(
    clippy::future_not_send,
    reason = "browser JS promises stay on the calling thread"
)]
#[wasm_bindgen]
impl SyncAttachmentHandle {
    /// Exchanges metadata on a dedicated ordered connection and sets a new fence for local
    /// changes. Both peers call this with opposite roles.
    ///
    /// # Errors
    ///
    /// Returns an error if access is denied, a frame is invalid, or storage fails.
    #[wasm_bindgen(js_name = exchangeMetadata)]
    pub async fn exchange_metadata(
        &self,
        frames: FrameTransport,
        initiator: bool,
    ) -> Result<(), JsValue> {
        let mut progress = self.take()?;
        progress.local = progress.local.resubscribe();
        progress.work = None;
        progress.after = None;
        let role = if initiator {
            SyncRole::Initiator
        } else {
            SyncRole::Responder
        };
        let control = frames.control();
        let exchange = self.files.exchange_metadata(
            self.peer.clone(),
            frames,
            control.clone(),
            role,
            Default::default(),
            Some(&mut progress.metadata),
        );
        let result = run_with_deadline(&control, exchange).await;
        self.progress.replace(Some(progress));
        Ok(result?)
    }

    /// Selects the next page of current Content Revisions without reading file bytes.
    ///
    /// # Errors
    ///
    /// Returns an error for unavailable metadata or content storage.
    #[wasm_bindgen(js_name = selectContent, unchecked_return_type = "ContentSelection")]
    pub async fn select_content(&self, verify: bool) -> Result<JsValue, JsValue> {
        let mut progress = self.take()?;
        let result = self.select(&mut progress, verify).await;
        self.progress.replace(Some(progress));
        result
    }

    /// Reports local edits made since the metadata exchange began.
    #[wasm_bindgen(js_name = localChanged)]
    pub fn local_changed(&self) -> Result<bool, JsValue> {
        let mut progress = self.take()?;
        let changed = !matches!(
            progress.local.try_recv(),
            Err(broadcast::error::TryRecvError::Empty)
        );
        self.progress.replace(Some(progress));
        Ok(changed)
    }

    /// Advances only through the selected checkpoint.
    pub fn acknowledge(&self) -> Result<(), JsValue> {
        let mut progress = self.take()?;
        if progress.after.is_none()
            && let Some(work) = progress.work.take()
        {
            progress.changes.acknowledge(&work);
        }
        self.progress.replace(Some(progress));
        Ok(())
    }

    /// Checks whether the selected path still refers to the same Content Revision.
    ///
    /// # Errors
    ///
    /// Returns an error if metadata is unavailable.
    #[wasm_bindgen(js_name = isCurrent)]
    pub async fn is_current(&self, path: String, revision: String) -> Result<bool, JsValue> {
        match self.files.client().revision(&path).await {
            Ok(current) => Ok(Uuid::parse_str(&revision) == Ok(current)),
            Err(Error::NotFound | Error::IsDirectory) => Ok(false),
            Err(error) => Err(SyncError::from(error).into()),
        }
    }

    /// Checks whether a path that the peer requested has content to serve.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid path, a directory, or a storage failure.
    #[wasm_bindgen(js_name = hasContent)]
    pub async fn has_content(&self, path: String) -> Result<bool, JsValue> {
        let stored = self.files.client().has_content(&path).await;
        Ok(stored.map_err(SyncError::from)?)
    }

    /// Fetches the current revision from this exact connection. The peer does not need to
    /// be a listed provider.
    ///
    /// # Errors
    ///
    /// Returns an error if the fetch is denied or the revision cannot be fetched or stored.
    #[wasm_bindgen(js_name = fetchFile)]
    pub async fn fetch_file(&self, path: String, frames: FrameTransport) -> Result<(), JsValue> {
        let control = frames.control();
        let fetch = self
            .files
            .fetch_file(&path, self.peer.clone(), frames, control.clone());
        Ok(run_with_deadline(&control, fetch).await?)
    }

    /// Serves one read-only file session for the selected path.
    ///
    /// # Errors
    ///
    /// Returns an error if the peer is denied, the request fails, or the connection closes early.
    #[wasm_bindgen(js_name = serveFile)]
    pub async fn serve_file(&self, path: String, frames: FrameTransport) -> Result<(), JsValue> {
        let control = frames.control();
        let serve = self
            .files
            .serve_file(&path, self.peer.clone(), frames, control.clone());
        Ok(run_with_deadline(&control, serve).await?)
    }
}

#[allow(
    clippy::future_not_send,
    reason = "browser JS promises stay on the calling thread"
)]
impl SyncAttachmentHandle {
    async fn select(&self, progress: &mut Progress, verify: bool) -> Result<JsValue, JsValue> {
        let mut work = self
            .files
            .content_work_after(&mut progress.changes, verify, progress.after.as_deref())
            .await?;
        let replica = self.files.sync_replica().map_err(SyncError::from)?;
        let access = replica.access().await.map_err(SyncError::from)?;
        let mut files = Vec::with_capacity(work.files.len());
        for entry in &work.files {
            files.push(ContentCandidate {
                path: &entry.path,
                revision: entry.meta.revision,
                has_content: access
                    .has_entry_content(entry)
                    .await
                    .map_err(SyncError::from)?,
            });
        }
        let selection = js_value(&ContentSelection {
            files,
            full: work.full,
            visited: work.visited,
            more: work.next.is_some(),
        })?;
        let first = progress.after.is_none();
        progress.after = work.next.take();
        if first {
            work.files.clear();
            progress.work = Some(work);
        }
        Ok(selection)
    }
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
