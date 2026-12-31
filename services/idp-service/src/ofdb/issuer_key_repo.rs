use core::fmt;

use of_model::id::Id;
use of_model::idp::contract::jwk_public::JwkPublic;
use ofdb_sql::{Client, Row, SqlTranslator, Transaction, Value};

use crate::{
    oauth2::verifing_key_from_jwt,
    repo::{RepoError, RepoResult},
};

pub struct DbIssuerKeyRepo {
    engine: Client,
}

impl fmt::Debug for DbIssuerKeyRepo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DbIssuerKeyRepo").finish_non_exhaustive()
    }
}

impl DbIssuerKeyRepo {
    #[must_use]
    pub const fn new(engine: Client) -> Self {
        Self { engine }
    }

    /// # Errors
    /// Returns [`RepoError`] if issuer key state cannot be read or fails validation.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "rollback consumes the transaction and releases it immediately"
    )]
    pub async fn keys(&self, issuer: &str, now: i64) -> RepoResult<Vec<(JwkPublic, bool)>> {
        let mut transaction = self.engine.transaction().await.map_err(RepoError::other)?;
        let result = Self::read(&mut transaction, issuer, now).await;
        transaction.rollback().await.map_err(RepoError::other)?;
        result
    }

    async fn read(
        transaction: &mut Transaction,
        issuer: &str,
        now: i64,
    ) -> RepoResult<Vec<(JwkPublic, bool)>> {
        let mut results = transaction.translate_and_execute(&format!(
            "SELECT id, key_id, public_jwk, active_issuer FROM issuer_keys WHERE issuer = {} AND (expires_at IS NULL OR expires_at > {now})", text(issuer)), &SqlTranslator).await.map_err(RepoError::other)?;
        let rows = results.pop().ok_or_else(invalid)?.rows;
        for row in &rows {
            let Some(Value::Uuid(id)) = row.values.first() else {
                return Err(invalid());
            };
            if !transaction
                .row_conflicts("issuer_keys", &Row::new(vec![Value::Uuid(*id)]))
                .await
                .map_err(RepoError::other)?
                .is_empty()
            {
                return Err(invalid());
            }
        }
        let keys = rows
            .into_iter()
            .map(|row| {
                let [_, Value::Uuid(id), Value::Text(encoded), slot] = row.values.as_slice() else {
                    return Err(invalid());
                };
                let jwk: JwkPublic = serde_json::from_str(encoded).map_err(RepoError::other)?;
                if jwk.kid != id.to_string() || verifing_key_from_jwt(&jwk).is_err() {
                    return Err(invalid());
                }
                let active = match slot {
                    Value::Null => false,
                    Value::Text(value) if value == issuer => true,
                    _ => return Err(invalid()),
                };
                Ok((jwk, active))
            })
            .collect::<RepoResult<Vec<_>>>()?;
        if keys.iter().filter(|(_, active)| *active).count() > 1 {
            return Err(invalid());
        }
        Ok(keys)
    }

    /// # Errors
    /// Returns [`RepoError`] if the initial issuer key is invalid or cannot be installed.
    pub async fn install_initial(&self, issuer: &str, key: &JwkPublic) -> RepoResult<()> {
        self.publish(issuer, key, None).await
    }

    /// # Errors
    /// Returns [`RepoError`] if the replacement or retained key state is invalid or cannot be persisted.
    pub async fn rotate(&self, issuer: &str, key: &JwkPublic, previous: &str) -> RepoResult<()> {
        self.publish(issuer, key, Some(previous)).await
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit and rollback consume the transaction and release it immediately"
    )]
    async fn publish(
        &self,
        issuer: &str,
        key: &JwkPublic,
        replacement: Option<&str>,
    ) -> RepoResult<()> {
        let id: Id = key.kid.parse().map_err(RepoError::other)?;
        if issuer.is_empty()
            || id.is_nil()
            || key.kid != id.to_string()
            || verifing_key_from_jwt(key).is_err()
        {
            return Err(invalid());
        }
        let mut transaction = self.engine.transaction().await.map_err(RepoError::other)?;
        let result = async {
            let keys = Self::read(&mut transaction, issuer, 0).await?;
            let retired = match replacement {
                None if keys.is_empty() => "NULL".to_owned(),
                None if keys.iter().any(|(current, _)| current == key) => return Ok(()),
                Some(previous) if keys.iter().any(|(current, active)| *active && current.kid == previous) => {
                    transaction.translate_and_execute(&format!("DELETE FROM issuer_keys WHERE active_issuer = {} AND retired_key_id IS NULL", text(issuer)), &SqlTranslator).await.map_err(RepoError::other)?;
                    format!("CAST('{}' AS UUID)", previous.parse::<Id>().map_err(RepoError::other)?)
                }
                _ => return Err(invalid()),
            };
            let encoded = serde_json::to_string(key).map_err(RepoError::other)?;
            transaction.translate_and_execute(&format!(
                "INSERT INTO issuer_keys (issuer, active_issuer, retired_key_id, key_id, public_jwk, expires_at) VALUES ({0}, {0}, {retired}, CAST('{id}' AS UUID), {1}, NULL)", text(issuer), text(&encoded)), &SqlTranslator).await.map_err(RepoError::other)?;
            Ok(())
        }.await;
        match result {
            Ok(()) => transaction.commit().await.map_err(RepoError::other),
            Err(error) => {
                transaction.rollback().await.map_err(RepoError::other)?;
                Err(error)
            }
        }
    }

    /// Returns the issuer that this database signs for.
    ///
    /// # Errors
    /// Returns an error unless exactly one issuer is active.
    pub async fn active_issuer(&self) -> RepoResult<String> {
        let mut results = self
            .engine
            .translate_and_execute(
                "SELECT active_issuer FROM issuer_keys WHERE active_issuer IS NOT NULL",
                &SqlTranslator,
            )
            .await
            .map_err(RepoError::other)?;
        let rows = results.pop().ok_or_else(invalid)?.rows;
        let [row] = rows.as_slice() else {
            return Err(invalid());
        };
        match row.values.as_slice() {
            [Value::Text(issuer)] => Ok(issuer.clone()),
            _ => Err(invalid()),
        }
    }

    /// # Errors
    /// Returns an error if the active row cannot be read.
    pub async fn retired_key(&self, issuer: &str) -> RepoResult<Option<Id>> {
        let mut results = self
            .engine
            .translate_and_execute(
                &format!(
                    "SELECT retired_key_id FROM issuer_keys WHERE active_issuer = {}",
                    text(issuer)
                ),
                &SqlTranslator,
            )
            .await
            .map_err(RepoError::other)?;
        let rows = results.pop().ok_or_else(invalid)?.rows;
        let [row] = rows.as_slice() else {
            return Err(invalid());
        };
        match row.values.as_slice() {
            [Value::Null] => Ok(None),
            [Value::Uuid(id)] => Ok(Some(*id)),
            _ => Err(invalid()),
        }
    }

    /// # Errors
    /// Returns an error if the cleanup record cannot be removed.
    pub async fn finish_rotation(&self, issuer: &str, retired: Id) -> RepoResult<()> {
        self.engine.translate_and_execute(&format!("UPDATE issuer_keys SET retired_key_id = NULL WHERE active_issuer = {} AND retired_key_id = CAST('{retired}' AS UUID)",text(issuer)),&SqlTranslator).await.map_err(RepoError::other)?;
        Ok(())
    }

    /// # Errors
    /// Returns [`RepoError`] if the issuer key withdrawal cannot be persisted.
    pub async fn withdraw(&self, issuer: &str, key: Id, now: i64) -> RepoResult<()> {
        self.engine.translate_and_execute(&format!("UPDATE issuer_keys SET active_issuer = NULL, expires_at = {now} WHERE issuer = {} AND key_id = CAST('{key}' AS UUID)", text(issuer)), &SqlTranslator).await.map_err(RepoError::other)?;
        Ok(())
    }
}

fn text(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn invalid() -> RepoError {
    RepoError::InvalidInput("invalid or conflicting issuer key state".into())
}
