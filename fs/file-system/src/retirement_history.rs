use core::fmt::Display;

use automerge::{
    AutoCommit, Change, ObjType, ScalarValue,
    legacy::{Key, ObjectId, Op, OpId, OpType},
};
use ofdb_kv::{
    SyncConfig, SyncError,
    history::{Message, decode_frame},
};

use crate::{Error, file_system::RETIREMENT_PREFIX};

pub fn validate_retirement_history(frame: &[u8], config: SyncConfig) -> Result<(), Error> {
    let message = decode_frame::<Error>(frame, config).map_err(|error| match error {
        SyncError::FrameTooLarge => Error::SyncFrameTooLarge,
        _ => Error::InvalidSyncFrame(error.to_string()),
    })?;
    // The prefix contains no NUL bytes, so it is identical in the wire Document ID.
    let prefix = RETIREMENT_PREFIX.as_bytes();
    match message {
        Message::Snapshots(items) => {
            for item in items
                .into_iter()
                .filter(|item| item.key.id.starts_with(prefix))
            {
                let mut document = AutoCommit::load(&item.payload).map_err(marker_decode_error)?;
                let changes = document.get_changes(&[]);
                if changes.is_empty() || !changes.iter().all(is_marker_creation) {
                    return Err(invalid_marker());
                }
            }
        }
        Message::Changes(items) => {
            for item in items.into_iter().filter(|item| item.id.starts_with(prefix)) {
                for change in item.changes {
                    let change = Change::from_bytes(change.payload).map_err(marker_decode_error)?;
                    if !is_marker_creation(&change) {
                        return Err(invalid_marker());
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

// KV initializes the document header and the value in separate changes. Only
// these creation operations are allowed; neither can replace or remove an op.
fn is_marker_creation(change: &Change) -> bool {
    if change.len() != 2 || change.seq() != 1 {
        return false;
    }
    let expanded = change.decode();
    let [first, second] = expanded.operations.as_slice() else {
        return false;
    };
    let root = ObjectId::Root;
    match (change.start_op().get(), change.deps()) {
        (1, []) => {
            matches_op(
                first,
                &root,
                "format_version",
                &OpType::Put(ScalarValue::Uint(2)),
            ) && matches_op(
                second,
                &root,
                "tombstone",
                &OpType::Put(ScalarValue::Boolean(false)),
            )
        }
        (3, [_]) => {
            let value_map = ObjectId::Id(OpId::new(3, change.actor_id()));
            matches_op(first, &root, "value", &OpType::Make(ObjType::Map))
                && matches_op(
                    second,
                    &value_map,
                    "Bool",
                    &OpType::Put(ScalarValue::Boolean(true)),
                )
        }
        _ => false,
    }
}

fn matches_op(op: &Op, object: &ObjectId, key: &str, action: &OpType) -> bool {
    !op.insert
        && op.pred.is_empty()
        && &op.obj == object
        && matches!(&op.key, Key::Map(name) if name.as_str() == key)
        && &op.action == action
}

fn invalid_marker() -> Error {
    Error::InvalidSyncFrame("invalid retirement marker history".into())
}

fn marker_decode_error(error: impl Display) -> Error {
    Error::InvalidSyncFrame(format!("invalid retirement marker history: {error}"))
}
