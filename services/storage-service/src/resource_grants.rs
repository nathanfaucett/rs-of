use std::io;

use of_model::{id::Id, storage::resource_catalog::ResourceKind};
use ofdb_sql::{Client, QueryParams, Row, Value, decode};
use serde::{Deserialize, Serialize};

use crate::persistence::{error, run};

pub const MAX_WRAPPED_KEY_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum MemberRole {
    ReadOnly,
    ReadWrite,
}

/// Invite lifecycle of one grant.
///
/// `Pending` carries no key material, `Keyed` carries the member public key,
/// `Ready` carries the wrapped vault key, and `Claimed` is the accepted state.
/// Revocation deletes the grant from every state.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum GrantState {
    Pending,
    Keyed,
    Ready,
    Claimed,
}

impl GrantState {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Keyed => "keyed",
            Self::Ready => "ready",
            Self::Claimed => "claimed",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ResourceGrant {
    pub member_subject: String,
    pub role: MemberRole,
    pub public_key: Vec<u8>,
    pub wrapped_key: Vec<u8>,
    pub state: GrantState,
}

#[derive(Debug)]
pub struct ResourceGrants {
    client: Client,
}

impl ResourceGrants {
    #[must_use]
    pub const fn new(client: Client) -> Self {
        Self { client }
    }

    /// Stores or replaces one grant. Both keys are binary; no text decoding applies.
    ///
    /// # Errors
    /// Returns an error for a catalog write failure.
    pub fn put(
        &self,
        application: Id,
        kind: ResourceKind,
        id: Id,
        grant: &ResourceGrant,
    ) -> io::Result<()> {
        let mut values = grant_key(application, kind, id, &grant.member_subject);
        values.insert(
            0,
            Value::Text(format!(
                "{application}:{kind}:{id}:{}",
                grant.member_subject
            )),
        );
        values.extend([
            Value::Bool(grant.role == MemberRole::ReadWrite),
            Value::Blob(grant.public_key.clone()),
            Value::Blob(grant.wrapped_key.clone()),
            Value::Text(grant.state.as_str().to_string()),
        ]);
        run(async {
            self.client.execute_sql(
                "INSERT INTO resource_grants (id, application_id, kind, resource_id, member_subject, can_write, public_key, wrapped_key, state) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) ON CONFLICT (id) DO UPDATE SET can_write = $6, public_key = $7, wrapped_key = $8, state = $9",
                Some(&QueryParams::Positional(values)),
            ).await.map_err(error)?;
            Ok(())
        })
    }

    /// Reads one grant without checking permissions or Resource lifecycle.
    ///
    /// # Errors
    /// Returns an error if the grant cannot be read.
    pub fn get(
        &self,
        application: Id,
        kind: ResourceKind,
        id: Id,
        subject: &str,
    ) -> io::Result<Option<ResourceGrant>> {
        run(async {
            let results = self.client.execute_sql(
                "SELECT member_subject, can_write, public_key, wrapped_key, state FROM resource_grants WHERE application_id = $1 AND kind = $2 AND resource_id = $3 AND member_subject = $4",
                Some(&QueryParams::Positional(grant_key(application, kind, id, subject))),
            ).await.map_err(error)?;
            results[0].rows.first().map(decode_grant).transpose()
        })
    }

    /// Lists the grants for one Resource, without checking its lifecycle.
    ///
    /// # Errors
    /// Returns an error if the grants cannot be read.
    pub fn for_resource(
        &self,
        application: Id,
        kind: ResourceKind,
        id: Id,
    ) -> io::Result<Vec<ResourceGrant>> {
        run(async {
            let results = self.client.execute_sql(
                "SELECT member_subject, can_write, public_key, wrapped_key, state FROM resource_grants WHERE application_id = $1 AND kind = $2 AND resource_id = $3 ORDER BY member_subject",
                Some(&QueryParams::Positional(vec![Value::Uuid(application), Value::Text(kind.to_string()), Value::Uuid(id)])),
            ).await.map_err(error)?;
            results[0].rows.iter().map(decode_grant).collect()
        })
    }

    /// Lists grants for one member, without checking Resource lifecycle.
    ///
    /// # Errors
    /// Returns an error if the grants cannot be read.
    pub fn for_member(
        &self,
        application: Id,
        kind: ResourceKind,
        subject: &str,
    ) -> io::Result<Vec<(Id, ResourceGrant)>> {
        run(async {
            let results = self.client.execute_sql(
                "SELECT member_subject, can_write, public_key, wrapped_key, state, resource_id FROM resource_grants WHERE application_id = $1 AND kind = $2 AND member_subject = $3 ORDER BY resource_id",
                Some(&QueryParams::Positional(vec![Value::Uuid(application), Value::Text(kind.to_string()), Value::Text(subject.into())])),
            ).await.map_err(error)?;
            results[0]
                .rows
                .iter()
                .map(|row| {
                    Ok((
                        decode(&row.values[5], "resource_id").map_err(error)?,
                        decode_grant(row)?,
                    ))
                })
                .collect()
        })
    }

    /// Binds the member public key to its own grant and moves it to `Keyed`.
    ///
    /// A `Ready` or `Claimed` grant keeps its key material, so a later
    /// submission reports no change.
    ///
    /// # Errors
    /// Returns an error for an invalid key length or a catalog write failure.
    pub fn submit_public_key(
        &self,
        application: Id,
        kind: ResourceKind,
        id: Id,
        subject: &str,
        key: Vec<u8>,
    ) -> io::Result<bool> {
        validate_key("public key", &key)?;
        transition(
            &self.client,
            "UPDATE resource_grants SET public_key = $5, state = 'keyed' WHERE application_id = $1 AND kind = $2 AND resource_id = $3 AND member_subject = $4 AND state IN ('pending', 'keyed') RETURNING member_subject",
            application,
            kind,
            id,
            subject,
            Some(key),
        )
    }

    /// Stores the wrapped vault key on a `Keyed` or `Ready` grant and moves it to `Ready`.
    ///
    /// # Errors
    /// Returns an error for an invalid key length or a catalog write failure.
    pub fn wrap(
        &self,
        application: Id,
        kind: ResourceKind,
        id: Id,
        subject: &str,
        key: Vec<u8>,
    ) -> io::Result<bool> {
        validate_key("wrapped key", &key)?;
        transition(
            &self.client,
            "UPDATE resource_grants SET wrapped_key = $5, state = 'ready' WHERE application_id = $1 AND kind = $2 AND resource_id = $3 AND member_subject = $4 AND state IN ('keyed', 'ready') RETURNING member_subject",
            application,
            kind,
            id,
            subject,
            Some(key),
        )
    }

    /// Claims a `Ready` grant for the member subject bound to the token.
    ///
    /// # Errors
    /// Returns an error for a catalog write failure.
    pub fn claim(
        &self,
        application: Id,
        kind: ResourceKind,
        id: Id,
        subject: &str,
    ) -> io::Result<bool> {
        transition(
            &self.client,
            "UPDATE resource_grants SET state = 'claimed' WHERE application_id = $1 AND kind = $2 AND resource_id = $3 AND member_subject = $4 AND state = 'ready' RETURNING member_subject",
            application,
            kind,
            id,
            subject,
            None,
        )
    }

    /// Deletes the exact grant, if it exists.
    ///
    /// # Errors
    /// Returns an error if the grant cannot be deleted.
    pub fn remove(
        &self,
        application: Id,
        kind: ResourceKind,
        id: Id,
        subject: &str,
    ) -> io::Result<()> {
        run(async {
            self.client.execute_sql(
                "DELETE FROM resource_grants WHERE application_id = $1 AND kind = $2 AND resource_id = $3 AND member_subject = $4",
                Some(&QueryParams::Positional(grant_key(application, kind, id, subject))),
            ).await.map_err(error)?;
            Ok(())
        })
    }
}

fn transition(
    client: &Client,
    statement: &str,
    application: Id,
    kind: ResourceKind,
    id: Id,
    subject: &str,
    key: Option<Vec<u8>>,
) -> io::Result<bool> {
    let mut values = grant_key(application, kind, id, subject);
    if let Some(key) = key {
        values.push(Value::Blob(key));
    }
    run(async {
        let results = client
            .execute_sql(statement, Some(&QueryParams::Positional(values)))
            .await
            .map_err(error)?;
        Ok(!results[0].rows.is_empty())
    })
}

fn grant_key(application: Id, kind: ResourceKind, id: Id, subject: &str) -> Vec<Value> {
    vec![
        Value::Uuid(application),
        Value::Text(kind.to_string()),
        Value::Uuid(id),
        Value::Text(subject.into()),
    ]
}

fn decode_grant(row: &Row) -> io::Result<ResourceGrant> {
    let state: String = decode(&row.values[4], "state").map_err(error)?;
    Ok(ResourceGrant {
        member_subject: decode(&row.values[0], "member_subject").map_err(error)?,
        role: if decode(&row.values[1], "can_write").map_err(error)? {
            MemberRole::ReadWrite
        } else {
            MemberRole::ReadOnly
        },
        public_key: decode(&row.values[2], "public_key").map_err(error)?,
        wrapped_key: decode(&row.values[3], "wrapped_key").map_err(error)?,
        state: match state.as_str() {
            "pending" => GrantState::Pending,
            "keyed" => GrantState::Keyed,
            "ready" => GrantState::Ready,
            "claimed" => GrantState::Claimed,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unknown grant state",
                ));
            }
        },
    })
}

fn validate_key(field: &str, key: &[u8]) -> io::Result<()> {
    if key.is_empty() || key.len() > MAX_WRAPPED_KEY_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("invalid {field} length"),
        ));
    }
    Ok(())
}
