#[cfg(not(feature = "std"))]
use alloc::string::String;

use chrono::{DateTime, Utc};

use crate::id::Id;

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "utoipa", derive(utoipa::ToSchema))]
pub struct OAuth2UserConsent {
    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub id: Id,

    #[cfg_attr(feature = "utoipa", schema(value_type = String))]
    pub user_id: Id,

    pub client_id: String,

    pub redirect_uri: String,

    pub scope: String,

    #[serde(with = "chrono::serde::ts_seconds")]
    #[cfg_attr(feature = "utoipa", schema(value_type = i64))]
    pub created_at: DateTime<Utc>,
    #[serde(with = "chrono::serde::ts_seconds")]
    #[cfg_attr(feature = "utoipa", schema(value_type = i64))]
    pub updated_at: DateTime<Utc>,
}
