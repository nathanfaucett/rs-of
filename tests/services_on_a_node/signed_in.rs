//! What a signed-in browser does with Storage, over its public HTTP and WebSocket protocols.

use std::{io, path::PathBuf, sync::Arc, time::Duration};

use file_system::{
    Error, FileSystem, OperationControl, OrderedFrames, Residency,
    exchange_ordered_metadata_selected, fetch_ordered_file, serve_ordered_file,
};
use futures_util::{SinkExt, StreamExt};
use iroh::SecretKey;
use of_model::id::Id;
use ofdb_kv::{SyncConfig, SyncRole as KvRole};
use ofdb_sql::{Database, SessionConfig, SyncRole, SyncTransport};
use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::{net::TcpStream, sync::Mutex, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Error as SocketError, Message},
};

const DEADLINE: Duration = Duration::from_secs(60);

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// One User with one access token per Storage audience.
pub struct Browser {
    pub http: reqwest::Client,
    pub storage: String,
    pub databases: String,
    pub files: String,
    pub sync: String,
}

impl Browser {
    async fn json(&self, method: &str, path: &str, token: &str, body: &Value) -> Value {
        let (status, body) = self.request(method, path, token, body).await;
        assert!(status.is_success(), "{method} {path}: {status} {body}");
        body
    }

    pub async fn request(
        &self,
        method: &str,
        path: &str,
        token: &str,
        body: &Value,
    ) -> (StatusCode, Value) {
        let response = self
            .http
            .request(
                method.parse().expect("method"),
                format!("{}{path}", self.storage),
            )
            .bearer_auth(token)
            .json(body)
            .send()
            .await
            .expect("Storage request");
        let status = response.status();
        let body = response.text().await.expect("Storage response");
        (
            status,
            serde_json::from_str(&body).unwrap_or_else(|_| json!(body)),
        )
    }

    pub async fn create_database(&self, name: &str) -> Id {
        let path = "/storage/databases/ensure";
        let database = self
            .json(
                "PUT",
                path,
                &self.databases,
                &json!({ "creationKey": name }),
            )
            .await;
        id(&database)
    }

    pub async fn create_file_system(&self, name: &str) -> Id {
        let path = "/storage/filesystems/by-name";
        let files = self
            .json("PUT", path, &self.files, &json!({ "name": name }))
            .await;
        id(&files)
    }

    pub async fn sql(&self, database: Id, sql: &str) -> (StatusCode, Value) {
        self.request(
            "POST",
            &format!("/storage/databases/{database}/sql"),
            &self.databases,
            &json!({ "statements": [{ "sql": sql, "params": [] }] }),
        )
        .await
    }

    pub async fn names(&self, database: Id) -> Vec<String> {
        let (status, body) = self
            .sql(database, "SELECT name FROM notes ORDER BY name")
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let rows = body["results"][0]["rows"].as_array().expect("rows");
        rows.iter()
            .map(|row| row[0]["value"].as_str().expect("text").to_owned())
            .collect()
    }

    pub async fn share(&self, database: Id, member: Id, role: &str) {
        let path = format!("/storage/grants/sql/{database}");
        let grant = json!({ "memberSubject": member, "role": role });
        self.json("PUT", &path, &self.databases, &grant).await;
    }

    pub async fn withdraw(&self, database: Id, member: Id) {
        let path = format!("/storage/grants/sql/{database}/members/{member}");
        self.json("DELETE", &path, &self.databases, &Value::Null)
            .await;
    }

    /// Attaches one SQL Replica. `None` means that Storage refused it.
    pub async fn attach(&self, database: Id, write: bool) -> Option<SqlSocket> {
        let url = format!("{}/storage/sync/ws", self.storage.replacen("http", "ws", 1));
        let (socket, _) = connect_async(url).await.expect("SQL socket");
        let mut socket = SqlSocket(socket);
        // Public v1 Postcard message tags: Hello=0, AttachRequest=1, OwnerMessage=3.
        let identity = (database, Id::now_v7(), 1_u64, [0_u8; 32]);
        socket
            .send_message(&(0_u8, 1_u16, &[] as &[u8], &identity, [0_u8].as_slice()))
            .await;
        assert_eq!(socket.message().await.expect("Hello")[0], 0);
        let direction = if write { 2_u8 } else { 1 };
        socket
            .send_message(&(1_u8, &identity, self.sync.as_bytes(), direction))
            .await;
        let reply = socket.message().await.expect("attach reply");
        matches!(reply[..], [2, 1, ..]).then_some(socket)
    }

    /// One complete bidirectional exchange of a local SQL Replica.
    pub async fn sync_database(&self, database: Id, replica: &Database) -> Result<(), String> {
        let socket = self.attach(database, true).await.ok_or("not attached")?;
        exchange(replica, socket).await
    }

    fn files_url(&self, files: Id, mode: &str) -> String {
        format!(
            "{}/storage/filesystems/{files}/sync?access_token={}&mode={mode}",
            self.storage.replacen("http", "ws", 1),
            self.files,
        )
    }

    async fn metadata(&self, files: Id, replica: &FileSystem<String>) {
        let frames = FileSocket::connect(&self.files_url(files, "metadata"))
            .await
            .expect("metadata socket");
        Box::pin(exchange_ordered_metadata_selected(
            replica,
            files.to_string(),
            frames.clone(),
            allow_all(),
            KvRole::Initiator,
            SyncConfig::default(),
            None,
        ))
        .await
        .expect("metadata exchange");
        frames.receive(36).await.expect("metadata checkpoint");
    }

    pub async fn upload(&self, files: Id, replica: &FileSystem<String>, path: &str) {
        self.metadata(files, replica).await;
        let url = self.files_url(files, &format!("upload&path={path}"));
        let frames = FileSocket::connect(&url).await.expect("upload socket");
        serve_ordered_file(
            replica,
            path,
            files.to_string(),
            frames.clone(),
            allow_all(),
        )
        .await
        .expect("upload");
        assert_eq!(frames.receive(1).await.expect("published"), [0]);
    }

    /// Downloads into an empty Replica. An error is the refusal of Storage or the Node.
    pub async fn download(
        &self,
        files: Id,
        replica: &FileSystem<String>,
        path: &str,
    ) -> Result<Vec<u8>, Error> {
        self.metadata(files, replica).await;
        let url = self.files_url(files, &format!("download&path={path}"));
        let frames = FileSocket::connect(&url)
            .await
            .map_err(|_error| Error::Offline)?;
        fetch_ordered_file(
            replica,
            path,
            files.to_string(),
            frames.clone(),
            allow_all(),
        )
        .await?;
        frames.send(vec![0]).await?;
        replica.read(path).await
    }
}

fn id(resource: &Value) -> Id {
    resource["id"]
        .as_str()
        .expect("Resource ID")
        .parse()
        .expect("UUID")
}

fn allow_all() -> OperationControl<String> {
    OperationControl::new(|_, _| Box::pin(async { true }))
}

pub async fn file_replica(root: PathBuf) -> FileSystem<String> {
    let replica = FileSystem::open(root, SecretKey::generate().public().to_string())
        .await
        .expect("local Replica");
    replica
        .set_residency("", Residency::Full)
        .await
        .expect("Full Replica");
    replica
}

pub async fn exchange(replica: &Database, mut socket: SqlSocket) -> Result<(), String> {
    replica
        .history_session()
        .exchange(
            &mut socket,
            &SessionConfig::default(),
            SyncRole::Initiator,
            || async { Ok(()) },
        )
        .await
        .map_err(|error| error.to_string())?;
    // The Node published the exchange before Storage closes the socket.
    socket
        .message()
        .await
        .map_or(Ok(()), |message| Err(format!("{message:?}")))
}

pub struct SqlSocket(Socket);

impl SqlSocket {
    async fn send_message(&mut self, message: &(impl serde::Serialize + Sync)) {
        self.try_send(message).await.expect("send SQL message");
    }

    async fn try_send(&mut self, message: &(impl serde::Serialize + Sync)) -> io::Result<()> {
        let payload = postcard::to_allocvec(message).expect("encode");
        let length = u32::try_from(payload.len()).expect("length");
        let mut frame = vec![1, 0];
        frame.extend(length.to_le_bytes());
        frame.extend(&payload);
        frame.extend(crc32fast::hash(&payload).to_le_bytes());
        self.0
            .send(Message::Binary(frame.into()))
            .await
            .map_err(io::Error::other)
    }

    /// Returns `None` after Storage closes the socket.
    async fn message(&mut self) -> Option<Vec<u8>> {
        match timeout(DEADLINE, self.0.next())
            .await
            .expect("SQL reply deadline")
        {
            Some(Ok(Message::Binary(frame))) => Some(frame[6..frame.len() - 4].to_vec()),
            _ => None,
        }
    }
}

impl SyncTransport for SqlSocket {
    type Error = io::Error;

    async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        self.try_send(&(3_u8, 0_u8, frame)).await
    }

    async fn receive(&mut self) -> io::Result<Vec<u8>> {
        let message = self.message().await.ok_or(io::ErrorKind::UnexpectedEof)?;
        match postcard::from_bytes(&message) {
            Ok((3_u8, 0_u8, frame)) => Ok(frame),
            _ => Err(io::Error::other(format!("Storage stopped: {message:?}"))),
        }
    }
}

#[derive(Clone)]
struct FileSocket(Arc<Mutex<Socket>>);

impl FileSocket {
    async fn connect(url: &str) -> Result<Self, SocketError> {
        let (socket, _) = connect_async(url).await?;
        Ok(Self(Arc::new(Mutex::new(socket))))
    }
}

impl OrderedFrames for FileSocket {
    async fn send(&self, frame: Vec<u8>) -> Result<(), Error> {
        self.0
            .lock()
            .await
            .send(Message::Binary(frame.into()))
            .await
            .map_err(|_error| Error::Offline)
    }

    async fn receive(&self, max_bytes: usize) -> Result<Vec<u8>, Error> {
        match timeout(DEADLINE, async { self.0.lock().await.next().await }).await {
            Ok(Some(Ok(Message::Binary(frame)))) if frame.len() <= max_bytes => Ok(frame.to_vec()),
            _ => Err(Error::Offline),
        }
    }

    fn check(&self) -> Result<(), Error> {
        Ok(())
    }
}
