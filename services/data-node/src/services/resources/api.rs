use file_system::Residency;
use of_model::{
    id::Id,
    server::storage::{
        residency::ResidencyMode,
        sql::{SqlResponse, SqlStatement},
    },
    storage::{
        contract::{request::StorageRequest, response::StorageResponse},
        database_resource::DatabaseResource,
        resource_catalog::ResourceKind,
    },
};
use ofdb_sql::history::{HistoryPublication, HistoryRevision};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use storage_service::{MemberRole, ResourceGrant, ResourceOwner};
use uuid::Uuid;

/// One operation that needs no session. Storage resolves the User's access first.
pub trait Call: Into<Operation> {
    type Reply: DeserializeOwned + Serialize;
}

macro_rules! calls {
    ($($name:ident { $($field:ident: $kind:ty),* $(,)? } -> $reply:ty;)*) => {
        $(
            #[derive(Debug, Deserialize, Serialize)]
            pub struct $name { $(pub $field: $kind,)* }

            impl Call for $name {
                type Reply = $reply;
            }

            impl From<$name> for Operation {
                fn from(call: $name) -> Self {
                    Self::$name(call)
                }
            }
        )*

        #[derive(Debug, Deserialize, Serialize)]
        pub enum Operation { $($name($name),)* }
    };
}

calls! {
    // Resource catalog
    Resolve { kind: ResourceKind, id: Id, application_id: Id, caller: String } -> Option<Resolved>;
    Create { owner: ResourceOwner, kind: ResourceKind, name: Option<String> } -> DatabaseResource;
    Ensure { owner: ResourceOwner, kind: ResourceKind, key: String, name: Option<String> } -> DatabaseResource;
    FindByCreationKey { owner: ResourceOwner, key: String } -> Option<DatabaseResource>;
    List { owner: ResourceOwner, kind: ResourceKind } -> Vec<DatabaseResource>;
    Delete { owner: ResourceOwner, kind: ResourceKind, id: Id } -> bool;
    Watermark { owner: ResourceOwner, kind: ResourceKind, id: Id } -> Option<String>;
    GetResidency { owner: ResourceOwner, id: Id } -> ResidencyMode;
    Files { owner: ResourceOwner, id: Id, request: StorageRequest } -> StorageResponse;
    // Resource Grants
    PutGrant { application_id: Id, kind: ResourceKind, id: Id, grant: ResourceGrant } -> ();
    GetGrant { application_id: Id, kind: ResourceKind, id: Id, member: String } -> Option<ResourceGrant>;
    GrantsOnResource { application_id: Id, kind: ResourceKind, id: Id } -> Vec<ResourceGrant>;
    GrantsToMember { application_id: Id, kind: ResourceKind, member: String } -> Vec<(Id, ResourceGrant)>;
    SubmitGrantKey { application_id: Id, kind: ResourceKind, id: Id, member: String, key: Vec<u8> } -> bool;
    WrapGrant { application_id: Id, kind: ResourceKind, id: Id, member: String, key: Vec<u8> } -> bool;
    ClaimGrant { application_id: Id, kind: ResourceKind, id: Id, member: String } -> bool;
    RemoveGrant { application_id: Id, kind: ResourceKind, id: Id, member: String } -> ();
}

/// A live Resource. The owner has no member role.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Resolved {
    pub owner: ResourceOwner,
    pub role: Option<MemberRole>,
    pub name: Option<String>,
}

/// Opens a session on one Resource with the operations that Storage allows.
#[derive(Debug, Deserialize, Serialize)]
pub struct Open {
    pub owner: ResourceOwner,
    pub id: Id,
    pub read: bool,
    pub write: bool,
    pub session: Session,
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Session {
    SqlExchange,
    SqlFirstUpload,
    /// Sends history. `since` is the watermark of the caller's last pull.
    SqlPull {
        since: Option<String>,
    },
    SqlPublish(HistoryPublication),
    /// Reads the receipt of a publication whose acknowledgement was lost.
    SqlReceipt(HistoryPublication),
    /// Settles a publication: it is applied, or it can never apply.
    SqlSettle(HistoryPublication),
    SqlExecute(Vec<SqlStatement>),
    /// Only the User who received a checkpoint can continue from it.
    FileMetadata {
        caller: String,
        checkpoint: Option<Uuid>,
    },
    FileUpload {
        path: String,
    },
    FileDownload {
        path: String,
    },
    SetResidency(ResidencyMode),
}

impl Session {
    /// The operations that this session performs, as (read, write).
    pub(super) const fn needs(&self) -> (bool, bool) {
        match self {
            Self::SqlPull { .. } | Self::FileDownload { .. } => (true, false),
            // A statement batch states its own operations after it is parsed.
            Self::SqlExecute(_) => (false, false),
            Self::SetResidency(_) => (false, true),
            _ => (true, true),
        }
    }
}

#[derive(Debug, Deserialize, Serialize)]
pub enum Done {
    Finished,
    Pulled {
        revision: HistoryRevision,
        watermark: Option<String>,
    },
    Published {
        receipt: Option<HistoryPublication>,
        watermark: Option<String>,
    },
    Receipt(bool),
    Executed(SqlResponse),
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Failure {
    /// The operations are not allowed, or Storage withdrew the User's access.
    Denied,
    NotFound,
    /// The Node cannot use its copy of the Resource now.
    Unavailable,
    /// The Resource's local copy is being removed.
    Fenced,
    Malformed,
    ContentMismatch,
    Invalid,
    TooLarge,
    DestinationHasHistory,
    DestinationChanged,
    PublicationAlreadyUsed,
    ExecutionFailed,
    /// The value type of a query result has no public representation.
    UnsupportedValue,
    Failed,
}

pub(super) const fn residency(mode: ResidencyMode) -> Residency {
    match mode {
        ResidencyMode::Full => Residency::Full,
        ResidencyMode::Passthrough => Residency::Passthrough,
    }
}
