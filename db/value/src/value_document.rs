//! Automerge mapping for [`Value`]. A derived mapping stores `Blob` as a list with one operation
//! per byte, so `Blob` is one bytes scalar. The other variants keep the derived layout.

use autosurgeon::{
    HydrateError, ReadDoc, Reconcile, Reconciler, bytes::ByteVec, reconcile::MapReconciler,
    reconcile::NoKey,
};

use crate::Value;

struct Bytes<'a>(&'a [u8]);

impl Reconcile for Bytes<'_> {
    type Key<'k> = NoKey;

    fn reconcile<R: Reconciler>(&self, mut reconciler: R) -> Result<(), R::Error> {
        reconciler.bytes(self.0)
    }
}

impl Reconcile for Value {
    type Key<'k> = NoKey;

    fn reconcile<R: Reconciler>(&self, mut reconciler: R) -> Result<(), R::Error> {
        if matches!(self, Self::Null) {
            return reconciler.str("Null");
        }
        let variant = match self {
            Self::Null => "Null",
            Self::Type(_) => "Type",
            Self::Uuid(_) => "Uuid",
            Self::Bool(_) => "Bool",
            Self::Integer(_) => "Integer",
            Self::Float(_) => "Float",
            Self::Text(_) => "Text",
            Self::Json(_) => "Json",
            Self::Blob(_) => "Blob",
        };
        let mut map = reconciler.map()?;
        map.retain(|key, _| key == variant)?;
        match self {
            Self::Null => Ok(()),
            Self::Type(value) => map.put(variant, value),
            Self::Uuid(value) => map.put(variant, value),
            Self::Bool(value) => map.put(variant, value),
            Self::Integer(value) => map.put(variant, value),
            Self::Float(value) => map.put(variant, value),
            Self::Text(value) => map.put(variant, value),
            Self::Json(value) => map.put(variant, value),
            Self::Blob(value) => map.put(variant, Bytes(value)),
        }
    }
}

pub fn hydrate_bytes<D: ReadDoc>(
    document: &D,
    object: &automerge::ObjId,
    property: autosurgeon::Prop<'_>,
) -> Result<Vec<u8>, HydrateError> {
    autosurgeon::hydrate_prop::<_, ByteVec, _, _>(document, object, property).map(Vec::from)
}
