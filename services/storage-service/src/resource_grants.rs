use std::io;

use of_model::{id::Id, storage::resource_catalog::ResourceKind};
use ofdb_sql::{Client, QueryParams, Row, Value, decode};

use crate::persistence::{error, run};

pub const MAX_WRAPPED_KEY_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MemberRole {
    ReadOnly,
    ReadWrite,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GrantState {
    Pending,
    Claimed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResourceGrant {
    pub member_subject: String,
    pub role: MemberRole,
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

    /// Stores or replaces one grant. The wrapped key is binary; no text decoding applies.
    ///
    /// # Errors
    /// Returns an error for an invalid key length or a catalog write failure.
    pub fn put(
        &self,
        application: Id,
        kind: ResourceKind,
        id: Id,
        grant: &ResourceGrant,
    ) -> io::Result<()> {
        validate_key(&grant.wrapped_key)?;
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
            Value::Blob(grant.wrapped_key.clone()),
            Value::Bool(grant.state == GrantState::Claimed),
        ]);
        run(async {
            self.client.execute_sql(
                "INSERT INTO resource_grants (id, application_id, kind, resource_id, member_subject, can_write, wrapped_key, claimed) VALUES ($1, $2, $3, $4, $5, $6, $7, $8) ON CONFLICT (id) DO UPDATE SET can_write = $6, wrapped_key = $7, claimed = $8",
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
                "SELECT member_subject, can_write, wrapped_key, claimed FROM resource_grants WHERE application_id = $1 AND kind = $2 AND resource_id = $3 AND member_subject = $4",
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
                "SELECT member_subject, can_write, wrapped_key, claimed FROM resource_grants WHERE application_id = $1 AND kind = $2 AND resource_id = $3 ORDER BY member_subject",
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
                "SELECT member_subject, can_write, wrapped_key, claimed, resource_id FROM resource_grants WHERE application_id = $1 AND kind = $2 AND member_subject = $3 ORDER BY resource_id",
                Some(&QueryParams::Positional(vec![Value::Uuid(application), Value::Text(kind.to_string()), Value::Text(subject.into())])),
            ).await.map_err(error)?;
            results[0]
                .rows
                .iter()
                .map(|row| {
                    Ok((
                        decode(&row.values[4], "resource_id").map_err(error)?,
                        decode_grant(row)?,
                    ))
                })
                .collect()
        })
    }

    /// Replaces the wrapped key on an existing grant without changing its role.
    ///
    /// # Errors
    /// Returns an error for an invalid key length or a catalog write failure.
    pub fn claim(
        &self,
        application: Id,
        kind: ResourceKind,
        id: Id,
        subject: &str,
        key: Vec<u8>,
    ) -> io::Result<bool> {
        validate_key(&key)?;
        let mut values = grant_key(application, kind, id, subject);
        values.push(Value::Blob(key));
        run(async {
            let results = self.client.execute_sql(
                "UPDATE resource_grants SET wrapped_key = $5, claimed = true WHERE application_id = $1 AND kind = $2 AND resource_id = $3 AND member_subject = $4 RETURNING member_subject",
                Some(&QueryParams::Positional(values)),
            ).await.map_err(error)?;
            Ok(!results[0].rows.is_empty())
        })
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

fn grant_key(application: Id, kind: ResourceKind, id: Id, subject: &str) -> Vec<Value> {
    vec![
        Value::Uuid(application),
        Value::Text(kind.to_string()),
        Value::Uuid(id),
        Value::Text(subject.into()),
    ]
}

fn decode_grant(row: &Row) -> io::Result<ResourceGrant> {
    Ok(ResourceGrant {
        member_subject: decode(&row.values[0], "member_subject").map_err(error)?,
        role: if decode(&row.values[1], "can_write").map_err(error)? {
            MemberRole::ReadWrite
        } else {
            MemberRole::ReadOnly
        },
        wrapped_key: decode(&row.values[2], "wrapped_key").map_err(error)?,
        state: if decode(&row.values[3], "claimed").map_err(error)? {
            GrantState::Claimed
        } else {
            GrantState::Pending
        },
    })
}

fn validate_key(key: &[u8]) -> io::Result<()> {
    if key.is_empty() || key.len() > MAX_WRAPPED_KEY_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid wrapped-key length",
        ));
    }
    Ok(())
}
