//! WebAssembly surface for the File System.
//!
//! Every operation is asynchronous and returns a promise. Synchronization uses dedicated
//! ordered-frame transports with an explicit activity callback.

use std::cell::RefCell;

use serde::Serialize;
use uuid::Uuid;
use wasm_bindgen::prelude::*;

use crate::browser_sync::FrameTransport;
use crate::{
    Entry, Error, FileEntryMeta, FileSystem, Residency, ScanPage, exchange_ordered_metadata,
    fetch_ordered_file, serve_ordered_file, sync::ordered::fetch_ordered_file_from_provider,
};
impl From<Error> for JsValue {
    fn from(error: Error) -> JsValue {
        JsError::new(&error.to_string()).into()
    }
}

fn error_value(error: Error) -> JsValue {
    error.into()
}

fn json_error(context: &str, error: impl std::fmt::Display) -> JsValue {
    JsError::new(&format!("{context}: {error}")).into()
}

fn js_value(value: &impl Serialize) -> Result<JsValue, JsValue> {
    serde_wasm_bindgen::to_value(value).map_err(|error| json_error("serialization failed", error))
}

/// Peer identifier type for the browser surface.
pub type PeerId = String;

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
            .ok_or_else(|| JsError::new("filesystem is closed").into())
    }
}

#[wasm_bindgen]
impl FileSystemHandle {
    /// Opens a browser File System rooted at `root` for one peer.
    pub async fn open(root: String, node_id: Option<String>) -> Result<FileSystemHandle, JsValue> {
        let node_id = node_id.unwrap_or_else(|| "local".to_owned());
        let file_system = FileSystem::open_browser(root, node_id)
            .await
            .map_err(error_value)?;
        Ok(Self {
            inner: RefCell::new(Some(file_system)),
        })
    }

    pub async fn residency(&self, path: String) -> Result<String, JsValue> {
        let file_system = self.borrowed()?;
        Ok(match file_system.residency(&path).map_err(error_value)? {
            Residency::Full => "full".to_owned(),
            Residency::Passthrough => "passthrough".to_owned(),
        })
    }

    pub async fn set_residency(&self, path: String, residency: String) -> Result<(), JsValue> {
        let residency = match residency.as_str() {
            "full" => Residency::Full,
            "passthrough" => Residency::Passthrough,
            other => return Err(JsError::new(&format!("unknown residency {other}")).into()),
        };
        let file_system = self.borrowed()?;
        file_system
            .set_residency(&path, residency)
            .await
            .map_err(error_value)
    }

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

    pub async fn append(&self, path: String, data: Vec<u8>) -> Result<(), JsValue> {
        let file_system = self.borrowed()?;
        file_system.append(&path, &data).await.map_err(error_value)
    }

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

    pub async fn rename(&self, from: String, to: String) -> Result<(), JsValue> {
        let file_system = self.borrowed()?;
        file_system.rename(&from, &to).await.map_err(error_value)
    }

    /// Checks whether the current file revision is stored locally without reading its bytes.
    ///
    /// # Errors
    ///
    /// Returns an error if the handle is closed, the path is not a file, or storage fails.
    pub async fn has_content(&self, path: String) -> Result<bool, JsValue> {
        self.borrowed()?
            .has_content(&path)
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
        let control = frames.control();
        let role = if initiator {
            ofdb_kv::SyncRole::Initiator
        } else {
            ofdb_kv::SyncRole::Responder
        };
        exchange_ordered_metadata(
            &self.borrowed()?,
            peer,
            frames,
            control,
            role,
            Default::default(),
        )
        .await
        .map_err(error_value)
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
        fetch_ordered_file_from_provider(&self.borrowed()?, &path, peer, frames, control)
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
        fetch_ordered_file(&self.borrowed()?, &path, peer, frames, control)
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
        serve_ordered_file(&self.borrowed()?, &path, peer, frames, control)
            .await
            .map_err(error_value)
    }

    /// Closes this filesystem, releasing its exclusive ownership lock.
    pub fn close(&self) {
        self.inner.borrow_mut().take();
    }
}

fn parse_uuid(value: &str) -> Result<Uuid, JsValue> {
    Uuid::parse_str(value).map_err(|error| json_error("invalid revision", error))
}
