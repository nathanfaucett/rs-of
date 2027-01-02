use core::fmt::{self, Display};

use super::insert::{generated_id, generated_insert};
use crate::ofdb::validators::{SecurityRow, SecurityTable, allows_authorization};
use crate::repo::{KeyRepo, RepoError, RepoResult};
use chrono::{DateTime, Utc};
use of_model::id::Id;
use of_model::idp::contract::entity_type::EntityType;
use of_model::idp::contract::jwk_public::JwkPublic;
use of_model::idp::model::key::Key;
use ofdb_sql::FromRow;
use ofdb_sql::FromRowError;
use ofdb_sql::Query;
use ofdb_sql::QueryColumn;
use ofdb_sql::QueryDelete;
use ofdb_sql::QueryExpr;
use ofdb_sql::QueryExprValue;
use ofdb_sql::QueryFrom;
use ofdb_sql::QuerySelect;
use ofdb_sql::QueryUpdate;
use ofdb_sql::QueryUpdateAssignment;
use ofdb_sql::Row;
use ofdb_sql::Statement;
use ofdb_sql::Uuid;
use ofdb_sql::Value;

const TABLE: &str = "keys";
const COLUMNS: [&str; 13] = [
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
];

pub struct DbKeyRepo {
    engine: ofdb_sql::Client,
}

impl fmt::Debug for DbKeyRepo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DbKeyRepo").finish_non_exhaustive()
    }
}

impl DbKeyRepo {
    #[must_use]
    pub const fn new(engine: ofdb_sql::Client) -> Self {
        Self { engine }
    }

    /// # Errors
    /// Returns an error if the initial key is invalid or cannot be installed.
    pub async fn install_initial_issuer_key(
        &self,
        issuer: &str,
        key: &JwkPublic,
    ) -> RepoResult<()> {
        super::issuer_key_repo::DbIssuerKeyRepo::new(self.engine.clone())
            .install_initial(issuer, key)
            .await
    }

    async fn keys(&self) -> RepoResult<Vec<Key>> {
        let results = self
            .engine
            .execute(vec![Statement::Query(select(None))])
            .await
            .map_err(db_error)?;
        decode_keys(results)
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "rollback consumes the transaction and releases it immediately"
    )]
    async fn read_keys(&self, selected: impl Fn(&Key) -> bool) -> RepoResult<Vec<Key>> {
        let mut transaction = self.engine.transaction().await.map_err(db_error)?;
        let result = async {
            let results = transaction
                .execute(vec![Statement::Query(select(None))])
                .await
                .map_err(db_error)?;
            let keys = decode_keys(results)?
                .into_iter()
                .filter(selected)
                .collect::<Vec<_>>();
            for key in &keys {
                if !transaction
                    .row_conflicts(TABLE, &Row::new(vec![Value::Uuid(key.id)]))
                    .await
                    .map_err(db_error)?
                    .is_empty()
                {
                    return Err(RepoError::InvalidInput("conflicted key".into()));
                }
            }
            Ok(keys)
        }
        .await;
        let rollback = transaction.rollback().await.map_err(db_error);
        result.and_then(|keys| rollback.map(|()| keys))
    }

    async fn ensure_clear(&self, id: Id) -> RepoResult<()> {
        if allows_authorization(&self.engine, &[SecurityRow::new(SecurityTable::Key, id)])
            .await
            .map_err(db_error)?
        {
            Ok(())
        } else {
            Err(RepoError::InvalidInput("conflicted key".into()))
        }
    }
}

impl KeyRepo for DbKeyRepo {
    async fn issuer_keys(&self, issuer: &str, now: i64) -> RepoResult<Vec<(JwkPublic, bool)>> {
        super::issuer_key_repo::DbIssuerKeyRepo::new(self.engine.clone())
            .keys(issuer, now)
            .await
    }

    async fn rotate_issuer_key(
        &self,
        issuer: &str,
        key: &JwkPublic,
        previous: &str,
    ) -> RepoResult<()> {
        super::issuer_key_repo::DbIssuerKeyRepo::new(self.engine.clone())
            .rotate(issuer, key, previous)
            .await
    }

    async fn retired_issuer_key(&self, issuer: &str) -> RepoResult<Option<Id>> {
        super::issuer_key_repo::DbIssuerKeyRepo::new(self.engine.clone())
            .retired_key(issuer)
            .await
    }

    async fn finish_rotation(&self, issuer: &str, retired: Id) -> RepoResult<()> {
        super::issuer_key_repo::DbIssuerKeyRepo::new(self.engine.clone())
            .finish_rotation(issuer, retired)
            .await
    }

    async fn set_public_jwk(&self, id: Id, jwk: JwkPublic) -> RepoResult<Key> {
        if jwk.kid != id.to_string() {
            return Err(RepoError::InvalidInput(
                "public key ID does not match key".into(),
            ));
        }
        self.ensure_clear(id).await?;
        let encoded =
            serde_json::to_string(&jwk).map_err(|error| RepoError::Other(Box::new(error)))?;
        let results = self
            .engine
            .execute(vec![Statement::Query(Query::Update(QueryUpdate {
                from: from(),
                assignments: vec![QueryUpdateAssignment {
                    column: column("public_jwk"),
                    value: QueryExprValue::Value(Value::Text(encoded)),
                }],
                predicate: Some(QueryExpr::And(
                    Box::new(equals("id", Value::Uuid(id))),
                    Box::new(QueryExpr::IsNull(Box::new(QueryExpr::Value(
                        QueryExprValue::Column(column("public_jwk")),
                    )))),
                )),
                returning: Some(COLUMNS.into_iter().map(column).collect()),
            }))])
            .await
            .map_err(db_error)?;
        if results[0].rows.len() != 1 {
            return Err(RepoError::InvalidInput(
                "public key is already set or key is missing".into(),
            ));
        }
        self.ensure_clear(id).await?;
        let mut keys = results[0].rows_as::<KeyRow>().map_err(row_error)?;
        Key::try_from(keys.pop().expect("one updated key row"))
    }

    async fn list_active(&self) -> RepoResult<Vec<Key>> {
        let now = Utc::now();
        self.read_keys(|key| active(key, now)).await
    }

    async fn list_by_entity_type_and_id(
        &self,
        entity_type: EntityType,
        entity_id: Id,
    ) -> RepoResult<Vec<Key>> {
        let now = Utc::now();
        self.read_keys(|key| {
            key.entity_type == entity_type && key.entity_id == entity_id && active(key, now)
        })
        .await
    }

    async fn find_by_id(&self, id: Id) -> RepoResult<Option<Key>> {
        Ok(self
            .read_keys(|key| key.id == id && active(key, Utc::now()))
            .await?
            .into_iter()
            .next())
    }

    async fn find_by_entity_type_and_id(
        &self,
        entity_type: EntityType,
        entity_id: Id,
    ) -> RepoResult<Option<Key>> {
        self.find_active_entity_root_key(entity_type, entity_id)
            .await
    }

    async fn find_active_entity_root_key(
        &self,
        entity_type: EntityType,
        entity_id: Id,
    ) -> RepoResult<Option<Key>> {
        let key = self
            .list_by_entity_type_and_id(entity_type, entity_id)
            .await?
            .into_iter()
            .filter(|key| key.parent_id.is_none())
            .max_by_key(|key| (key.created_at, key.id));
        Ok(key)
    }

    async fn delete_by_entity_type_and_id(
        &self,
        entity_type: EntityType,
        entity_id: Id,
    ) -> RepoResult<()> {
        self.engine
            .execute(vec![Statement::Query(Query::Delete(QueryDelete {
                from: from(),
                predicate: Some(QueryExpr::And(
                    Box::new(equals("entity_type", Value::Integer(entity_type as i64))),
                    Box::new(equals("entity_id", Value::Uuid(entity_id))),
                )),
                returning: None,
            }))])
            .await
            .map_err(db_error)?;
        Ok(())
    }

    async fn create_key(
        &self,
        parent_id: Option<Id>,
        entity_type: EntityType,
        entity_id: Id,
        hardened: bool,
        name: String,
        expires_at: Option<DateTime<Utc>>,
    ) -> RepoResult<Key> {
        let parent = match parent_id {
            Some(id) => Some(
                self.find_by_id(id)
                    .await?
                    .ok_or_else(|| RepoError::InvalidInput("parent key not found".into()))?,
            ),
            None => None,
        };
        let derivation_index = match self
            .keys()
            .await?
            .into_iter()
            .filter(|key| {
                key.parent_id == parent_id
                    && key.entity_type == entity_type
                    && key.entity_id == entity_id
            })
            .map(|key| key.derivation_index)
            .max()
        {
            Some(index) => index
                .checked_add(1)
                .ok_or_else(|| RepoError::InvalidInput("key derivation index exhausted".into()))?,
            None => 0,
        };
        let now = Utc::now();
        let now = DateTime::from_timestamp(now.timestamp(), 0).expect("valid timestamp");
        let key = Key {
            id: Id::nil(),
            parent_id,
            entity_type,
            entity_id,
            derivation_path: Key::build_derivation_path(
                parent.as_ref().map(|key| key.derivation_path.as_str()),
                derivation_index,
                hardened,
            ),
            derivation_index,
            hardened,
            name,
            public_jwk: None,
            revoked_at: None,
            expires_at,
            created_at: now,
            updated_at: now,
        };
        let results = self
            .engine
            .execute(vec![Statement::Query(generated_insert(
                TABLE,
                KeyRow::from(&key).into(),
                true,
            ))])
            .await
            .map_err(db_error)?;
        let key = Key {
            id: generated_id(&results)?,
            ..key
        };
        Ok(key)
    }
}

#[derive(Debug)]
struct KeyRow {
    id: Uuid,
    parent_id: Option<Uuid>,
    entity_type: i64,
    entity_id: Uuid,
    derivation_path: String,
    derivation_index: i64,
    hardened: i64,
    name: String,
    revoked_at: Option<i64>,
    expires_at: Option<i64>,
    created_at: i64,
    updated_at: i64,
    public_jwk: Option<String>,
}

impl FromRow for KeyRow {
    fn from_row(row: &Row, columns: &[&str]) -> Result<Self, FromRowError> {
        Ok(Self {
            id: ofdb_sql::decode(ofdb_sql::value(row, columns, "id")?, "id")?,
            parent_id: ofdb_sql::decode(ofdb_sql::value(row, columns, "parent_id")?, "parent_id")?,
            entity_type: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "entity_type")?,
                "entity_type",
            )?,
            entity_id: ofdb_sql::decode(ofdb_sql::value(row, columns, "entity_id")?, "entity_id")?,
            derivation_path: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "derivation_path")?,
                "derivation_path",
            )?,
            derivation_index: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "derivation_index")?,
                "derivation_index",
            )?,
            hardened: ofdb_sql::decode(ofdb_sql::value(row, columns, "hardened")?, "hardened")?,
            name: ofdb_sql::decode(ofdb_sql::value(row, columns, "name")?, "name")?,
            revoked_at: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "revoked_at")?,
                "revoked_at",
            )?,
            expires_at: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "expires_at")?,
                "expires_at",
            )?,
            created_at: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "created_at")?,
                "created_at",
            )?,
            updated_at: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "updated_at")?,
                "updated_at",
            )?,
            public_jwk: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "public_jwk")?,
                "public_jwk",
            )?,
        })
    }
}

impl TryFrom<KeyRow> for Key {
    type Error = RepoError;

    fn try_from(row: KeyRow) -> RepoResult<Self> {
        Ok(Self {
            id: row.id,
            parent_id: row.parent_id,
            entity_type: match row.entity_type {
                0 => EntityType::User,
                1 => EntityType::Client,
                _ => return Err(RepoError::InvalidInput("invalid key entity type".into())),
            },
            entity_id: row.entity_id,
            derivation_path: row.derivation_path,
            derivation_index: u32::try_from(row.derivation_index)
                .map_err(|_error| RepoError::InvalidInput("invalid key derivation index".into()))?,
            hardened: row.hardened != 0,
            name: row.name,
            revoked_at: row.revoked_at.map(timestamp).transpose()?,
            expires_at: row.expires_at.map(timestamp).transpose()?,
            created_at: timestamp(row.created_at)?,
            updated_at: timestamp(row.updated_at)?,
            public_jwk: row
                .public_jwk
                .map(|value| serde_json::from_str(&value))
                .transpose()
                .map_err(|error| RepoError::Other(Box::new(error)))?,
        })
    }
}

impl From<&Key> for KeyRow {
    fn from(key: &Key) -> Self {
        Self {
            id: key.id,
            parent_id: key.parent_id,
            entity_type: key.entity_type as i64,
            entity_id: key.entity_id,
            derivation_path: key.derivation_path.clone(),
            derivation_index: i64::from(key.derivation_index),
            hardened: i64::from(key.hardened),
            name: key.name.clone(),
            revoked_at: key.revoked_at.map(|value| value.timestamp()),
            expires_at: key.expires_at.map(|value| value.timestamp()),
            created_at: key.created_at.timestamp(),
            updated_at: key.updated_at.timestamp(),
            public_jwk: key.public_jwk.as_ref().map(|jwk| {
                serde_json::to_string(jwk).expect("public JWK contains only serializable fields")
            }),
        }
    }
}

impl From<KeyRow> for Row {
    fn from(row: KeyRow) -> Self {
        Self::new(vec![
            Value::Uuid(row.id),
            row.parent_id.map_or(Value::Null, Value::Uuid),
            Value::Integer(row.entity_type),
            Value::Uuid(row.entity_id),
            Value::Text(row.derivation_path),
            Value::Integer(row.derivation_index),
            Value::Integer(row.hardened),
            Value::Text(row.name),
            row.revoked_at.map_or(Value::Null, Value::Integer),
            row.expires_at.map_or(Value::Null, Value::Integer),
            Value::Integer(row.created_at),
            Value::Integer(row.updated_at),
            row.public_jwk.map_or(Value::Null, Value::Text),
        ])
    }
}

fn decode_keys(mut results: Vec<ofdb_sql::QueryResult>) -> RepoResult<Vec<Key>> {
    results
        .pop()
        .ok_or_else(|| RepoError::InvalidInput("missing key query result".into()))?
        .rows_as::<KeyRow>()
        .map_err(row_error)?
        .into_iter()
        .map(Key::try_from)
        .collect()
}

fn active(key: &Key, now: DateTime<Utc>) -> bool {
    key.revoked_at.is_none_or(|revoked_at| revoked_at > now)
        && key.expires_at.is_none_or(|expires_at| expires_at > now)
}

fn timestamp(value: i64) -> RepoResult<DateTime<Utc>> {
    DateTime::from_timestamp(value, 0)
        .ok_or_else(|| RepoError::InvalidInput("invalid key timestamp".into()))
}

fn db_error(error: impl Display) -> RepoError {
    RepoError::InvalidInput(error.to_string())
}

fn row_error(error: impl Display) -> RepoError {
    RepoError::InvalidInput(error.to_string())
}

fn column(column: &str) -> QueryColumn {
    QueryColumn::new(TABLE.into(), column.into())
}

fn equals(name: &str, value: Value) -> QueryExpr {
    QueryExpr::Equals(
        Box::new(QueryExpr::Value(QueryExprValue::Column(column(name)))),
        Box::new(QueryExpr::Value(QueryExprValue::Value(value))),
    )
}

fn from() -> QueryFrom {
    QueryFrom {
        table: TABLE.into(),
        joins: vec![],
    }
}

fn select(predicate: Option<QueryExpr>) -> Query {
    Query::Select(QuerySelect {
        from: from(),
        projection: COLUMNS.into_iter().map(column).collect(),
        distinct: false,
        predicate,
        aggregates: vec![],
        text_concats: vec![],
        group_by: vec![],
        order_by: vec![],
        limit: None,
        offset: None,
        having: None,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use crate::ofdb::up;

    use super::*;

    #[tokio::test]
    async fn creates_uuid_keys_with_unique_sibling_paths() {
        let engine = Arc::new(ofdb_sql::Database::in_memory());
        up(&engine.client()).await.unwrap();
        let repo = DbKeyRepo::new(engine.client());
        let entity_id = Id::now_v7();

        let first = repo
            .create_key(
                None,
                EntityType::User,
                entity_id,
                true,
                "first".into(),
                None,
            )
            .await
            .unwrap();
        let second = repo
            .create_key(
                None,
                EntityType::User,
                entity_id,
                true,
                "second".into(),
                None,
            )
            .await
            .unwrap();
        let child = repo
            .create_key(
                Some(first.id),
                EntityType::User,
                entity_id,
                false,
                "child".into(),
                None,
            )
            .await
            .unwrap();

        assert_eq!(
            (first.derivation_index, first.derivation_path.as_str()),
            (0, "m/0'")
        );
        assert_eq!(
            (second.derivation_index, second.derivation_path.as_str()),
            (1, "m/1'")
        );
        assert_eq!(
            (child.derivation_index, child.derivation_path.as_str()),
            (0, "m/0'/0")
        );
        assert_eq!(repo.find_by_id(first.id).await.unwrap(), Some(first));
    }
}
