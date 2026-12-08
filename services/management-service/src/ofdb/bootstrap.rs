use chrono::Utc;
use of_model::id::Id;
use of_model::idp::contract::permission_evaluation::{INSTALLATION_POLICY_ID, IdentityAction};
use of_model::management_error::{ManagementError, ManagementResult};
use ofdb_sql::{Client, QueryParams, QueryResult, Transaction, Value};

use crate::INITIAL_ADMINISTRATOR_ACTIONS;
use crate::service::APPLICATION_POLICY_ADMINISTRATION;

use super::insert::{db_error, policy_insert, returned_id};

pub const ADMINISTRATOR: &str = "admin";
pub const MANAGEMENT_APPLICATION_RECEIPT_PREFIX: &str = "management_application=";

const CLIENT_ADMINISTRATION: [IdentityAction; 4] = [
    IdentityAction::ClientsRead,
    IdentityAction::ClientsCreate,
    IdentityAction::ClientsUpdate,
    IdentityAction::ClientsDelete,
];

/// Provision the original administrator on the Installation's identity owner.
/// Setup retries do not change policy, including after a grant or policy is deleted.
///
/// # Errors
///
/// Returns an error for invalid administrator grants or a database failure.
pub async fn provision_initial_administrator(
    client: &Client,
    user_id: Id,
    actions: &[IdentityAction],
) -> ManagementResult<()> {
    provision_administrator(client, user_id, actions, None).await
}

/// Assign the initial administrator explicit Installation grants in the Management Application.
///
/// # Errors
/// Returns an error for an invalid Application ID or failed administrator provisioning.
pub async fn provision_initial_operator(
    client: &Client,
    user: Id,
    management_application: Id,
) -> ManagementResult<()> {
    if management_application.is_nil() {
        return Err(ManagementError::InvalidInput(
            "Management Application must not be the legacy Installation policy".into(),
        ));
    }
    provision_administrator(
        client,
        user,
        &INITIAL_ADMINISTRATOR_ACTIONS,
        Some(management_application),
    )
    .await
}

async fn provision_administrator(
    client: &Client,
    user_id: Id,
    actions: &[IdentityAction],
    management_application: Option<Id>,
) -> ManagementResult<()> {
    let mut names = Vec::with_capacity(actions.len());
    for action in actions {
        let name = action.permission();
        if action.application_scoped() || name == "*" || names.contains(&name) {
            return Err(ManagementError::InvalidInput(
                "administrator permissions must be unique explicit installation actions".into(),
            ));
        }
        names.push(name);
    }
    if user_id.is_nil()
        || !names.contains(&IdentityAction::DevicePairingRead.permission())
        || !names.contains(&IdentityAction::DevicePairingUpdate.permission())
    {
        return Err(ManagementError::InvalidInput(
            "administrator requires a valid User and both device-pairing permissions".into(),
        ));
    }
    names.sort_unstable();
    let mut tx = client.transaction().await.map_err(db_error)?;
    if let Err(error) = provision(&mut tx, user_id, &names, management_application).await {
        tx.rollback().await.map_err(db_error)?;
        return Err(error);
    }
    tx.commit().await.map_err(db_error)
}

/// Grant Client administration in the seeded login Application on a new dev fixture.
///
/// # Errors
/// Returns an error if the fixture policy cannot be created.
pub async fn provision_seeded_application_admin(
    client: &Client,
    application: Id,
    user: Id,
) -> ManagementResult<()> {
    let mut tx = client.transaction().await.map_err(db_error)?;
    if let Err(error) = provision_role(
        &mut tx,
        application,
        &Value::Uuid(user),
        Utc::now().timestamp(),
        CLIENT_ADMINISTRATION
            .into_iter()
            .map(IdentityAction::permission),
    )
    .await
    {
        tx.rollback().await.map_err(db_error)?;
        return Err(error);
    }
    tx.commit().await.map_err(db_error)
}

async fn provision(
    tx: &mut Transaction,
    user: Id,
    names: &[&'static str],
    management_application: Option<Id>,
) -> ManagementResult<()> {
    let key = Value::Text(ADMINISTRATOR.into());
    let user = Value::Uuid(user);
    let mut inventory = names.join("\n");
    if let Some(application) = management_application {
        inventory.insert_str(
            0,
            &format!("{MANAGEMENT_APPLICATION_RECEIPT_PREFIX}{application}\n"),
        );
    }
    // The receipt commits with the grants and prevents setup from reissuing deleted policy.
    let receipt = execute(
        tx,
        "SELECT user_id, actions FROM administrator_provisioning WHERE name = $1",
        QueryParams::Positional(vec![key.clone()]),
    )
    .await?;
    if let Some(row) = receipt.first().and_then(|result| result.rows.first()) {
        return if matches!(row.values.as_slice(), [stored_user, Value::Text(stored)]
            if *stored_user == user && *stored == inventory)
        {
            Ok(())
        } else {
            Err(ManagementError::InvalidInput(
                "initial administrator setup already used different grants".into(),
            ))
        };
    }
    let now = Utc::now().timestamp();
    let default_inventory = INITIAL_ADMINISTRATOR_ACTIONS
        .iter()
        .all(|action| names.contains(&action.permission()))
        && names.iter().all(|name| {
            INITIAL_ADMINISTRATOR_ACTIONS
                .iter()
                .any(|action| action.permission() == *name)
                || *name == IdentityAction::StorageCatalogRead.permission()
                || *name == IdentityAction::StorageSelectionManage.permission()
        });
    let policy_grants = APPLICATION_POLICY_ADMINISTRATION
        .into_iter()
        .filter(|_| default_inventory);
    let client_grants = CLIENT_ADMINISTRATION
        .into_iter()
        .filter(|_| management_application.is_some())
        .map(IdentityAction::permission)
        .chain(
            management_application
                .is_some()
                .then_some(IdentityAction::StorageCatalogRead.permission()),
        )
        .chain(
            management_application
                .is_some()
                .then_some(IdentityAction::StorageSelectionManage.permission()),
        );
    provision_role(
        tx,
        management_application.unwrap_or(INSTALLATION_POLICY_ID),
        &user,
        now,
        names
            .iter()
            .copied()
            .chain(policy_grants)
            .chain(client_grants),
    )
    .await?;
    execute(
        tx,
        "INSERT INTO administrator_provisioning (name, user_id, actions) VALUES ($1, $2, $3)",
        QueryParams::Positional(vec![key, user, Value::Text(inventory)]),
    )
    .await?;
    Ok(())
}

async fn provision_role(
    tx: &mut Transaction,
    application: Id,
    user: &Value,
    now: i64,
    permissions: impl Iterator<Item = &'static str>,
) -> ManagementResult<()> {
    let (sql, params) = policy_insert("roles", application, ADMINISTRATOR, None, now);
    let role = returned_id(&execute(tx, &sql, params).await?)?;
    for name in permissions {
        let (sql, params) = policy_insert("permissions", application, name, None, now);
        let permission = returned_id(&execute(tx, &sql, params).await?)?;
        execute(tx,
            "INSERT INTO role_permissions (role_id, permission_id, created_at, updated_at) VALUES ($1, $2, $3, $3)",
            QueryParams::Positional(vec![Value::Uuid(role), Value::Uuid(permission), Value::Integer(now)]),
        ).await?;
    }
    execute(tx,
        "INSERT INTO application_user_roles (user_id, application_id, role_id, created_at, updated_at) VALUES ($1, $2, $3, $4, $4)",
        QueryParams::Positional(vec![user.clone(), Value::Uuid(application), Value::Uuid(role), Value::Integer(now)]),
    ).await?;
    Ok(())
}

async fn execute(
    tx: &mut Transaction,
    sql: &str,
    params: QueryParams,
) -> ManagementResult<Vec<QueryResult>> {
    // Keep the nested SQL transaction future off the setup worker's stack.
    Box::pin(tx.execute_sql(sql, Some(&params)))
        .await
        .map_err(db_error)
}
