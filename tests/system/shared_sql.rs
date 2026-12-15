use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use of_idp_client::apis::default_api as idp;
use of_storage_api_client::{
    apis::{
        Error, configuration::Configuration, resource_grants_api as grants,
        resources_api as storage, resources_sql_api as sql,
    },
    models::{
        EnsureDatabaseRequest, PutResourceGrantRequest, ResourceKind, ResourceMemberRole,
        SqlRequest, SqlResponse, SqlStatement,
    },
};
use serde_json::{json, to_value};

use of_model::id::Id;
use tokio::time::timeout;
use tokio_tungstenite::{connect_async_tls_with_config, tungstenite::Message};

use super::{Node, authorization::second_user, filesystem::socket_connection};

pub async fn scenario() {
    let mut node = Node::new();
    node.independent_create(true).await;
    let session = node.login().await;
    let mut admin = node.config(&node.idp);
    admin.bearer_access_token = Some(node.exchange(&session, &node.idp, "").await);
    configure_sync_audience(&node, &admin).await;
    let (member_subject, member_session) = second_user(&node, &admin).await;
    let sync_token = node.exchange(&member_session, "storage:sync", "").await;
    let owner = storage_config(&node, &session).await;
    let member = storage_config(&node, &member_session).await;
    let database = storage::ensure_database(
        &owner,
        storage::EnsureDatabaseParams {
            ensure_database_request: EnsureDatabaseRequest::new("system-shared-sql".into()),
        },
    )
    .await
    .expect("owner creates SQL Resource");
    let id = &database.id;
    execute(
        &owner,
        id,
        &[
            "CREATE TABLE entries (id TEXT PRIMARY KEY)",
            "INSERT INTO entries (id) VALUES ('owner')",
        ],
    )
    .await
    .expect("owner seeds SQL Resource");
    let select = "SELECT id FROM entries ORDER BY id";
    assert!(
        matches!(execute(&member, id, &[select]).await,
        Err(Error::ResponseError(response)) if response.status.as_u16() == 404),
        "non-member cannot read the Resource"
    );

    grant(&owner, id, &member_subject, ResourceMemberRole::ReadWrite).await;
    let identity = (
        id.parse::<Id>().expect("SQL Resource UUID"),
        Id::now_v7(),
        1_u64,
        [0_u8; 32],
    );
    assert_eq!(
        attach(&node, &identity, &sync_token, Direction::Bidirectional).await,
        Attached::Accepted
    );
    let rows = execute(&member, id, &[select])
        .await
        .expect("member reads owner data");
    assert_eq!(
        to_value(&rows.results[0].rows).expect("SQL rows"),
        json!([[{"type":"text","value":"owner"}]])
    );
    execute(&member, id, &["INSERT INTO entries (id) VALUES ('member')"])
        .await
        .expect("read-write member writes into the owner Resource");

    grant(&owner, id, &member_subject, ResourceMemberRole::ReadOnly).await;
    assert!(
        matches!(execute(&member, id, &["DELETE FROM entries"]).await,
        Err(Error::ResponseError(response)) if response.status.as_u16() == 403),
        "read-only member cannot delete rows"
    );
    assert_eq!(
        attach(&node, &identity, &sync_token, Direction::Pull).await,
        Attached::Accepted
    );
    assert_eq!(
        attach(&node, &identity, &sync_token, Direction::Bidirectional).await,
        Attached::Unauthorized
    );
    let rows = execute(&owner, id, &[select])
        .await
        .expect("owner reads committed rows");
    assert_eq!(
        to_value(&rows.results[0].rows).expect("SQL rows"),
        json!([
            [{"type":"text","value":"member"}], [{"type":"text","value":"owner"}]
        ])
    );

    grants::revoke_resource_grant(
        &owner,
        grants::RevokeResourceGrantParams {
            kind: ResourceKind::Sql,
            resource_id: id.clone(),
            member_subject,
        },
    )
    .await
    .expect("owner revokes member grant");
    assert_eq!(
        attach(&node, &identity, &sync_token, Direction::Pull).await,
        Attached::Unavailable
    );
    assert!(
        matches!(execute(&member, id, &[select]).await,
        Err(Error::ResponseError(response)) if response.status.as_u16() == 404),
        "revoked member cannot read the Resource"
    );
}

async fn configure_sync_audience(
    node: &Node,
    admin: &of_idp_client::apis::configuration::Configuration,
) {
    let mut login = idp::get_register(
        admin,
        idp::GetRegisterParams {
            client_id: node.login.clone(),
        },
    )
    .await
    .expect("read fixture login Client");
    // The login fixture needs no trusted policy administration scope for this scenario.
    login.allowed_scopes = Some(vec!["openid".into()]);
    // Storage must also have permission to introspect sync-audience tokens.
    let application = idp::list_applications(
        admin,
        idp::ListApplicationsParams {
            offset: None,
            limit: None,
        },
    )
    .await
    .expect("list fixture Applications")
    .into_iter()
    .find(|application| application.uri == node.storage)
    .expect("Storage Application");
    let storage = idp::list_application_clients(
        admin,
        idp::ListApplicationClientsParams {
            application_id: application.id,
            offset: None,
            limit: None,
        },
    )
    .await
    .expect("list Storage service Clients")
    .into_iter()
    .find(|client| {
        client
            .allowed_scopes
            .as_deref()
            .is_some_and(|scopes| scopes == ["idp.token.validate"])
    })
    .expect("Storage introspection Client");
    for mut client in [login, storage] {
        client
            .allowed_audiences
            .get_or_insert_default()
            .push("storage:sync".into());
        idp::put_register(
            admin,
            idp::PutRegisterParams {
                client_id: client
                    .client_id
                    .clone()
                    .flatten()
                    .expect("fixture Client ID"),
                client_registration: client,
            },
        )
        .await
        .expect("allow sync audience on fixture Client");
    }
}

async fn storage_config(node: &Node, session: &str) -> Configuration {
    Configuration {
        base_path: node.storage.clone(),
        client: node.http.clone(),
        bearer_access_token: Some(node.exchange(session, "storage:databases", "").await),
        ..Default::default()
    }
}

async fn grant(owner: &Configuration, id: &str, member: &str, role: ResourceMemberRole) {
    grants::put_resource_grant(
        owner,
        grants::PutResourceGrantParams {
            kind: ResourceKind::Sql,
            resource_id: id.into(),
            put_resource_grant_request: PutResourceGrantRequest::new(
                member.into(),
                role,
                "AQ==".into(),
            ),
        },
    )
    .await
    .expect("owner sets member grant");
}

async fn execute(
    config: &Configuration,
    id: &str,
    statements: &[&str],
) -> Result<SqlResponse, Error<sql::ExecuteSqlError>> {
    sql::execute_sql(
        config,
        sql::ExecuteSqlParams {
            database_id: id.into(),
            sql_request: SqlRequest::new(
                statements
                    .iter()
                    .map(|sql| SqlStatement::new((*sql).into()))
                    .collect(),
            ),
        },
    )
    .await
}

type Identity = (Id, Id, u64, [u8; 32]);

#[derive(Clone, Copy)]
enum Direction {
    Pull = 1,
    Bidirectional = 2,
}

#[derive(Debug, PartialEq, Eq)]
enum Attached {
    Accepted,
    Unauthorized,
    Unavailable,
}

async fn attach(node: &Node, identity: &Identity, token: &str, direction: Direction) -> Attached {
    let (mut url, connector) = socket_connection(node);
    url.set_path("/storage/sync/ws");
    timeout(Duration::from_secs(30), async {
        let (mut socket, _) = connect_async_tls_with_config(url.as_str(), None, false, connector)
            .await
            .expect("verified SQL WebSocket connection");
        // Public v1 Postcard message tags: Hello=0, AttachRequest=1, OfdbSqlV7=0.
        socket
            .send(frame(&(
                0_u8,
                1_u16,
                &[] as &[u8],
                identity,
                [0_u8].as_slice(),
            )))
            .await
            .expect("send Hello");
        assert_eq!(
            payload(
                socket
                    .next()
                    .await
                    .expect("Hello reply")
                    .expect("read Hello")
            )[0],
            0
        );
        socket
            .send(frame(&(1_u8, identity, token.as_bytes(), direction as u8)))
            .await
            .expect("send AttachRequest");
        let reply = payload(
            socket
                .next()
                .await
                .expect("attach reply")
                .expect("read attach reply"),
        );
        match reply.as_slice() {
            [2, 1, ..] => Attached::Accepted,
            [4, 0] => Attached::Unauthorized,
            [4, 1] => Attached::Unavailable,
            _ => panic!("unexpected SQL WebSocket attach reply"),
        }
    })
    .await
    .expect("bounded SQL WebSocket attach")
}

fn frame(message: &impl serde::Serialize) -> Message {
    let bytes = postcard::to_allocvec(message).expect("serialize SQL sync message");
    let length = u32::try_from(bytes.len()).expect("frame length");
    let mut frame = vec![1, 0];
    frame.extend(length.to_le_bytes());
    frame.extend(&bytes);
    frame.extend(crc32fast::hash(&bytes).to_le_bytes());
    Message::Binary(frame.into())
}

fn payload(message: Message) -> Vec<u8> {
    let Message::Binary(frame) = message else {
        panic!("binary SQL sync frame expected")
    };
    assert!(frame.len() >= 10);
    assert_eq!(frame[..2], [1, 0]);
    let length = u32::from_le_bytes(frame[2..6].try_into().expect("length field")) as usize;
    assert_eq!(frame.len(), length + 10);
    let payload = &frame[6..6 + length];
    assert_eq!(frame[6 + length..], crc32fast::hash(payload).to_le_bytes());
    payload.to_vec()
}
