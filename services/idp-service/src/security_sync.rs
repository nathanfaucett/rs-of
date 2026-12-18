#[cfg(not(feature = "std"))]
use alloc::string::String;

use of_model::{id::Id, idp::contract::jwk_public::JwkPublic};

use crate::oauth2::verifing_key_from_jwt;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PublicSecurityTable {
    Users,
    Applications,
    Clients,
    Keys,
    Consents,
    AuthorizationCodes,
    RefreshTokens,
    Roles,
    Permissions,
    RolePermissions,
    ApplicationUserRoles,
    AdministratorProvisioning,
}

impl PublicSecurityTable {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Users => "users",
            Self::Applications => "applications",
            Self::Clients => "clients",
            Self::Keys => "keys",
            Self::Consents => "oauth2_user_consents",
            Self::AuthorizationCodes => "oauth2_authorization_codes",
            Self::RefreshTokens => "oauth2_refresh_tokens",
            Self::Roles => "roles",
            Self::Permissions => "permissions",
            Self::RolePermissions => "role_permissions",
            Self::ApplicationUserRoles => "application_user_roles",
            Self::AdministratorProvisioning => "administrator_provisioning",
        }
    }

    /// This is a projection contract, not permission to export opaque whole-row CRDT state.
    #[allow(
        clippy::too_many_lines,
        reason = "the public projection schema is deliberately exhaustive in one contract"
    )]
    #[must_use]
    pub const fn columns(self) -> &'static [&'static str] {
        match self {
            Self::Roles | Self::Permissions => &[
                "id",
                "application_id",
                "name",
                "description",
                "created_at",
                "updated_at",
            ],
            Self::AdministratorProvisioning => &["name", "user_id", "actions"],
            Self::RolePermissions => &[
                "id",
                "role_id",
                "permission_id",
                "revoked_at",
                "created_at",
                "updated_at",
            ],
            Self::ApplicationUserRoles => &[
                "id",
                "user_id",
                "application_id",
                "role_id",
                "revoked_at",
                "created_at",
                "updated_at",
            ],
            Self::Users => &[
                "id",
                "handle",
                "name",
                "given_name",
                "family_name",
                "middle_name",
                "nickname",
                "profile",
                "picture",
                "website",
                "sex",
                "birthdate",
                "zoneinfo",
                "locale",
                "created_at",
                "updated_at",
                "mfa_totp_secret",
                "mfa_webauthn_credentials",
                "blocked",
                "blocked_at",
                "blocked_by",
            ],
            Self::Applications => &[
                "id",
                "name",
                "uri",
                "description",
                "created_at",
                "updated_at",
            ],
            Self::Clients => &[
                "id",
                "application_id",
                "client_id",
                "secret_revision",
                "client_id_issued_at",
                "client_secret_expires_at",
                "client_name",
                "client_uri",
                "redirect_uris",
                "client_type",
                "profile",
                "token_endpoint_auth_method",
                "allowed_grant_types",
                "response_types",
                "allowed_scopes",
                "allowed_audiences",
                "logo_uri",
                "contacts",
                "terms_of_service_uri",
                "policy_uri",
                "software_statement",
                "software_id",
                "software_version",
                "revoked_at",
                "created_at",
                "updated_at",
            ],
            Self::Keys => &[
                "id",
                "parent_id",
                "entity_type",
                "entity_id",
                "derivation_path",
                "derivation_index",
                "hardened",
                "name",
                "revoked_at",
                "expires_at",
                "created_at",
                "updated_at",
                "public_jwk",
            ],
            Self::Consents => &[
                "id",
                "user_id",
                "client_id",
                "redirect_uri",
                "scope",
                "authorization_details",
                "revoked_at",
                "created_at",
                "updated_at",
            ],
            Self::AuthorizationCodes => &[
                "id",
                "code_hash",
                "client_id",
                "user_id",
                "key_id",
                "redirect_uri",
                "scopes",
                "resource",
                "authorization_details",
                "code_challenge",
                "code_challenge_method",
                "nonce",
                "expires_at",
                "consumed_at",
                "created_at",
                "updated_at",
            ],
            Self::RefreshTokens => &[
                "id",
                "token_hash",
                "client_id",
                "user_id",
                "scopes",
                "resource",
                "authorization_details",
                "expires_at",
                "consumed_at",
                "revoked_at",
                "created_at",
                "updated_at",
            ],
        }
    }

    fn nullable(self, column: &str) -> bool {
        if self == Self::AdministratorProvisioning
            || column == "id"
            || (matches!(self, Self::Roles | Self::Permissions) && column != "description")
            || matches!((self, column), (Self::Users, "created_at"))
        {
            return false;
        }
        match self {
            Self::Keys => column != "derivation_index",
            _ => true,
        }
    }

    fn permits_value(self, column: &str, value: &serde_json::Value) -> bool {
        if value.is_null() {
            return self.nullable(column);
        }
        if matches!(column, "mfa_totp_secret" | "mfa_webauthn_credentials") {
            return false;
        }
        if column == "public_jwk" {
            return value.as_str().is_some_and(permits_public_jwk);
        }
        if matches!(column, "code_hash" | "token_hash") {
            return value.as_str().is_some_and(|hash| {
                hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            });
        }
        let uuid = matches!(
            column,
            "id" | "blocked_by"
                | "secret_revision"
                | "parent_id"
                | "entity_id"
                | "application_id"
                | "user_id"
                | "key_id"
                | "role_id"
                | "permission_id"
        ) || (column == "client_id"
            && matches!(self, Self::AuthorizationCodes | Self::RefreshTokens));
        if uuid {
            return value
                .as_str()
                .and_then(|text| Id::parse_str(text).ok())
                .is_some_and(|id| {
                    let installation_scope = column == "application_id"
                        && matches!(
                            self,
                            Self::Roles | Self::Permissions | Self::ApplicationUserRoles
                        );
                    let generated_key = matches!(column, "role_id" | "permission_id")
                        || (column == "id" && self != Self::Users);
                    (installation_scope || !id.is_nil())
                        && (!generated_key || id.get_version_num() == 7)
                });
        }
        let integer = matches!(
            column,
            "blocked"
                | "sex"
                | "entity_type"
                | "derivation_index"
                | "hardened"
                | "client_type"
                | "token_endpoint_auth_method"
                | "code_challenge_method"
        ) || column.ends_with("_at")
            || (self == Self::Clients && column == "profile");
        if integer {
            value.as_i64().is_some()
        } else {
            value.is_string()
        }
    }

    /// Check disclosure safety of an assignment or schema default, not complete-row validity.
    #[cfg(feature = "ofdb")]
    #[must_use]
    pub fn permits_historical_value(self, column: &str, value: &ofdb_sql::Value) -> bool {
        if !self.columns().contains(&column) {
            return false;
        }
        let value = match value {
            ofdb_sql::Value::Null => return true,
            ofdb_sql::Value::Text(text) => serde_json::Value::String(text.clone()),
            ofdb_sql::Value::Uuid(id) => serde_json::Value::String(id.to_string()),
            ofdb_sql::Value::Integer(value) => serde_json::Value::Number((*value).into()),
            _ => return false,
        };
        self.permits_value(column, &value)
    }

    /// Validate a complete SQL-shaped public projection, not provenance or import authorization.
    #[must_use]
    pub fn permits_record(self, record: &serde_json::Map<String, serde_json::Value>) -> bool {
        !(record.len() != self.columns().len()
            || self.columns().iter().any(|column| {
                record
                    .get(*column)
                    .is_none_or(|value| !self.permits_value(column, value))
            }))
    }
}

fn permits_public_jwk(text: &str) -> bool {
    let Ok(decoded) = serde_json::from_str::<serde_json::Value>(text) else {
        return false;
    };
    let Some(public) = decoded.as_object() else {
        return false;
    };
    public
        .keys()
        .all(|field| ["kid", "use", "alg", "kty", "crv", "x", "y"].contains(&field.as_str()))
        && serde_json::from_str::<JwkPublic>(text)
            .is_ok_and(|jwk| verifing_key_from_jwt(&jwk).is_ok())
}

pub const PUBLIC_IDENTITY_POLICY_TABLES: &[PublicSecurityTable] = &[
    PublicSecurityTable::Roles,
    PublicSecurityTable::Permissions,
    PublicSecurityTable::RolePermissions,
    PublicSecurityTable::ApplicationUserRoles,
    PublicSecurityTable::AdministratorProvisioning,
];

pub const IDP_TABLES: &[PublicSecurityTable] = {
    use PublicSecurityTable as T;
    &[
        T::Users,
        T::Applications,
        T::Clients,
        T::Keys,
        T::Consents,
        T::AuthorizationCodes,
        T::RefreshTokens,
    ]
};

#[cfg(test)]
pub fn public_security_tables() -> impl Iterator<Item = PublicSecurityTable> {
    IDP_TABLES
        .iter()
        .chain(PUBLIC_IDENTITY_POLICY_TABLES)
        .copied()
}

#[cfg(feature = "ofdb")]
/// Validate the existing Management policy history projection.
///
/// # Errors
///
/// Returns an error for a non-public candidate.
pub fn validate_identity_policy_candidate(
    view: &ofdb_sql::SyncCandidateView,
) -> Result<(), String> {
    validate_candidate(PUBLIC_IDENTITY_POLICY_TABLES, view)
}

#[cfg(feature = "ofdb")]
pub fn validate_candidate(
    tables: &[PublicSecurityTable],
    view: &ofdb_sql::SyncCandidateView,
) -> Result<(), String> {
    for table in &view.tables {
        let public = tables
            .iter()
            .find(|public| public.name() == table.name)
            .ok_or_else(invalid)?;
        if table.columns.len() != public.columns().len()
            || table
                .columns
                .iter()
                .any(|column| !public.columns().contains(&column.as_str()))
        {
            return Err(invalid());
        }
        for row in &table.rows {
            if row.deleted {
                continue;
            }
            if row.row.values.len() != table.columns.len() {
                return Err(invalid());
            }
            for (column, value) in table.columns.iter().zip(&row.row.values) {
                if !public.permits_historical_value(column, value) {
                    return Err(format!(
                        "invalid public security historical value: {}.{column}",
                        table.name
                    ));
                }
            }
            for (column, values) in &row.conflicts {
                if values
                    .iter()
                    .any(|value| !public.permits_historical_value(column, value))
                {
                    return Err("invalid public security historical value".into());
                }
            }
        }
    }
    Ok(())
}

#[cfg(feature = "ofdb")]
fn invalid() -> String {
    "invalid public security candidate".into()
}

#[cfg(test)]
mod tests {
    use super::PublicSecurityTable;
    #[cfg(feature = "ofdb")]
    use super::public_security_tables;
    #[cfg(feature = "ofdb")]
    use crate::ofdb::up;
    #[cfg(not(feature = "std"))]
    use alloc::string::String;
    #[cfg(feature = "ofdb")]
    use of_model::id::Id;
    #[cfg(feature = "ofdb")]
    use ofdb_sql::Database;
    #[cfg(feature = "ofdb")]
    use std::sync::Arc;

    #[test]
    fn public_identity_history_excludes_management_devices_and_local_enrollments() {
        for table in super::public_security_tables() {
            assert_ne!(table.name(), "devices");
            assert_ne!(table.name(), "local_device_enrollments");
        }
    }

    #[cfg(feature = "ofdb")]
    #[test]
    fn historical_consent_client_id_is_public_oauth_text_not_internal_uuid() {
        assert!(
            PublicSecurityTable::Consents.permits_historical_value(
                "client_id",
                &ofdb_sql::Value::Text("human-client".into())
            )
        );
        for table in [
            PublicSecurityTable::AuthorizationCodes,
            PublicSecurityTable::RefreshTokens,
        ] {
            assert!(!table.permits_historical_value(
                "client_id",
                &ofdb_sql::Value::Text("human-client".into())
            ));
        }
    }

    #[cfg(feature = "ofdb")]
    #[test]
    fn historical_values_reject_private_jwks_and_raw_grants() {
        let public = serde_json::json!({"kid": "node-key", "use": "sig", "alg": "ES256K", "kty": "Ec", "crv": "secp256k1",
            "x": "eb5mfvncu6xVoGKVzocLBwKb/NstzijZWfKBWxb4F5g", "y": "SDradyajxGVdpPv8DhEIqP0XtEimhVQZnEfQj/sQ1Lg"});
        for table in [PublicSecurityTable::Keys] {
            assert!(table.permits_historical_value(
                "public_jwk",
                &ofdb_sql::Value::Text(public.to_string())
            ));
            for field in ["d", "private_key", "secret", "p", "q", "k"] {
                let mut private = public.clone();
                private[field] = serde_json::json!("confidential-material");
                assert!(
                    !table.permits_historical_value(
                        "public_jwk",
                        &ofdb_sql::Value::Text(private.to_string())
                    ),
                    "private field {field}"
                );
            }
            let mut invalid_point = public.clone();
            invalid_point["x"] = serde_json::json!("not-a-point");
            assert!(!table.permits_historical_value(
                "public_jwk",
                &ofdb_sql::Value::Text(invalid_point.to_string())
            ));
            assert!(!table.permits_historical_value(
                "public_jwk",
                &ofdb_sql::Value::Text(alloc::format!("{public} trailing-secret"))
            ));
            assert!(!table.permits_historical_value(
                "public_jwk",
                &ofdb_sql::Value::Text(alloc::format!(
                    "{{\"x\":\"hidden-secret\",{}",
                    &public.to_string()[1..]
                ))
            ));
            assert!(!table.permits_historical_value("private_key", &ofdb_sql::Value::Null));
        }
        assert!(
            PublicSecurityTable::Keys
                .permits_historical_value("public_jwk", &ofdb_sql::Value::Null)
        );
        for (table, column) in [
            (PublicSecurityTable::AuthorizationCodes, "code_hash"),
            (PublicSecurityTable::RefreshTokens, "token_hash"),
        ] {
            assert!(table.permits_historical_value(column, &ofdb_sql::Value::Text("a".repeat(64))));
            for raw in ["raw-bearer", &"a".repeat(63), &"g".repeat(64)] {
                assert!(
                    !table.permits_historical_value(column, &ofdb_sql::Value::Text(raw.into()))
                );
            }
            assert!(!table.permits_historical_value(column, &ofdb_sql::Value::Integer(1)));
        }
    }

    #[test]
    fn public_domain_ids_need_not_be_uuid_v7() {
        let domain_id = serde_json::json!("01900000-0000-5000-8000-000000000001");
        let table = PublicSecurityTable::Users;
        let mut record: serde_json::Map<_, _> = table
            .columns()
            .iter()
            .map(|column| ((*column).into(), serde_json::Value::Null))
            .collect();
        record.insert("id".into(), domain_id);
        record.insert("created_at".into(), serde_json::json!(1));
        assert!(table.permits_record(&record), "{table:?} domain ID");
        record.insert(
            "id".into(),
            serde_json::json!("00000000-0000-0000-0000-000000000000"),
        );
        assert!(!table.permits_record(&record), "{table:?} nil ID");
    }

    #[test]
    fn projections_require_complete_typed_records() {
        let table = PublicSecurityTable::Users;
        let mut record: serde_json::Map<String, serde_json::Value> = table
            .columns()
            .iter()
            .map(|column| ((*column).into(), serde_json::Value::Null))
            .collect();
        record.insert(
            "id".into(),
            serde_json::json!("01900000-0000-7000-8000-000000000001"),
        );
        record.insert("created_at".into(), serde_json::json!(1));
        assert!(table.permits_record(&record), "complete SQL projection");
        for column in table.columns() {
            let mut incomplete = record.clone();
            incomplete.remove(*column);
            assert!(
                !table.permits_record(&incomplete),
                "missing {column} must not implicitly erase state"
            );
        }
        for (column, value) in [
            ("id", serde_json::Value::Null),
            ("id", serde_json::json!("not-a-uuid")),
            ("created_at", serde_json::json!("1")),
            ("created_at", serde_json::json!(1.5)),
            ("name", serde_json::json!({"password": "secret"})),
        ] {
            let mut malformed = record.clone();
            malformed.insert(column.into(), value);
            assert!(
                !table.permits_record(&malformed),
                "invalid type for {column}"
            );
        }
    }

    #[cfg(feature = "ofdb")]
    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "complex test validating all security table projections"
    )]
    async fn projections_match_query_columns_and_validate_record_types() {
        let engine = Arc::new(Database::in_memory());
        up(&engine.client())
            .await
            .expect("initialize actual schema");
        db::ofdb::initialize(
            &engine.client(),
            include_str!("../../management-service/src/ofdb/schema.sql"),
        )
        .await
        .expect("initialize Management policy schema");
        let public = serde_json::json!({"kid": Id::now_v7(), "use": "sig", "alg": "ES256K", "kty": "Ec", "crv": "secp256k1",
            "x": "eb5mfvncu6xVoGKVzocLBwKb/NstzijZWfKBWxb4F5g", "y": "SDradyajxGVdpPv8DhEIqP0XtEimhVQZnEfQj/sQ1Lg"});
        for table in public_security_tables() {
            let schema = engine
                .client()
                .translate_and_execute(
                    &format!("SELECT * FROM {}", table.name()),
                    &ofdb_sql::SqlTranslator,
                )
                .await
                .expect("public table query")
                .remove(0);
            let mut record = serde_json::Map::new();
            for column in &schema.columns {
                if column.name == "client_secret_hash" {
                    continue;
                }
                assert!(
                    table.columns().contains(&column.name.as_str()),
                    "{table:?} missing actual column {}",
                    column.name
                );
                let value = if matches!(
                    column.name.as_str(),
                    "mfa_totp_secret" | "mfa_webauthn_credentials"
                ) {
                    serde_json::Value::Null
                } else if matches!(
                    column.name.as_str(),
                    "id" | "blocked_by" | "secret_revision"
                ) || column.name.ends_with("_id")
                    && !["installation_id", "endpoint_id", "software_id"]
                        .contains(&column.name.as_str())
                    && !(column.name == "client_id" && table == PublicSecurityTable::Clients)
                {
                    serde_json::json!(Id::now_v7())
                } else if column.name.ends_with("_at")
                    || [
                        "blocked",
                        "sex",
                        "entity_type",
                        "derivation_index",
                        "hardened",
                        "client_type",
                        "token_endpoint_auth_method",
                        "code_challenge_method",
                    ]
                    .contains(&column.name.as_str())
                    || (table == PublicSecurityTable::Clients && column.name == "profile")
                {
                    serde_json::json!(1)
                } else {
                    serde_json::json!("fixture")
                };
                record.insert(column.name.clone(), value);
            }
            assert_eq!(
                record.len(),
                table.columns().len(),
                "no invented projection columns"
            );
            for hash in ["code_hash", "token_hash"] {
                if record.contains_key(hash) {
                    record.insert(hash.into(), serde_json::json!("a".repeat(64)));
                }
            }
            if record.contains_key("public_jwk") {
                record.insert(
                    "public_jwk".into(),
                    serde_json::json!(serde_json::to_string(&public).expect("SQL JWK text")),
                );
            }
            assert!(
                table.permits_record(&record),
                "complete schema-shaped {table:?} projection"
            );
            for column in table.columns() {
                let mut missing = record.clone();
                missing.remove(*column);
                assert!(
                    !table.permits_record(&missing),
                    "{table:?} requires {column} even when SQL-nullable"
                );
            }
            for forbidden in [
                "password",
                "secret_hash",
                "client_secret",
                "client_secret_hash",
                "enrollment_code_hash",
                "device_code",
                "code",
                "token",
                "private_key",
                "d",
            ] {
                let mut injected = record.clone();
                injected.insert(forbidden.into(), serde_json::json!("secret"));
                assert!(
                    !table.permits_record(&injected),
                    "{table:?} must not project {forbidden}"
                );
            }
            for hash in ["code_hash", "token_hash"] {
                if record.contains_key(hash) {
                    let mut raw = record.clone();
                    raw.insert(hash.into(), serde_json::json!("raw-grant"));
                    assert!(
                        !table.permits_record(&raw),
                        "raw grant is not hashed lifecycle data"
                    );
                }
            }
            for column in &schema.columns {
                if !record.contains_key(&column.name) {
                    continue;
                }
                let mut wrong = record.clone();
                wrong.insert(column.name.clone(), serde_json::json!(false));
                assert!(
                    !table.permits_record(&wrong),
                    "{table:?} accepts wrong type for {}",
                    column.name
                );
            }
        }
    }
}
