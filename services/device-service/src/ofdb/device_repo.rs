#![allow(
    clippy::absolute_paths,
    reason = "test code uses fully qualified paths"
)]
#![allow(clippy::too_many_lines, reason = "comprehensive integration test")]
#![allow(
    clippy::semicolon_outside_block,
    reason = "test code uses blocks for scoping"
)]
#![allow(clippy::assert_is_empty, reason = "explicit empty check for clarity")]
#![allow(clippy::unused_async_trait_impl, reason = "trait impl requires async")]
#![allow(
    clippy::map_err_ignore,
    reason = "error conversion without original error preservation"
)]
#![allow(
    clippy::assertions_on_result_states,
    reason = "explicit error check for clarity"
)]
use core::{fmt, iter::once};

use chrono::{DateTime, Timelike, Utc};
use of_model::{device::contract::device_pairing::DevicePairingRequest, id::Id};
use ofdb_sql::Client;
use ofdb_sql::FromRow;
use ofdb_sql::FromRowError;
use ofdb_sql::Query;
use ofdb_sql::QueryColumn;
use ofdb_sql::QueryDelete;
use ofdb_sql::QueryExpr;
use ofdb_sql::QueryExprValue;
use ofdb_sql::QueryFrom;
use ofdb_sql::QueryInsert;
use ofdb_sql::QueryParams;
use ofdb_sql::QuerySelect;
use ofdb_sql::QueryUpdate;
use ofdb_sql::QueryUpdateAssignment;
use ofdb_sql::Row;
use ofdb_sql::SqlTranslator;
use ofdb_sql::Statement;
use ofdb_sql::Uuid;
use ofdb_sql::Value;

use of_model::device::device::Device;

use of_model::device_error::DeviceError;

use crate::device_repo::DeviceRepo;

use of_model::device_error::DeviceResult;

use of_model::device::contract::device_state::DeviceState;

use of_model::device::contract::trusted_device::TrustedDevice;

const TABLE: &str = "devices";
const COLUMNS: [&str; 10] = [
    "id",
    "name",
    "public_key",
    "address",
    "admin_allowed",
    "state",
    "approved_at",
    "revoked_at",
    "created_at",
    "updated_at",
];

#[derive(Clone)]
pub struct DbDeviceRepo {
    engine: Client,
}

impl fmt::Debug for DbDeviceRepo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DbDeviceRepo").finish_non_exhaustive()
    }
}

impl DbDeviceRepo {
    #[must_use]
    pub const fn new(engine: Client) -> Self {
        Self { engine }
    }

    async fn insert_generated_device(
        transaction: &mut ofdb_sql::Transaction,
        mut row: DeviceRow,
    ) -> DeviceResult<DeviceRow> {
        let values: Row = row.clone().into();
        let result = transaction
            .translate_and_execute_with_params(
                "INSERT INTO devices (name, public_key, address, admin_allowed, state, approved_at, revoked_at, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
                Some(&QueryParams::Positional(values.values.into_iter().skip(1).collect())),
                &SqlTranslator,
            )
            .await
            .map_err(db_error)?;
        let Some(Value::Uuid(id)) = result
            .first()
            .and_then(|result| result.rows.first())
            .and_then(|row| row.values.first())
        else {
            return Err(DeviceError::InvalidInput(
                "missing generated Device ID".into(),
            ));
        };
        row.id = *id;
        Ok(row)
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit consumes the transaction and releases its resources"
    )]
    async fn insert_device(&self, row: DeviceRow) -> DeviceResult<Device> {
        let mut transaction = self.engine.transaction().await.map_err(db_error)?;
        let row = Self::insert_generated_device(&mut transaction, row).await?;
        if row.state == DeviceState::Pending {
            transaction
                .execute(vec![Statement::Query(local_enrollment_insert(&row))])
                .await
                .map_err(db_error)?;
        }
        transaction.commit().await.map_err(db_error)?;
        row.try_into()
    }

    async fn records(&self) -> DeviceResult<Vec<DeviceRow>> {
        let mut results = self
            .engine
            .execute(vec![Statement::Query(select())])
            .await
            .map_err(db_error)?;
        let mut rows = results
            .pop()
            .ok_or_else(|| DeviceError::InvalidInput("missing device query result".into()))?
            .rows_as::<DeviceRow>()
            .map_err(row_error)?;
        for row in &mut rows {
            let results = self.engine.translate_and_execute(
                &format!("SELECT enrollment_code_hash, enrollment_expires_at, pairing_accepting_public_key FROM local_device_enrollments WHERE device_id = '{}'", row.id),
                &ofdb_sql::SqlTranslator,
            ).await.map_err(db_error)?;
            if let Some(local) = results[0].rows.first() {
                row.enrollment_code_hash =
                    ofdb_sql::decode(&local.values[0], "enrollment_code_hash")
                        .map_err(row_error)?;
                row.enrollment_expires_at =
                    ofdb_sql::decode(&local.values[1], "enrollment_expires_at")
                        .map_err(row_error)?;
                row.pairing_accepting_public_key =
                    ofdb_sql::decode(&local.values[2], "pairing_accepting_public_key")
                        .map_err(row_error)?;
            }
        }
        Ok(rows)
    }

    async fn record(&self, id: Id) -> DeviceResult<Option<DeviceRow>> {
        Ok(self.records().await?.into_iter().find(|row| row.id == id))
    }

    async fn ensure_clear(&self, id: Id) -> DeviceResult<()> {
        if self
            .engine
            .row_conflicts(TABLE, &Row::new(vec![Value::Uuid(id)]))
            .await
            .map_err(db_error)?
            .is_empty()
            && self
                .engine
                .row_conflicts(
                    "local_device_enrollments",
                    &device_key("local_device_enrollments", id),
                )
                .await
                .map_err(db_error)?
                .is_empty()
        {
            Ok(())
        } else {
            Err(DeviceError::InvalidInput("conflicted device".into()))
        }
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit consumes the transaction and releases its resources"
    )]
    async fn update(&self, id: Id, assignments: Vec<QueryUpdateAssignment>) -> DeviceResult<()> {
        let terminal = assignments.iter().any(|assignment| {
            assignment.column.column == "state"
                && matches!(
                    assignment.value,
                    QueryExprValue::Value(Value::Integer(1 | 2))
                )
        });
        let mut transaction = self.engine.transaction().await.map_err(db_error)?;
        transaction
            .execute(vec![Statement::Query(Query::Update(QueryUpdate {
                from: from(),
                assignments,
                predicate: Some(equals("id", Value::Uuid(id))),
                returning: None,
            }))])
            .await
            .map_err(db_error)?;
        if terminal {
            transaction
                .execute(vec![Statement::Query(local_enrollment_delete(id))])
                .await
                .map_err(db_error)?;
        }
        transaction.commit().await.map_err(db_error)?;
        Ok(())
    }
}

impl DeviceRepo for DbDeviceRepo {
    async fn create(
        &self,
        name: String,
        public_key: String,
        address: String,
        enrollment_code_hash: Vec<u8>,
        enrollment_expires_at: i64,
    ) -> DeviceResult<Device> {
        let now = now();
        let state = if self.records().await?.is_empty() {
            DeviceState::Approved
        } else {
            DeviceState::Pending
        };
        let row = DeviceRow {
            id: Id::nil(),
            name,
            public_key,
            address,
            admin_allowed: true,
            enrollment_code_hash: (state == DeviceState::Pending).then_some(enrollment_code_hash),
            enrollment_expires_at: (state == DeviceState::Pending).then_some(enrollment_expires_at),
            pairing_accepting_public_key: None,
            state,
            approved_at: None,
            revoked_at: None,
            created_at: now.timestamp(),
            updated_at: now.timestamp(),
        };
        self.insert_device(row).await
    }

    async fn create_pairing(
        &self,
        name: String,
        public_key: String,
        address: String,
        accepting_public_key: String,
    ) -> DeviceResult<Device> {
        if self
            .find_approved_by_public_key(&accepting_public_key)
            .await?
            .is_none()
        {
            return Err(DeviceError::InvalidInput(
                "accepting Device is not approved".into(),
            ));
        }
        let now = now();
        let row = DeviceRow {
            id: Id::nil(),
            name,
            public_key,
            address,
            admin_allowed: true,
            enrollment_code_hash: None,
            enrollment_expires_at: None,
            pairing_accepting_public_key: Some(accepting_public_key),
            state: DeviceState::Pending,
            approved_at: None,
            revoked_at: None,
            created_at: now.timestamp(),
            updated_at: now.timestamp(),
        };
        self.insert_device(row).await
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit consumes the transaction"
    )]
    async fn request_pairing_once(
        &self,
        requester: String,
        request: DevicePairingRequest,
    ) -> DeviceResult<Option<Device>> {
        if requester.trim().is_empty() || request.public_key == request.accepting_public_key {
            return Ok(None);
        }
        let fields = [
            Value::Text(requester),
            Value::Text(request.public_key.clone()),
            Value::Text(request.name.clone()),
            Value::Text(request.address.clone()),
            Value::Text(request.accepting_public_key.clone()),
        ];
        let mut transaction = self.engine.transaction().await.map_err(db_error)?;
        let Some(_accepting) = pairing_endpoint(&mut transaction, &request.accepting_public_key)
            .await?
            .filter(|row| row.state == DeviceState::Approved && row.revoked_at.is_none())
        else {
            return Ok(None);
        };
        if let Some(row) = pairing_endpoint(&mut transaction, &request.public_key).await? {
            if row.state != DeviceState::Pending
                || row.revoked_at.is_some()
                || row.name != request.name
                || row.address != request.address
            {
                return Ok(None);
            }
            if !matches_pairing_receipt(
                &mut transaction,
                row.id,
                &fields,
                &request.accepting_public_key,
            )
            .await?
            {
                return Ok(None);
            }
            transaction.rollback().await.map_err(db_error)?;
            return row.try_into().map(Some);
        }
        let now = now().timestamp();
        let row = Self::insert_generated_device(
            &mut transaction,
            DeviceRow {
                id: Id::nil(),
                name: request.name,
                public_key: request.public_key,
                address: request.address,
                admin_allowed: true,
                enrollment_code_hash: None,
                enrollment_expires_at: None,
                pairing_accepting_public_key: Some(request.accepting_public_key),
                state: DeviceState::Pending,
                approved_at: None,
                revoked_at: None,
                created_at: now,
                updated_at: now,
            },
        )
        .await?;
        transaction
            .execute(vec![
                Statement::Query(local_enrollment_insert(&row)),
                Statement::Query(Query::Insert(QueryInsert {
                    table: "local_device_pairing_requests".into(),
                    row: Row::new(
                        once(Value::Text(row.id.to_string()))
                            .chain(fields)
                            .collect(),
                    ),
                    returning: None,
                })),
            ])
            .await
            .map_err(db_error)?;
        transaction.commit().await.map_err(db_error)?;
        row.try_into().map(Some)
    }

    async fn pending_pairing(&self, device_id: Id) -> DeviceResult<Option<(Device, String)>> {
        let Some(row) = self.record(device_id).await? else {
            return Ok(None);
        };
        self.ensure_clear(device_id).await?;
        if row.state != DeviceState::Pending {
            return Ok(None);
        }
        let Some(key) = row.pairing_accepting_public_key.clone() else {
            return Ok(None);
        };
        Ok(Some((row.try_into()?, key)))
    }

    async fn approve_pairing(&self, device_id: Id) -> DeviceResult<Option<Device>> {
        let Some(row) = self.record(device_id).await? else {
            return Ok(None);
        };
        self.ensure_clear(device_id).await?;
        if row.state != DeviceState::Pending || row.pairing_accepting_public_key.is_none() {
            return Ok(None);
        }
        let updated_at = now();
        self.update(
            device_id,
            vec![
                assignment("state", Value::Integer(DeviceState::Approved as i64)),
                assignment("updated_at", Value::Integer(updated_at.timestamp())),
            ],
        )
        .await?;
        DeviceRow {
            pairing_accepting_public_key: None,
            state: DeviceState::Approved,
            updated_at: updated_at.timestamp(),
            ..row
        }
        .try_into()
        .map(Some)
    }

    async fn has_any(&self) -> DeviceResult<bool> {
        Ok(!self.records().await?.is_empty())
    }

    async fn list(&self) -> DeviceResult<Vec<Device>> {
        let rows = self.records().await?;
        for row in &rows {
            self.ensure_clear(row.id).await?;
        }
        rows.into_iter().map(TryInto::try_into).collect()
    }

    async fn get(&self, device_id: Id) -> DeviceResult<Option<Device>> {
        let Some(row) = self.record(device_id).await? else {
            return Ok(None);
        };
        self.ensure_clear(device_id).await?;
        row.try_into().map(Some)
    }

    async fn set_admin_allowed(&self, device_id: Id, allowed: bool) -> DeviceResult<bool> {
        let Some(row) = self.record(device_id).await? else {
            return Ok(false);
        };
        self.ensure_clear(device_id).await?;
        if row.state == DeviceState::Revoked {
            return Ok(false);
        }
        if row.admin_allowed == allowed {
            return Ok(true);
        }
        let updated_at = now();
        self.update(
            device_id,
            vec![
                assignment("admin_allowed", Value::Bool(allowed)),
                assignment("updated_at", Value::Integer(updated_at.timestamp())),
            ],
        )
        .await?;
        Ok(true)
    }

    async fn list_pending(&self) -> DeviceResult<Vec<Device>> {
        let rows = self.records().await?;
        let mut devices = Vec::new();
        for row in rows
            .into_iter()
            .filter(|row| row.state == DeviceState::Pending && row.revoked_at.is_none())
        {
            self.ensure_clear(row.id).await?;
            devices.push(row.try_into()?);
        }
        Ok(devices)
    }

    async fn find_approved_by_public_key(&self, public_key: &str) -> DeviceResult<Option<Device>> {
        let mut results = self
            .engine
            .execute(vec![Statement::Query(select())])
            .await
            .map_err(db_error)?;
        let rows = results
            .pop()
            .ok_or_else(|| DeviceError::InvalidInput("missing device query result".into()))?
            .rows_as::<DeviceRow>()
            .map_err(row_error)?;
        let mut matching = rows.into_iter().filter(|row| row.public_key == public_key);
        let Some(row) = matching.next() else {
            return Ok(None);
        };
        if matching.next().is_some()
            || row.state != DeviceState::Approved
            || row.revoked_at.is_some()
        {
            return Ok(None);
        }
        if !self
            .engine
            .row_conflicts(TABLE, &Row::new(vec![Value::Uuid(row.id)]))
            .await
            .map_err(db_error)?
            .is_empty()
        {
            return Err(DeviceError::InvalidInput("conflicted device".into()));
        }
        row.try_into().map(Some)
    }

    async fn list_approved(&self) -> DeviceResult<Vec<TrustedDevice>> {
        let rows = self.records().await?;
        let mut devices = Vec::new();
        for row in rows
            .into_iter()
            .filter(|row| row.state == DeviceState::Approved && row.revoked_at.is_none())
        {
            self.ensure_clear(row.id).await?;
            devices.push(TrustedDevice {
                public_key: row.public_key,
                address: row.address,
            });
        }
        Ok(devices)
    }

    async fn are_approved(
        &self,
        local_public_key: &str,
        remote_public_key: &str,
    ) -> DeviceResult<bool> {
        let rows = self.records().await?;
        let mut local = false;
        let mut remote = false;
        for row in rows
            .into_iter()
            .filter(|row| row.state == DeviceState::Approved && row.revoked_at.is_none())
        {
            self.ensure_clear(row.id).await?;
            local |= row.public_key == local_public_key;
            remote |= row.public_key == remote_public_key;
        }
        Ok(local && remote)
    }

    async fn approve(
        &self,
        device_id: Id,
        enrollment_code_hash: &[u8],
    ) -> DeviceResult<Option<Device>> {
        let Some(row) = self.record(device_id).await? else {
            return Ok(None);
        };
        self.ensure_clear(device_id).await?;
        if row.state != DeviceState::Pending
            || row.enrollment_code_hash.as_deref() != Some(enrollment_code_hash)
            || row
                .enrollment_expires_at
                .is_none_or(|expires_at| expires_at <= now().timestamp())
        {
            return Ok(None);
        }
        let updated_at = now();
        self.update(
            device_id,
            vec![
                assignment("state", Value::Integer(DeviceState::Approved as i64)),
                assignment("updated_at", Value::Integer(updated_at.timestamp())),
            ],
        )
        .await?;
        DeviceRow {
            enrollment_code_hash: None,
            enrollment_expires_at: None,
            state: DeviceState::Approved,
            updated_at: updated_at.timestamp(),
            ..row
        }
        .try_into()
        .map(Some)
    }

    async fn approve_by_admin(&self, device_id: Id) -> DeviceResult<Option<Device>> {
        let Some(row) = self.record(device_id).await? else {
            return Ok(None);
        };
        self.ensure_clear(device_id).await?;
        if row.state != DeviceState::Pending || row.pairing_accepting_public_key.is_some() {
            return Ok(None);
        }
        let updated_at = now();
        self.update(
            device_id,
            vec![
                assignment("state", Value::Integer(DeviceState::Approved as i64)),
                assignment("updated_at", Value::Integer(updated_at.timestamp())),
            ],
        )
        .await?;
        DeviceRow {
            enrollment_code_hash: None,
            enrollment_expires_at: None,
            state: DeviceState::Approved,
            updated_at: updated_at.timestamp(),
            ..row
        }
        .try_into()
        .map(Some)
    }

    async fn rename(&self, device_id: Id, name: String) -> DeviceResult<Option<Device>> {
        let Some(row) = self.record(device_id).await? else {
            return Ok(None);
        };
        self.ensure_clear(device_id).await?;
        if row.state == DeviceState::Revoked {
            return Ok(None);
        }
        let updated_at = now();
        self.update(
            device_id,
            vec![
                assignment("name", Value::Text(name.clone())),
                assignment("updated_at", Value::Integer(updated_at.timestamp())),
            ],
        )
        .await?;
        DeviceRow {
            name,
            updated_at: updated_at.timestamp(),
            ..row
        }
        .try_into()
        .map(Some)
    }

    async fn revoke(&self, device_id: Id, protected_public_key: &str) -> DeviceResult<bool> {
        let Some(row) = self.record(device_id).await? else {
            return Ok(false);
        };
        self.ensure_clear(device_id).await?;
        if row.public_key == protected_public_key {
            return Ok(false);
        }
        if row.state == DeviceState::Revoked {
            return Ok(true);
        }
        let rows = self.records().await?;
        for other in rows
            .iter()
            .filter(|other| other.state == DeviceState::Approved)
        {
            self.ensure_clear(other.id).await?;
        }
        if row.state == DeviceState::Approved
            && rows
                .iter()
                .filter(|other| other.state == DeviceState::Approved)
                .count()
                <= 1
        {
            return Ok(false);
        }
        let updated_at = now();
        self.update(
            device_id,
            vec![
                assignment("state", Value::Integer(DeviceState::Revoked as i64)),
                assignment("revoked_at", Value::Integer(updated_at.timestamp())),
                assignment("updated_at", Value::Integer(updated_at.timestamp())),
            ],
        )
        .await?;
        Ok(true)
    }

    async fn revoke_self(&self, public_key: &str) -> DeviceResult<bool> {
        let rows = self.records().await?;
        let mut found = false;
        for row in rows.into_iter().filter(|row| row.public_key == public_key) {
            found = true;
            self.ensure_clear(row.id).await?;
            if row.state == DeviceState::Revoked {
                continue;
            }
            let updated_at = now();
            self.update(
                row.id,
                vec![
                    assignment("state", Value::Integer(DeviceState::Revoked as i64)),
                    assignment("revoked_at", Value::Integer(updated_at.timestamp())),
                    assignment("updated_at", Value::Integer(updated_at.timestamp())),
                ],
            )
            .await?;
        }
        Ok(found)
    }
}

#[derive(Clone, Debug)]
struct DeviceRow {
    id: Uuid,
    name: String,
    public_key: String,
    address: String,
    admin_allowed: bool,
    enrollment_code_hash: Option<Vec<u8>>,
    enrollment_expires_at: Option<i64>,
    pairing_accepting_public_key: Option<String>,
    state: DeviceState,
    approved_at: Option<i64>,
    revoked_at: Option<i64>,
    created_at: i64,
    updated_at: i64,
}

impl FromRow for DeviceRow {
    fn from_row(row: &Row, columns: &[&str]) -> Result<Self, FromRowError> {
        let state = ofdb_sql::decode::<i64>(ofdb_sql::value(row, columns, "state")?, "state")?;
        let state = match state {
            0 => DeviceState::Pending,
            1 => DeviceState::Approved,
            2 => DeviceState::Revoked,
            _ => {
                return Err(FromRowError::InvalidValue {
                    column: "state".into(),
                    expected: ofdb_sql::ValueType::Integer,
                    actual: ofdb_sql::ValueType::Integer,
                });
            }
        };
        Ok(Self {
            id: ofdb_sql::decode(ofdb_sql::value(row, columns, "id")?, "id")?,
            name: ofdb_sql::decode(ofdb_sql::value(row, columns, "name")?, "name")?,
            public_key: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "public_key")?,
                "public_key",
            )?,
            address: ofdb_sql::decode(ofdb_sql::value(row, columns, "address")?, "address")?,
            admin_allowed: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "admin_allowed")?,
                "admin_allowed",
            )?,
            enrollment_code_hash: None,
            enrollment_expires_at: None,
            pairing_accepting_public_key: None,
            state,
            approved_at: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "approved_at")?,
                "approved_at",
            )?,
            revoked_at: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "revoked_at")?,
                "revoked_at",
            )?,
            created_at: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "created_at")?,
                "created_at",
            )?,
            updated_at: ofdb_sql::decode(
                ofdb_sql::value(row, columns, "updated_at")?,
                "updated_at",
            )?,
        })
    }
}

impl TryFrom<DeviceRow> for Device {
    type Error = DeviceError;

    fn try_from(row: DeviceRow) -> DeviceResult<Self> {
        Ok(Self {
            id: row.id,
            name: row.name,
            public_key: row.public_key,
            address: row.address,
            admin_allowed: row.admin_allowed,
            state: row.state,
            created_at: timestamp(row.created_at)?,
            updated_at: timestamp(row.updated_at)?,
            revoked_at: row.revoked_at.map(timestamp).transpose()?,
        })
    }
}

impl From<DeviceRow> for Row {
    fn from(row: DeviceRow) -> Self {
        Self::new(vec![
            Value::Uuid(row.id),
            Value::Text(row.name),
            Value::Text(row.public_key),
            Value::Text(row.address),
            Value::Bool(row.admin_allowed),
            Value::Integer(row.state as i64),
            row.approved_at.map_or(Value::Null, Value::Integer),
            row.revoked_at.map_or(Value::Null, Value::Integer),
            Value::Integer(row.created_at),
            Value::Integer(row.updated_at),
        ])
    }
}

#[must_use]
pub fn device_key(table: &str, id: Id) -> Row {
    Row::new(vec![if table == TABLE {
        Value::Uuid(id)
    } else {
        Value::Text(id.to_string())
    }])
}

async fn matches_pairing_receipt(
    transaction: &mut ofdb_sql::Transaction,
    id: Id,
    fields: &[Value],
    accepting: &str,
) -> DeviceResult<bool> {
    for (table, key) in [
        (
            "local_device_pairing_requests",
            Row::new(vec![Value::Text(id.to_string())]),
        ),
        (
            "local_device_enrollments",
            device_key("local_device_enrollments", id),
        ),
    ] {
        if !transaction
            .row_conflicts(table, &key)
            .await
            .map_err(db_error)?
            .is_empty()
        {
            return Ok(false);
        }
    }
    let results = transaction
        .translate_and_execute_with_params(
            "SELECT requester, public_key, name, address, accepting_public_key FROM local_device_pairing_requests WHERE device_id = ?",
            Some(&QueryParams::Positional(vec![Value::Text(
                id.to_string(),
            )])),
            &SqlTranslator,
        )
        .await
        .map_err(db_error)?;
    let [receipt] = results[0].rows.as_slice() else {
        return Ok(false);
    };
    if receipt.values != fields {
        return Ok(false);
    }
    let results = transaction
        .translate_and_execute_with_params(
            "SELECT pairing_accepting_public_key FROM local_device_enrollments WHERE device_id = ?",
            Some(&QueryParams::Positional(vec![Value::Text(id.to_string())])),
            &SqlTranslator,
        )
        .await
        .map_err(db_error)?;
    let [enrollment] = results[0].rows.as_slice() else {
        return Ok(false);
    };
    Ok(enrollment.values == [Value::Text(accepting.to_owned())])
}

async fn pairing_endpoint(
    transaction: &mut ofdb_sql::Transaction,
    key: &str,
) -> DeviceResult<Option<DeviceRow>> {
    let Query::Select(mut query) = select() else {
        unreachable!("Device query is a Select")
    };
    query.predicate = Some(equals("public_key", Value::Text(key.to_owned())));
    let result = transaction
        .execute(vec![Statement::Query(Query::Select(query))])
        .await
        .map_err(db_error)?;
    let mut devices = result[0].rows_as::<DeviceRow>().map_err(row_error)?;
    let row = devices.pop();
    if !devices.is_empty() {
        return Err(DeviceError::InvalidInput(
            "ambiguous Device endpoint".into(),
        ));
    }
    if let Some(row) = &row
        && !transaction
            .row_conflicts(TABLE, &device_key(TABLE, row.id))
            .await
            .map_err(db_error)?
            .is_empty()
    {
        return Err(DeviceError::InvalidInput("conflicted device".into()));
    }
    Ok(row)
}

fn local_enrollment_insert(row: &DeviceRow) -> Query {
    Query::Insert(QueryInsert {
        table: "local_device_enrollments".into(),
        row: Row::new(vec![
            Value::Text(row.id.to_string()),
            row.enrollment_code_hash
                .clone()
                .map_or(Value::Null, Value::Blob),
            row.enrollment_expires_at
                .map_or(Value::Null, Value::Integer),
            row.pairing_accepting_public_key
                .clone()
                .map_or(Value::Null, Value::Text),
        ]),
        returning: None,
    })
}

fn local_enrollment_delete(id: Id) -> Query {
    Query::Delete(QueryDelete {
        from: QueryFrom {
            table: "local_device_enrollments".into(),
            joins: vec![],
        },
        predicate: Some(QueryExpr::Equals(
            Box::new(QueryExpr::Value(QueryExprValue::Column(QueryColumn::new(
                "local_device_enrollments".into(),
                "device_id".into(),
            )))),
            Box::new(QueryExpr::Value(QueryExprValue::Value(Value::Text(
                id.to_string(),
            )))),
        )),
        returning: None,
    })
}

fn now() -> DateTime<Utc> {
    Utc::now()
        .with_nanosecond(0)
        .expect("zero nanoseconds is valid")
}

fn timestamp(value: i64) -> DeviceResult<DateTime<Utc>> {
    DateTime::from_timestamp(value, 0)
        .ok_or_else(|| DeviceError::InvalidInput("invalid device timestamp".into()))
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "map_err supplies an owned QueryError to this adapter"
)]
fn db_error(error: ofdb_sql::QueryError) -> DeviceError {
    DeviceError::InvalidInput(error.to_string())
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "map_err supplies an owned FromRowError to this adapter"
)]
fn row_error(error: FromRowError) -> DeviceError {
    DeviceError::InvalidInput(error.to_string())
}

fn from() -> QueryFrom {
    QueryFrom {
        table: TABLE.into(),
        joins: vec![],
    }
}

fn column(name: &str) -> QueryColumn {
    QueryColumn::new(TABLE.into(), name.into())
}

fn equals(name: &str, value: Value) -> QueryExpr {
    QueryExpr::Equals(
        Box::new(QueryExpr::Value(QueryExprValue::Column(column(name)))),
        Box::new(QueryExpr::Value(QueryExprValue::Value(value))),
    )
}

fn assignment(name: &str, value: Value) -> QueryUpdateAssignment {
    QueryUpdateAssignment {
        column: column(name),
        value: QueryExprValue::Value(value),
    }
}

fn select() -> Query {
    Query::Select(QuerySelect {
        from: from(),
        projection: COLUMNS.into_iter().map(column).collect(),
        distinct: false,
        predicate: None,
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
    use std::{
        sync::Arc,
        time::{SystemTime, UNIX_EPOCH},
    };

    use of_model::device::contract::device_state::DeviceState;
    use ofdb_sql::Database;

    use crate::{device_repo::DeviceRepo, ofdb::device_repo::DbDeviceRepo};

    async fn repo() -> DbDeviceRepo {
        let engine = Arc::new(ofdb_sql::Database::in_memory());
        crate::ofdb::schema::up(&engine)
            .await
            .expect("initialize replica schema");
        DbDeviceRepo::new(engine.client())
    }

    #[tokio::test]
    async fn enrollment_secrets_are_local_durable_and_removed_on_approval() {
        let path = std::env::temp_dir().join(format!(
            "local-enrollment-{}.redb",
            of_model::id::Id::now_v7()
        ));
        let pending;
        let paired;
        {
            let database = Arc::new(Database::open(&path).expect("open local identity"));
            crate::ofdb::schema::up(&database)
                .await
                .expect("initialize new schema");
            let repo = DbDeviceRepo::new(Arc::clone(&database).client());
            repo.create("primary".into(), "primary".into(), "addr".into(), vec![], 0)
                .await
                .expect("approve first local device");
            pending = repo
                .create(
                    "pending".into(),
                    "pending".into(),
                    "addr".into(),
                    vec![42; 32],
                    chrono::Utc::now().timestamp() + 300,
                )
                .await
                .expect("store local enrollment")
                .id;
            paired = repo
                .create_pairing(
                    "paired".into(),
                    "paired".into(),
                    "addr".into(),
                    "primary".into(),
                )
                .await
                .expect("store local pairing")
                .id;
            let rows = database
                .export_history()
                .await
                .expect("export Device history");
            for id in [pending, paired] {
                assert_eq!(id.get_version_num(), 7);
                assert!(rows.iter().any(|unit| matches!(&unit.key,
                    ofdb_sql::history::SyncKey::Row { table, row } if table == "devices" && row == &id
                )));
                assert!(!rows.iter().any(|unit| matches!(&unit.key,
                    ofdb_sql::history::SyncKey::Row { table, row } if table == "local_device_enrollments" && row == &id
                )));
            }
            let public = database
                .client()
                .translate_and_execute("SELECT * FROM devices", &ofdb_sql::SqlTranslator)
                .await
                .expect("query syncable devices")
                .remove(0);
            assert!(public.columns.iter().all(|column| {
                ![
                    "enrollment_code_hash",
                    "enrollment_expires_at",
                    "pairing_accepting_public_key",
                ]
                .contains(&column.name.as_str())
            }));
        }
        {
            let database = Arc::new(Database::open(&path).expect("reopen identity offline"));
            let repo = DbDeviceRepo::new(Arc::clone(&database).client());
            assert!(
                repo.approve(pending, &[0; 32])
                    .await
                    .expect("wrong enrollment code denies")
                    .is_none()
            );
            assert!(
                repo.approve(pending, &[42; 32])
                    .await
                    .expect("stored code approves")
                    .is_some()
            );
            assert_eq!(
                repo.pending_pairing(paired)
                    .await
                    .expect("pending pairing persisted")
                    .expect("local pairing exists")
                    .1,
                "primary"
            );
            assert!(
                repo.approve_pairing(paired)
                    .await
                    .expect("approve local pairing")
                    .is_some()
            );
            let rows = database
                .client()
                .translate_and_execute(
                    "SELECT device_id FROM local_device_enrollments",
                    &ofdb_sql::SqlTranslator,
                )
                .await
                .expect("read local pending workflow");
            assert!(rows[0].rows.is_empty());
        }
        std::fs::remove_file(path).expect("remove enrollment fixture");
    }

    #[tokio::test]
    async fn installation_devices_pair_without_user_ownership() {
        let repo = repo().await;
        let enrolled = repo
            .create(
                "primary".into(),
                "primary-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create first Installation Device");
        assert_eq!(enrolled.state, DeviceState::Approved);
        assert_eq!(
            repo.list().await.expect("list Installation Devices"),
            [enrolled]
        );

        let paired = repo
            .create_pairing(
                "paired".into(),
                "paired-key".into(),
                "address".into(),
                "primary-key".into(),
            )
            .await
            .expect("create paired Device");
        assert_eq!(paired.state, DeviceState::Pending);
        let approved = repo
            .approve_pairing(paired.id)
            .await
            .expect("approve pairing")
            .expect("paired Device exists");
        assert_eq!(approved.state, DeviceState::Approved);
        assert_eq!(
            repo.list().await.expect("list Installation Devices")[1],
            approved
        );
    }

    #[tokio::test]
    async fn listing_and_mutations_are_installation_scoped() {
        let repo = repo().await;
        let first = repo
            .create(
                "primary".into(),
                "primary-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create first Device");
        let second = repo
            .create(
                "secondary".into(),
                "secondary-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create pending Device");
        let second = repo
            .approve_by_admin(second.id)
            .await
            .expect("approve enrollment")
            .expect("pending Device exists");
        assert_eq!(
            repo.list()
                .await
                .expect("list all Installation Devices")
                .len(),
            2
        );

        let renamed = repo
            .rename(second.id, "renamed".into())
            .await
            .expect("rename Device")
            .expect("Device exists");
        assert_eq!(renamed.name, "renamed");
        assert!(
            repo.revoke(second.id, &first.public_key)
                .await
                .expect("revoke Device")
        );
        assert_eq!(
            repo.get(second.id)
                .await
                .expect("read revoked Device")
                .expect("Device exists")
                .state,
            DeviceState::Revoked
        );
        assert!(
            !repo
                .revoke(first.id, "another-key")
                .await
                .expect("keep the last approved Device")
        );
    }

    #[tokio::test]
    async fn revoked_timestamp_denies_approved_transport_without_signer_evidence() {
        let repo = repo().await;
        let device = repo
            .create(
                "approved".into(),
                "transport-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create approved Device");
        repo.engine
            .translate_and_execute(
                &format!(
                    "UPDATE devices SET revoked_at = 1 WHERE id = CAST('{}' AS UUID)",
                    device.id
                ),
                &ofdb_sql::SqlTranslator,
            )
            .await
            .expect("retain contradictory approved state with explicit revocation");
        assert!(
            repo.find_approved_by_public_key("transport-key")
                .await
                .expect("resolve revoked endpoint")
                .is_none()
        );
        assert!(
            repo.list_approved()
                .await
                .expect("list trusted endpoints")
                .is_empty()
        );
        assert!(
            !repo
                .are_approved("transport-key", "transport-key")
                .await
                .expect("check current endpoint admission")
        );
    }

    #[tokio::test]
    async fn transport_key_resolves_only_to_one_approved_device() {
        let repo = repo().await;
        let approved = repo
            .create(
                "approved".into(),
                "transport-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create approved device");
        assert_eq!(
            repo.find_approved_by_public_key("transport-key")
                .await
                .expect("resolve approved transport key"),
            Some(approved)
        );
        assert!(
            repo.find_approved_by_public_key("unknown-key")
                .await
                .expect("resolve unknown transport key")
                .is_none()
        );

        repo.create(
            "pending".into(),
            "pending-key".into(),
            "address".into(),
            vec![1],
            i64::MAX,
        )
        .await
        .expect("create pending device");
        assert!(
            repo.find_approved_by_public_key("pending-key")
                .await
                .expect("resolve pending transport key")
                .is_none()
        );
        assert!(
            repo.revoke_self("transport-key")
                .await
                .expect("revoke approved Device")
        );
        assert!(
            repo.find_approved_by_public_key("transport-key")
                .await
                .expect("revoked transport key denies")
                .is_none()
        );
    }

    struct Channel {
        sender: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
        receiver: tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
    }

    impl ofdb_sql::history::SyncTransport for Channel {
        type Error = &'static str;

        async fn send(&mut self, frame: Vec<u8>) -> Result<(), Self::Error> {
            self.sender.send(frame).map_err(|_| "closed")
        }

        async fn receive(&mut self) -> Result<Vec<u8>, Self::Error> {
            self.receiver.recv().await.ok_or("closed")
        }
    }

    async fn sync_devices(source: &Database, destination: &Database) {
        let (a, ar) = tokio::sync::mpsc::unbounded_channel();
        let (b, br) = tokio::sync::mpsc::unbounded_channel();
        let mut left = Channel {
            sender: a,
            receiver: br,
        };
        let mut right = Channel {
            sender: b,
            receiver: ar,
        };
        let config = ofdb_sql::history::SessionConfig::default();
        let (sent, received) = tokio::join!(
            source.exchange_history(
                &mut left,
                &config,
                ofdb_sql::history::SyncRole::Initiator,
                &["devices"],
                |_, _, _| Ok(()),
                |_| Ok(()),
                || async { Ok(()) },
            ),
            destination.exchange_history(
                &mut right,
                &config,
                ofdb_sql::history::SyncRole::Responder,
                &["devices"],
                |_, _, _| Ok(()),
                |_| Ok(()),
                || async { Ok(()) },
            ),
        );
        sent.expect("send public Device fixture");
        received.expect("receive public Device fixture");
    }

    #[tokio::test]
    async fn approved_identity_requires_no_local_enrollment_workflow() {
        let source_owner = Database::in_memory();
        crate::ofdb::schema::up(&source_owner)
            .await
            .expect("source schema");
        let source = DbDeviceRepo::new(source_owner.client());
        let approved = source
            .create(
                "approved".into(),
                "approved-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create approved Device");
        source
            .create(
                "pending".into(),
                "pending-key".into(),
                "pending-address".into(),
                vec![42; 32],
                i64::MAX,
            )
            .await
            .expect("create unrelated local enrollment");
        let public = Arc::new(Database::in_memory());
        crate::ofdb::schema::up(&public)
            .await
            .expect("initialize public Device schema");
        public
            .client()
            .translate_and_execute(
                "DROP TABLE local_device_enrollments",
                &ofdb_sql::SqlTranslator,
            )
            .await
            .expect("exclude local workflow from public-only fixture");
        sync_devices(&source_owner, &public).await;
        let public_repo = DbDeviceRepo::new(public.client());
        assert_eq!(
            public_repo
                .find_approved_by_public_key("approved-key")
                .await
                .expect("public approval does not require any local enrollment table"),
            Some(approved)
        );
        assert!(
            public_repo
                .find_approved_by_public_key("pending-key")
                .await
                .expect("public pending Device is not trusted")
                .is_none()
        );
        assert!(public_repo.list().await.is_err());
    }

    #[tokio::test]
    async fn transport_key_rejects_duplicates_in_every_state() {
        for state in [
            DeviceState::Pending,
            DeviceState::Approved,
            DeviceState::Revoked,
        ] {
            let repo = repo().await;
            repo.create(
                "approved".into(),
                "transport-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create approved Device");
            repo.engine
                .translate_and_execute("DROP INDEX devices_public_key", &ofdb_sql::SqlTranslator)
                .await
                .expect("allow ambiguous endpoint fixture");
            let duplicate = repo
                .create(
                    "duplicate".into(),
                    "transport-key".into(),
                    "other-address".into(),
                    vec![1],
                    i64::MAX,
                )
                .await
                .expect("create duplicate endpoint");
            if state == DeviceState::Approved {
                repo.approve(duplicate.id, &[1])
                    .await
                    .expect("approve duplicate")
                    .expect("pending duplicate exists");
            } else if state == DeviceState::Revoked {
                repo.revoke(duplicate.id, "another-key")
                    .await
                    .expect("revoke duplicate");
            }
            assert!(
                repo.find_approved_by_public_key("transport-key")
                    .await
                    .expect("ambiguous endpoint denies regardless of duplicate state")
                    .is_none()
            );
        }
    }

    #[tokio::test]
    async fn approved_identity_requires_current_conflict_clear_device() {
        let first_database = Database::in_memory();
        crate::ofdb::schema::up(&first_database)
            .await
            .expect("first schema");
        let first = DbDeviceRepo::new(first_database.client());
        let device = first
            .create(
                "node".into(),
                "transport-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create approved Device");
        let second_database = Database::in_memory();
        crate::ofdb::schema::up(&second_database)
            .await
            .expect("second schema");
        let second = DbDeviceRepo::new(second_database.client());
        sync_devices(&first_database, &second_database).await;
        for (repo, name) in [(&first, "node-a"), (&second, "node-b")] {
            repo.engine
                .translate_and_execute(
                    &format!(
                        "UPDATE devices SET name = '{name}' WHERE id = CAST('{}' AS UUID)",
                        device.id
                    ),
                    &ofdb_sql::SqlTranslator,
                )
                .await
                .expect("concurrent Installation Device update");
        }
        sync_devices(&first_database, &second_database).await;
        for repo in [&first, &second] {
            assert!(matches!(
                repo.find_approved_by_public_key("transport-key").await,
                Err(of_model::device_error::DeviceError::InvalidInput(message)) if message == "conflicted device"
            ));
        }
    }

    #[tokio::test]
    async fn trusted_devices_are_installation_scoped_and_approval_bound() {
        let repo = repo().await;
        let first = repo
            .create(
                "first".into(),
                "key-a".into(),
                "addr-a".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create first approved Device");
        let second = repo
            .create(
                "second".into(),
                "key-b".into(),
                "addr-b".into(),
                vec![1],
                i64::MAX,
            )
            .await
            .expect("create pending Device");
        assert_eq!(
            repo.list_approved().await.expect("list approved Devices"),
            [of_model::device::contract::trusted_device::TrustedDevice {
                public_key: first.public_key.clone(),
                address: first.address.clone(),
            }]
        );
        repo.approve(second.id, &[1])
            .await
            .expect("approve Device")
            .expect("pending Device exists");
        assert_eq!(
            repo.list_approved()
                .await
                .expect("list all trusted Devices")
                .len(),
            2
        );
        assert!(
            repo.revoke(second.id, &first.public_key)
                .await
                .expect("revoke Device")
        );
        assert_eq!(
            repo.list_approved()
                .await
                .expect("list trusted Devices after revocation")
                .len(),
            1
        );
        assert!(
            !repo
                .revoke(of_model::id::Id::now_v7(), &first.public_key)
                .await
                .expect("unknown Device denies revocation")
        );
        assert_eq!(
            repo.list_approved()
                .await
                .expect("first Device remains trusted")[0]
                .public_key,
            first.public_key
        );
    }

    #[tokio::test]
    async fn installation_devices_survive_database_reopen() {
        let path = std::env::temp_dir().join(format!(
            "management-device-reopen-{}-{}.redb",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock is after Unix epoch")
                .as_nanos()
        ));
        let enrolled_id;
        let paired_id;
        {
            let engine: Arc<Database> =
                Arc::new(Database::open(&path).expect("open durable test database"));
            crate::ofdb::schema::up(&engine)
                .await
                .expect("initialize replica schema");
            let repo = DbDeviceRepo::new(engine.client());
            let enrolled = repo
                .create(
                    "primary".into(),
                    "primary-key".into(),
                    "address".into(),
                    Vec::new(),
                    0,
                )
                .await
                .expect("create enrolled device");
            let paired = repo
                .create_pairing(
                    "paired".into(),
                    "paired-key".into(),
                    "address".into(),
                    "primary-key".into(),
                )
                .await
                .expect("create paired device");
            repo.approve_pairing(paired.id)
                .await
                .expect("approve pairing")
                .expect("paired device exists");
            enrolled_id = enrolled.id;
            paired_id = paired.id;
        }

        {
            let engine: Arc<Database> =
                Arc::new(Database::open(&path).expect("reopen durable test database"));
            let repo = DbDeviceRepo::new(engine.client());
            let devices = repo.list().await.expect("load devices after reopen");
            let enrolled = devices
                .iter()
                .find(|device| device.id == enrolled_id)
                .expect("enrolled device exists after reopen");
            let paired = devices
                .iter()
                .find(|device| device.id == paired_id)
                .expect("paired device exists after reopen");
            assert_eq!(enrolled.state, DeviceState::Approved);
            assert_eq!(paired.state, DeviceState::Approved);
            assert_eq!(enrolled.public_key, "primary-key");
            assert_eq!(paired.public_key, "paired-key");
        }
        std::fs::remove_file(path).expect("remove durable test database");
    }

    #[tokio::test]
    async fn installation_device_creation_requires_no_user_identity() {
        let repo = repo().await;
        let device = repo
            .create(
                "ownerless".into(),
                "ownerless-key".into(),
                "address".into(),
                Vec::new(),
                0,
            )
            .await
            .expect("create Installation Device without a User owner");
        assert_eq!(device.state, DeviceState::Approved);
        assert!(repo.has_any().await.expect("check Device records"));
    }

    #[tokio::test]
    async fn pairing_rejects_pending_approver() {
        let repo = repo().await;
        repo.create(
            "primary".into(),
            "primary-key".into(),
            "address".into(),
            Vec::new(),
            0,
        )
        .await
        .expect("create first device");
        repo.create(
            "pending".into(),
            "pending-key".into(),
            "address".into(),
            Vec::new(),
            0,
        )
        .await
        .expect("create pending device");

        assert!(
            repo.create_pairing(
                "paired".into(),
                "paired-key".into(),
                "address".into(),
                "pending-key".into(),
            )
            .await
            .is_err()
        );
    }
}
