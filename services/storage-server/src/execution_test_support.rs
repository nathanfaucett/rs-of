#[cfg(feature = "sync")]
use std::path::PathBuf;
#[cfg(feature = "sync")]
use std::sync::Arc;

#[cfg(feature = "sync")]
use of_model::id::Id;
#[cfg(feature = "sync")]
use ofdb_sql::{Database, SqlTranslator};
#[cfg(feature = "sync")]
use tokio::sync::Notify;

#[cfg(feature = "sync")]
pub struct TestDirectory(pub PathBuf);

#[cfg(feature = "sync")]
impl TestDirectory {
    pub fn new() -> Self {
        let path = std::env::temp_dir().join(format!("storage-test-{}", Id::now_v7()));
        std::fs::create_dir_all(&path).expect("isolated Storage store");
        Self(path)
    }
}

#[cfg(feature = "sync")]
impl Drop for TestDirectory {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).expect("remove isolated Storage store");
    }
}

#[cfg(feature = "sync")]
#[derive(Clone, Default)]
pub struct Gate {
    reached: Arc<Notify>,
    resume: Arc<Notify>,
}

#[cfg(feature = "sync")]
impl Gate {
    pub async fn pause(&self) {
        self.reached.notify_one();
        self.resume.notified().await;
    }

    #[allow(dead_code, reason = "Test support method may be used in future tests")]
    pub async fn reached(&self) {
        self.reached.notified().await;
    }

    #[allow(dead_code, reason = "Test support method may be used in future tests")]
    pub fn release(&self) {
        self.resume.notify_one();
    }
}

#[cfg(feature = "sync")]
pub async fn sql(database: &Database, statement: &str) {
    database
        .client()
        .translate_and_execute(statement, &SqlTranslator)
        .await
        .expect("public SQL fixture");
}

pub fn read_http_request(stream: &mut std::net::TcpStream) {
    let mut headers = Vec::new();
    while !headers.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        std::io::Read::read_exact(stream, &mut byte).expect("complete fixture request header");
        headers.push(byte[0]);
        assert!(headers.len() <= 16 * 1024, "bounded fixture headers");
    }
    let headers = String::from_utf8(headers).expect("fixture HTTP headers");
    let length = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length").then(|| {
                value
                    .trim()
                    .parse::<usize>()
                    .expect("fixture content length")
            })
        })
        .unwrap_or(0);
    assert!(length <= 16 * 1024, "bounded fixture body");
    std::io::Read::read_exact(stream, &mut vec![0; length]).expect("complete fixture request body");
}
