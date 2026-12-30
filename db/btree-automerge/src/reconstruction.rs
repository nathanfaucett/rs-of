use async_stream::stream;
use automerge::AutoCommit;
use btree::{BTreeError, BTreeRead, BTreeResult};
use futures::{Stream, StreamExt, pin_mut};

use crate::{DocumentChangeKey, document_change_key::DocumentId};

#[derive(Debug, Clone)]
pub struct ReconstructedDocument {
    pub id: DocumentId,
    pub summary: Option<Vec<u8>>,
    pub doc: Option<AutoCommit>,
    pub deltas: usize,
    pub bytes_size: usize,
}

impl ReconstructedDocument {
    #[must_use]
    pub const fn new(id: DocumentId) -> Self {
        Self {
            id,
            summary: None,
            doc: None,
            deltas: 0,
            bytes_size: 0,
        }
    }

    #[must_use]
    pub fn same_id(&self, key: &DocumentChangeKey) -> bool {
        &self.id == key.id()
    }

    /// Applies one stored summary, snapshot, or incremental chunk to this document.
    ///
    /// # Errors
    ///
    /// Returns an error if the chunk cannot be loaded or an incremental precedes a snapshot.
    pub fn apply(&mut self, key: &DocumentChangeKey, data: &[u8]) -> BTreeResult<()> {
        if key.r#type().is_summary() {
            self.summary = Some(data.to_vec());
            return Ok(());
        }
        if let Some(doc) = self.doc.as_mut() {
            doc.load_incremental(data).map_err(BTreeError::custom)?;
        } else if key.r#type().is_snapshot() {
            self.doc
                .replace(AutoCommit::load(data).map_err(BTreeError::custom)?);
        } else {
            return Err(BTreeError::custom(format!(
                "Expected snapshot for document {:x?}, but found incremental",
                key.id()
            )));
        }

        if !key.r#type().is_snapshot() {
            self.deltas += 1;
            self.bytes_size += data.len();
        }

        Ok(())
    }
}

pub struct ReconstructedRangeDocument {
    pub keys: Vec<DocumentChangeKey>,
    pub result: BTreeResult<ReconstructedDocument>,
}

struct PendingDocument {
    document: ReconstructedDocument,
    keys: Vec<DocumentChangeKey>,
    error: Option<BTreeError>,
}

impl PendingDocument {
    fn new(key: DocumentChangeKey, data: &[u8]) -> Self {
        let mut document = ReconstructedDocument::new(key.id().clone());
        let error = document.apply(&key, data).err();
        Self {
            document,
            keys: vec![key],
            error,
        }
    }

    fn apply(&mut self, key: DocumentChangeKey, data: &[u8]) {
        if self.error.is_none()
            && let Err(error) = self.document.apply(&key, data)
        {
            self.error = Some(error);
        }
        self.keys.push(key);
    }

    fn finish(self) -> ReconstructedRangeDocument {
        ReconstructedRangeDocument {
            keys: self.keys,
            result: self.error.map_or_else(|| Ok(self.document), Err),
        }
    }
}

pub fn reconstruct_documents<S>(source: S) -> impl Stream<Item = ReconstructedRangeDocument>
where
    S: Stream<Item = BTreeResult<(DocumentChangeKey, Vec<u8>)>>,
{
    stream!({
        pin_mut!(source);
        let mut pending = None;

        while let Some(item) = source.next().await {
            let (key, data) = match item {
                Ok(item) => item,
                Err(error) => {
                    yield ReconstructedRangeDocument {
                        keys: Vec::new(),
                        result: Err(error),
                    };
                    continue;
                }
            };

            if pending
                .as_ref()
                .is_some_and(|document: &PendingDocument| !document.document.same_id(&key))
            {
                yield pending
                    .take()
                    .expect("pending document is present")
                    .finish();
            }

            match pending.as_mut() {
                Some(document) => document.apply(key, &data),
                None => pending = Some(PendingDocument::new(key, &data)),
            }
        }

        if let Some(document) = pending {
            yield document.finish();
        }
    })
}

pub fn reconstruct_document_values<S>(
    source: S,
) -> impl Stream<Item = BTreeResult<(DocumentId, AutoCommit)>>
where
    S: Stream<Item = BTreeResult<(DocumentChangeKey, Vec<u8>)>>,
{
    stream!({
        let documents = reconstruct_documents(source);
        pin_mut!(documents);

        while let Some(document) = documents.next().await {
            let mut document = document.result?;
            if let Some(doc) = document.doc.take() {
                yield Ok((document.id, doc));
            }
        }
    })
}

/// Reconstructs one document (and optional summary) with its retained incremental record cost.
///
/// # Errors
///
/// Returns an error if range iteration or Automerge chunk decoding fails.
pub async fn reconstruct_document<T>(
    tx: &T,
    key: &DocumentId,
) -> BTreeResult<Option<ReconstructedDocument>>
where
    T: BTreeRead<DocumentChangeKey, Vec<u8>>,
{
    let source = tx.range(DocumentChangeKey::range_for(key));
    let documents = reconstruct_documents(source);
    pin_mut!(documents);

    match documents.next().await {
        Some(document) => document.result.map(Some),
        None => Ok(None),
    }
}
