use std::{convert::Infallible, io, sync::Arc};

use data_node::resources::{
    Event, Exchange, ResourceStore, Resources, Stopped,
    api::{
        Create, Delete, Done, Ensure, Failure, FindByCreationKey, GetGrant, GetResidency, List,
        Open, PutGrant, Resolve, Session, Watermark,
    },
};
use db::Service;
use of_model::{
    id::Id,
    server::storage::{
        residency::ResidencyMode,
        sql::{SqlResponse, SqlStatement, SqlValue},
    },
    storage::resource_catalog::ResourceKind,
};
use ofdb_sql::{Database, SessionConfig, SyncRole, SyncTransport};
use storage_service::{GrantState, MemberRole, ResourceGrant, ResourceOwner};
use uuid::Uuid;

use super::support::{Credentials, Node, on_large_stack, provision};

const SQL: ResourceKind = ResourceKind::Sql;

fn owner() -> ResourceOwner {
    ResourceOwner {
        user_sub: Uuid::now_v7().to_string(),
        application_id: Uuid::now_v7(),
    }
}

fn open(owner: &ResourceOwner, id: Id, session: Session) -> Open {
    Open {
        owner: owner.clone(),
        id,
        read: true,
        write: true,
        session,
    }
}

async fn allow() -> Result<(), Infallible> {
    Ok(())
}

async fn execute(resources: &Resources, open: Open) -> Result<SqlResponse, Failure> {
    match resources.open(&open).await?.finish(allow).await {
        Ok(Done::Executed(response)) => Ok(response),
        Ok(done) => panic!("{done:?}"),
        Err(Stopped::Failed(failure)) => Err(failure),
        Err(Stopped::Refused(never)) => match never {},
    }
}

fn sql(sql: &str) -> Session {
    Session::SqlExecute(vec![SqlStatement {
        sql: sql.into(),
        params: Vec::new(),
    }])
}

async fn notes(resources: &Resources, owner: &ResourceOwner, id: Id) -> Vec<String> {
    let response = execute(
        resources,
        open(owner, id, sql("SELECT id FROM notes ORDER BY id")),
    )
    .await
    .expect("read");
    response.results[0]
        .rows
        .iter()
        .map(|row| match &row[0] {
            SqlValue::Text(id) => id.clone(),
            other => panic!("{other:?}"),
        })
        .collect()
}

/// One browser Replica that exchanges history through the session. Storage's check answers with
/// the second field.
struct Relay(Exchange, bool);

impl SyncTransport for Relay {
    type Error = io::Error;

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        loop {
            match self.0.next().await {
                Event::Frame(frame) => return Ok(frame),
                Event::Check(check) => self.allow(check).await?,
                Event::Ready | Event::Credit => {}
                Event::Finished(result) => {
                    return Err(io::Error::other(format!("{result:?}")));
                }
            }
        }
    }

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        while !self.0.can_send() {
            match self.0.next().await {
                Event::Check(check) => self.allow(check).await?,
                Event::Ready | Event::Credit => {}
                event => return Err(io::Error::other(format!("{event:?}"))),
            }
        }
        self.0
            .send(frame)
            .await
            .map_err(|failure| io::Error::other(format!("{failure:?}")))
    }
}

impl Relay {
    async fn allow(&mut self, check: u64) -> io::Result<()> {
        if !self.1 {
            return Err(io::Error::other("access withdrawn"));
        }
        self.0
            .allow(check)
            .await
            .map_err(|failure| io::Error::other(format!("{failure:?}")))
    }
}

async fn exchange(
    resources: &Resources,
    browser: &Database,
    open: &Open,
    allowed: bool,
) -> Result<(), String> {
    let mut relay = Relay(resources.open(open).await.expect("open"), allowed);
    browser
        .history_session()
        .exchange(
            &mut relay,
            &SessionConfig::default(),
            SyncRole::Initiator,
            || async { Ok(()) },
        )
        .await
        .map_err(|error| error.to_string())?;
    // The exchange is complete only after the Node applied it.
    let done = relay.0.finish(allow).await;
    match done {
        Ok(Done::Finished) => Ok(()),
        other => Err(format!("{other:?}")),
    }
}

#[test]
fn storage_uses_resources_that_its_node_holds() {
    on_large_stack(async {
        let root = tempfile::tempdir().expect("Node root");
        let keys = tempfile::tempdir().expect("credentials");
        let credentials = Credentials::issue(keys.path());
        let address = provision(root.path(), &credentials).await;
        let node = Node::start(root.path());
        let storage = Resources::connect(&credentials.connection("storage", address))
            .await
            .expect("Storage connection");
        let owner = owner();
        let list = || List {
            owner: owner.clone(),
            kind: SQL,
        };

        for service in ["idp", "management", "device"] {
            let other = Resources::connect(&credentials.connection(service, address))
                .await
                .expect("TLS connection");
            other.call(list()).await.expect_err(service);
        }
        let created = storage
            .call(Create {
                owner: owner.clone(),
                kind: SQL,
                name: Some("Notes".into()),
            })
            .await
            .expect("create");
        assert_eq!(storage.call(list()).await.expect("list")[0].id, created.id);

        grants_resolve_members(&storage, &owner, created.id).await;
        sessions_keep_to_the_allowed_operations(&storage, &owner, created.id).await;
        browsers_exchange_history(&storage, &owner, created.id).await;
        watermarks_follow_the_resource(&storage, &owner, created.id).await;

        node.stop();
        let node = Node::start(root.path());
        // The connection of a running service survives a Node restart.
        assert_eq!(notes(&storage, &owner, created.id).await.len(), 3);
        assert!(
            storage
                .call(Delete {
                    owner: owner.clone(),
                    kind: SQL,
                    id: created.id
                })
                .await
                .expect("delete")
        );
        assert_eq!(storage.call(list()).await.expect("list"), []);
        node.stop();
    });
}

async fn grants_resolve_members(storage: &Resources, owner: &ResourceOwner, id: Id) {
    let member = "member".to_owned();
    let resolve = async |caller: &str, application_id| {
        storage
            .call(Resolve {
                kind: SQL,
                id,
                application_id,
                caller: caller.into(),
            })
            .await
            .expect("resolve")
    };
    let application_id = owner.application_id;
    let own = resolve(&owner.user_sub, application_id).await.expect("own");
    assert_eq!((own.role, own.owner), (None, owner.clone()));
    assert!(resolve(&member, application_id).await.is_none());
    storage
        .call(PutGrant {
            application_id,
            kind: SQL,
            id,
            grant: ResourceGrant {
                member_subject: member.clone(),
                role: MemberRole::ReadOnly,
                state: GrantState::Pending,
                public_key: Vec::new(),
                wrapped_key: Vec::new(),
            },
        })
        .await
        .expect("grant");
    let shared = resolve(&member, application_id).await.expect("shared");
    assert_eq!(shared.role, Some(MemberRole::ReadOnly));
    assert!(resolve(&member, Uuid::now_v7()).await.is_none());
    let grant = storage
        .call(GetGrant {
            application_id,
            kind: SQL,
            id,
            member,
        })
        .await
        .expect("read grant");
    assert!(grant.is_some());
    assert!(
        storage
            .call(FindByCreationKey {
                owner: owner.clone(),
                key: "none".into()
            })
            .await
            .expect("lookup")
            .is_none()
    );
}

async fn watermarks_follow_the_resource(storage: &Resources, owner: &ResourceOwner, sql_id: Id) {
    let watermark = |kind, id| {
        storage.call(Watermark {
            owner: owner.clone(),
            kind,
            id,
        })
    };
    let before = watermark(SQL, sql_id).await.expect("SQL watermark");
    assert_eq!(watermark(SQL, sql_id).await.expect("no change"), before);
    let insert = sql("INSERT INTO notes (id) VALUES ('watermark')");
    execute(storage, open(owner, sql_id, insert))
        .await
        .expect("insert");
    assert_ne!(watermark(SQL, sql_id).await.expect("change"), before);
    let delete = sql("DELETE FROM notes WHERE id = 'watermark'");
    execute(storage, open(owner, sql_id, delete))
        .await
        .expect("delete");
    watermark(ResourceKind::Kv, sql_id)
        .await
        .expect_err("a KV store has no watermark");

    let ensure = || Ensure {
        owner: owner.clone(),
        kind: ResourceKind::FileSystem,
        key: "Files".into(),
        name: None,
    };
    let files = storage.call(ensure()).await.expect("File System").id;
    assert_eq!(storage.call(ensure()).await.expect("same name").id, files);
    let current = watermark(ResourceKind::FileSystem, files).await;
    assert!(current.expect("File System watermark").is_some());
    let residency = storage.call(GetResidency {
        owner: owner.clone(),
        id: files,
    });
    assert!(matches!(
        residency.await.expect("residency"),
        ResidencyMode::Full
    ));
    let deleted = storage.call(Delete {
        owner: owner.clone(),
        kind: ResourceKind::FileSystem,
        id: files,
    });
    assert!(deleted.await.expect("delete"));
    watermark(ResourceKind::FileSystem, files)
        .await
        .expect_err("a deleted File System has no watermark");
}

async fn sessions_keep_to_the_allowed_operations(
    storage: &Resources,
    owner: &ResourceOwner,
    id: Id,
) {
    const INSERT: &str = "INSERT INTO notes (id) VALUES ('server')";
    let session = |text| open(owner, id, sql(text));
    execute(storage, session("CREATE TABLE notes (id TEXT PRIMARY KEY)"))
        .await
        .expect("allowed write");

    let mut read_only = session(INSERT);
    read_only.write = false;
    assert_eq!(
        execute(storage, read_only).await.expect_err("write"),
        Failure::Denied
    );
    let mut write_only = session("SELECT id FROM notes");
    write_only.read = false;
    assert_eq!(
        execute(storage, write_only).await.expect_err("read"),
        Failure::Denied
    );
    for (read, write, session) in [
        (false, true, Session::SqlPull { since: None }),
        (true, false, Session::SqlExchange),
        (true, false, Session::SqlFirstUpload),
    ] {
        let denied = storage
            .open(&Open {
                read,
                write,
                ..open(owner, id, session)
            })
            .await
            .expect("stream")
            .finish(allow)
            .await;
        assert!(
            matches!(denied, Err(Stopped::Failed(Failure::Denied))),
            "{denied:?}"
        );
    }

    // Storage withdraws access between admission and the write.
    let refused = storage
        .open(&session(INSERT))
        .await
        .expect("stream")
        .finish(|| async { Err("grant revoked") })
        .await;
    assert!(matches!(refused, Err(Stopped::Refused("grant revoked"))));
    assert_eq!(notes(storage, owner, id).await, [""; 0]);

    execute(storage, session(INSERT)).await.expect("insert");
    assert_eq!(notes(storage, owner, id).await, ["server"]);
}

async fn browsers_exchange_history(storage: &Resources, owner: &ResourceOwner, id: Id) {
    let browser = Database::in_memory();
    let sync = open(owner, id, Session::SqlExchange);
    exchange(storage, &browser, &sync, true)
        .await
        .expect("first sync");
    browser
        .client()
        .execute_sql("INSERT INTO notes (id) VALUES ('browser')", None)
        .await
        .expect("browser write");
    exchange(storage, &browser, &sync, true)
        .await
        .expect("second sync");
    assert_eq!(notes(storage, owner, id).await, ["browser", "server"]);

    // Storage closes the stream instead of confirming access before the Node applies the row.
    browser
        .client()
        .execute_sql("INSERT INTO notes (id) VALUES ('late')", None)
        .await
        .expect("browser write");
    exchange(storage, &browser, &sync, false)
        .await
        .expect_err("withdrawn");
    assert_eq!(notes(storage, owner, id).await, ["browser", "server"]);
    exchange(storage, &browser, &sync, true)
        .await
        .expect("restored access");
    assert_eq!(
        notes(storage, owner, id).await,
        ["browser", "late", "server"]
    );
}

#[test]
fn a_node_in_this_process_applies_the_same_service_rule() {
    let store = || Arc::new(ResourceStore::new(None, None));
    Resources::local(Service::Storage, store()).expect("Storage");
    for service in [Service::Idp, Service::Management, Service::Device] {
        let denied = Resources::local(service, store()).err().expect("denied");
        assert_eq!(denied.kind(), io::ErrorKind::PermissionDenied);
    }
}
