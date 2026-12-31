use std::{borrow::Cow, io, str::from_utf8, time::Duration};

use bytes::{BufMut, BytesMut};
use pgwire::messages::{
    DecodeContext, Message,
    data::{DataRow, FORMAT_CODE_TEXT, FieldDescription, RowDescription},
    response::{
        CommandComplete, EmptyQueryResponse, ErrorResponse, ReadyForQuery, TransactionStatus,
    },
    simplequery::{MESSAGE_TYPE_BYTE_QUERY, Query},
    startup::{Authentication, GssEncRequest, ParameterStatus, SslRequest, Startup},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};

use super::{Database, DatabaseBackend};
use crate::{Client, Error, ErrorKind, QueryResult, Transaction, Value};

mod sql;
use sql::Command;

const CONNECTIONS: usize = 16;
const FRAME_BYTES: usize = 16 * 1024;
const READ_ENTRIES: usize = 4096;
const READ_BYTES: usize = 2 * 1024 * 1024;
const RESULT_BYTES: usize = 1024 * 1024;
const REQUEST_TIME: Duration = Duration::from_secs(5);
const CONNECTION_TIME: Duration = Duration::from_secs(120);

impl Database {
    /// Serves a single database through the PostgreSQL 3.0 simple query protocol.
    ///
    /// Supply a bound loopback listener. All local clients have full access to the
    /// supported query subset. The listener does not authenticate users or start sync.
    /// Shutdown closes connections and drops transactions that have not been committed.
    ///
    /// # Errors
    ///
    /// Returns an error for a non-loopback listener, a backend without bounded reads,
    /// or a listener failure.
    pub async fn serve_postgres_wire(
        self,
        listener: TcpListener,
        shutdown: impl Future<Output = ()>,
    ) -> io::Result<()> {
        if !listener.local_addr()?.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "PostgreSQL wire requires loopback",
            ));
        }
        if !matches!(self.backend, DatabaseBackend::File(_)) {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "PostgreSQL wire requires Redb read admission",
            ));
        }
        let client = self.client().with_deadline(REQUEST_TIME);
        let mut sessions = JoinSet::new();
        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                _ = sessions.join_next(), if !sessions.is_empty() => {}
                accepted = listener.accept() => {
                    let (mut socket, _) = accepted?;
                    if sessions.len() >= CONNECTIONS {
                        // Close excess connections without waiting for input.
                        continue;
                    }
                    let client = client.clone();
                    sessions.spawn(async move {
                        let _ = timeout(CONNECTION_TIME, serve(&mut socket, client)).await;
                    });
                }
            }
        }
        sessions.shutdown().await;
        Ok(())
    }
}

#[allow(
    clippy::significant_drop_tightening,
    reason = "the session holds the transaction across requests"
)]
async fn serve(socket: &mut TcpStream, client: Client) -> io::Result<()> {
    if let Err(error) = timeout(REQUEST_TIME, startup(socket))
        .await
        .map_err(io::Error::other)?
    {
        let mut output = BytesMut::new();
        encode(&mut output, &error_message(&error, "FATAL"))?;
        write(socket, &output).await?;
        return Ok(());
    }
    let mut session = Session {
        client,
        transaction: None,
        failed: false,
    };
    loop {
        let (tag, mut frame) = match timeout(REQUEST_TIME, read_frame(socket, true)).await {
            Ok(Ok(frame)) => frame,
            Ok(Err(error)) if error.kind == ErrorKind::Transport => return Ok(()),
            Ok(Err(error)) => {
                let mut output = BytesMut::new();
                encode(&mut output, &error_message(&error, "FATAL"))?;
                write(socket, &output).await?;
                return Ok(());
            }
            Err(_) => return Ok(()),
        };
        if tag == b'X' && frame.len() == 5 {
            return Ok(());
        }
        let mut output = BytesMut::new();
        if tag != MESSAGE_TYPE_BYTE_QUERY {
            let error = Error::new(
                ErrorKind::Unsupported,
                "only PostgreSQL simple queries are supported",
            );
            encode(&mut output, &error_message(&error, "FATAL"))?;
            write(socket, &output).await?;
            return Ok(());
        }
        let result = match decode_query(&mut frame) {
            Ok(query) => session.query(&query.query, &mut output).await,
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            output.clear();
            session.failed |= session.transaction.is_some();
            encode(&mut output, &error_message(&error, "ERROR"))?;
        }
        encode(&mut output, &ReadyForQuery::new(session.status()))?;
        write(socket, &output).await?;
    }
}

async fn startup(socket: &mut TcpStream) -> Result<(), Error> {
    let (_, mut frame) = read_frame(socket, false).await?;
    if SslRequest::is_ssl_request_packet(&frame) || GssEncRequest::is_gss_enc_request_packet(&frame)
    {
        socket.write_all(b"N").await.map_err(transport)?;
        (_, frame) = read_frame(socket, false).await?;
    }
    let version = Startup::PROTOCOL_VERSION_3_0.to_be_bytes();
    if frame.get(4..8) != Some(version.as_slice()) {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "PostgreSQL protocol 3.0 is required",
        ));
    }
    let parameters = frame.get(8..).ok_or_else(invalid_message)?;
    let parameters = parameters.strip_suffix(&[0]).ok_or_else(invalid_message)?;
    let mut parts = parameters.split_inclusive(|byte| *byte == 0);
    while let Some(key) = parts.next() {
        let value = parts.next().ok_or_else(invalid_message)?;
        if value.last() != Some(&0) || from_utf8(value).is_err() {
            return Err(invalid_message());
        }
        match key {
            b"user\0" | b"application_name\0" => {}
            b"database\0" if value == b"ofdb\0" => {}
            b"client_encoding\0" if value.eq_ignore_ascii_case(b"UTF8\0") => {}
            _ => {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    "unsupported startup parameter",
                ));
            }
        }
    }
    let startup = Startup::decode(&mut frame, &DecodeContext::default())
        .map_err(|_decode_error| invalid_message())?
        .ok_or_else(invalid_message)?;
    if !startup.parameters.contains_key("user") {
        return Err(invalid_message());
    }
    let mut output = BytesMut::new();
    encode(&mut output, &Authentication::Ok).map_err(transport)?;
    for (name, value) in [
        ("server_version", "14.0"),
        ("client_encoding", "UTF8"),
        ("server_encoding", "UTF8"),
        ("standard_conforming_strings", "on"),
    ] {
        encode(
            &mut output,
            &ParameterStatus::new(name.into(), value.into()),
        )
        .map_err(transport)?;
    }
    encode(&mut output, &ReadyForQuery::new(TransactionStatus::Idle)).map_err(transport)?;
    socket.write_all(&output).await.map_err(transport)
}

async fn read_frame(socket: &mut TcpStream, tagged: bool) -> Result<(u8, BytesMut), Error> {
    let tag = if tagged {
        socket.read_u8().await.map_err(transport)?
    } else {
        0
    };
    let length = socket.read_u32().await.map_err(transport)? as usize;
    if length > FRAME_BYTES {
        return Err(Error::new(
            ErrorKind::LimitExceeded,
            "PostgreSQL frame limit exceeded",
        ));
    }
    let minimum = if tagged { 4 } else { 8 };
    if length < minimum {
        return Err(invalid_message());
    }
    let mut frame = BytesMut::with_capacity(length + usize::from(tagged));
    if tagged {
        frame.put_u8(tag);
    }
    frame.put_u32(u32::try_from(length).expect("frame length fits u32"));
    let header = frame.len();
    frame.resize(header + length - 4, 0);
    socket
        .read_exact(&mut frame[header..])
        .await
        .map_err(transport)?;
    Ok((tag, frame))
}

fn decode_query(frame: &mut BytesMut) -> Result<Query, Error> {
    let query = frame[5..].strip_suffix(&[0]).ok_or_else(invalid_message)?;
    if query.contains(&0) || from_utf8(query).is_err() {
        return Err(invalid_message());
    }
    Query::decode(frame, &DecodeContext::default())
        .map_err(|_decode_error| invalid_message())?
        .ok_or_else(invalid_message)
}

async fn write(socket: &mut TcpStream, output: &[u8]) -> io::Result<()> {
    timeout(REQUEST_TIME, socket.write_all(output))
        .await
        .map_err(io::Error::other)?
}

fn encode(output: &mut BytesMut, message: &impl Message) -> io::Result<()> {
    message.encode(output).map_err(io::Error::other)
}

fn invalid_message() -> Error {
    Error::new(ErrorKind::Protocol, "invalid PostgreSQL wire message")
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "map_err supplies owned I/O errors"
)]
fn transport(error: io::Error) -> Error {
    Error::new(ErrorKind::Transport, error.to_string())
}

fn error_message(error: &Error, severity: &str) -> ErrorResponse {
    let code = if error.commit_outcome_unknown() {
        "08007"
    } else {
        match error.kind {
            ErrorKind::Validation => "42601",
            ErrorKind::Rejected => "22000",
            ErrorKind::Unsupported => "0A000",
            ErrorKind::Storage => "58000",
            ErrorKind::Internal => "XX000",
            ErrorKind::Transport => "08006",
            ErrorKind::Protocol => "08P01",
            ErrorKind::Timeout => "57014",
            ErrorKind::LimitExceeded => "54000",
            ErrorKind::Conflict => "40001",
        }
    };
    wire_error(code, &error.message, severity)
}

fn wire_error(code: &str, message: &str, severity: &str) -> ErrorResponse {
    ErrorResponse::new(vec![
        (b'S', severity.into()),
        (b'V', severity.into()),
        (b'C', code.into()),
        (
            b'M',
            message
                .chars()
                .take(512)
                .filter(|character| *character != '\0')
                .collect(),
        ),
    ])
}

struct Session {
    client: Client,
    transaction: Option<Transaction>,
    failed: bool,
}

impl Session {
    const fn status(&self) -> TransactionStatus {
        if self.failed {
            TransactionStatus::Error
        } else if self.transaction.is_some() {
            TransactionStatus::Transaction
        } else {
            TransactionStatus::Idle
        }
    }

    async fn begin(&self) -> Result<Transaction, Error> {
        let mut transaction = self.client.transaction().await?;
        transaction
            .set_read_limits(READ_ENTRIES, READ_BYTES)
            .await?;
        Ok(transaction)
    }

    #[allow(
        clippy::significant_drop_tightening,
        reason = "commit consumes the transaction"
    )]
    async fn query(&mut self, sql: &str, output: &mut BytesMut) -> Result<(), Error> {
        let command = sql::command(sql)?;
        if self.failed
            && !matches!(
                command,
                Command::Commit | Command::Rollback | Command::Empty
            )
        {
            return encode(
                output,
                &wire_error("25P02", "transaction requires rollback", "ERROR"),
            )
            .map_err(transport);
        }
        let tag = match command {
            Command::Empty => {
                return encode(output, &EmptyQueryResponse::new()).map_err(transport);
            }
            Command::Begin => {
                if self.transaction.is_some() {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        "nested transactions are unsupported",
                    ));
                }
                self.transaction = Some(self.begin().await?);
                "BEGIN"
            }
            Command::Commit | Command::Rollback => {
                let rollback = self.failed || matches!(command, Command::Rollback);
                self.failed = false;
                if let Some(transaction) = self.transaction.take() {
                    if rollback {
                        transaction.rollback().await?;
                    } else {
                        transaction.commit().await?;
                    }
                }
                if rollback { "ROLLBACK" } else { "COMMIT" }
            }
            Command::Select | Command::Insert => {
                if let Some(transaction) = &mut self.transaction {
                    return execute(transaction, sql, command, output).await;
                }
                let mut transaction = self.begin().await?;
                execute(&mut transaction, sql, command, output).await?;
                transaction.commit().await?;
                return Ok(());
            }
        };
        encode(output, &CommandComplete::new(tag.into())).map_err(transport)
    }
}

async fn execute(
    transaction: &mut Transaction,
    sql: &str,
    command: Command,
    output: &mut BytesMut,
) -> Result<(), Error> {
    let mut results = transaction.execute_sql(sql, None).await?;
    let result = results
        .pop()
        .ok_or_else(|| Error::new(ErrorKind::Internal, "missing SQL result"))?;
    let tag = if matches!(command, Command::Select) {
        encode_rows(output, &result)?;
        format!("SELECT {}", result.rows.len())
    } else {
        "INSERT 0 1".to_owned()
    };
    encode(output, &CommandComplete::new(tag)).map_err(transport)
}

fn encode_rows(output: &mut BytesMut, result: &QueryResult) -> Result<(), Error> {
    // The wire subset returns text fields. It does not expose the backend schema as a PG catalog.
    let fields = result
        .columns
        .iter()
        .map(|column| {
            FieldDescription::new(column.name.clone(), 0, 0, 25, -1, -1, FORMAT_CODE_TEXT)
        })
        .collect();
    encode(output, &RowDescription::new(fields)).map_err(transport)?;
    let field_count = i16::try_from(result.columns.len()).expect("projection is bounded");
    for row in &result.rows {
        let mut data = BytesMut::new();
        for value in &row.values {
            let text = match value {
                Value::Null => {
                    data.put_i32(-1);
                    continue;
                }
                Value::Integer(value) => Cow::Owned(value.to_string()),
                Value::Bool(value) => Cow::Borrowed(if *value { "t" } else { "f" }),
                Value::Text(value) if !value.contains('\0') => Cow::Borrowed(value.as_str()),
                _ => {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        "unsupported PostgreSQL wire result value",
                    ));
                }
            };
            if output.len() + data.len() + text.len() + 11 > RESULT_BYTES {
                return Err(Error::new(
                    ErrorKind::LimitExceeded,
                    "PostgreSQL result limit exceeded",
                ));
            }
            data.put_i32(i32::try_from(text.len()).expect("result length is bounded"));
            data.put_slice(text.as_bytes());
        }
        if output.len() + data.len() + 7 > RESULT_BYTES {
            return Err(Error::new(
                ErrorKind::LimitExceeded,
                "PostgreSQL result limit exceeded",
            ));
        }
        encode(output, &DataRow::new(data, field_count)).map_err(transport)?;
    }
    Ok(())
}
