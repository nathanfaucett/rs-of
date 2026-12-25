use btree::{BTreeError, BTreeTransaction};
use kv::KvTransaction;
use redis_protocol::resp2::types::OwnedFrame as Frame;
use value::Value;

use crate::redis_frame::{MAX_KEY, MAX_VALUE};

const MAX_EXPIRY_MS: i64 = 30 * 24 * 60 * 60 * 1000;
const MAX_SCAN_DOCUMENTS: usize = 128;

pub enum Command {
    Ping(Option<Vec<u8>>),
    Get(String),
    Set(String, Vec<u8>, Option<i64>),
    Delete(Vec<String>),
    Scan,
    Multi,
    Exec,
    Discard,
}

pub fn parse(fields: Vec<Vec<u8>>) -> Result<Command, &'static str> {
    let mut fields = fields.into_iter();
    let mut name = fields.next().ok_or("ERR missing command")?;
    name.make_ascii_uppercase();
    let args = fields.as_slice();
    match (name.as_slice(), args) {
        (b"PING", []) => Ok(Command::Ping(None)),
        (b"PING", [_]) => Ok(Command::Ping(fields.next())),
        (b"GET", [key]) => Ok(Command::Get(parse_key(key)?)),
        (b"SET", [key, _] | [key, _, _, _]) => {
            let key = parse_key(key)?;
            let expiry = if let [_, _, unit, ttl] = args {
                Some(parse_expiry(unit, ttl)?)
            } else {
                None
            };
            let value = fields.nth(1).expect("SET includes a value");
            Ok(Command::Set(key, value, expiry))
        }
        (b"DEL", [_, ..]) => args
            .iter()
            .map(|key| parse_key(key))
            .collect::<Result<_, _>>()
            .map(Command::Delete),
        (b"SCAN", [cursor]) if cursor == b"0" => Ok(Command::Scan),
        (b"SCAN", _) => Err("ERR only SCAN 0 is supported"),
        (b"MULTI", []) => Ok(Command::Multi),
        (b"EXEC", []) => Ok(Command::Exec),
        (b"DISCARD", []) => Ok(Command::Discard),
        (b"PING" | b"GET" | b"SET" | b"DEL" | b"MULTI" | b"EXEC" | b"DISCARD", _) => {
            Err("ERR wrong number of arguments or unsupported options")
        }
        _ => Err("ERR unsupported command"),
    }
}

fn parse_key(bytes: &[u8]) -> Result<String, &'static str> {
    if bytes.len() > MAX_KEY {
        return Err("LIMIT key exceeds 1024 bytes");
    }
    str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_invalid_utf8| "ERR keys must be UTF-8")
}

fn parse_expiry(unit: &[u8], ttl: &[u8]) -> Result<i64, &'static str> {
    let factor = if unit.eq_ignore_ascii_case(b"PX") {
        1
    } else if unit.eq_ignore_ascii_case(b"EX") {
        1000
    } else {
        return Err("ERR unsupported SET option");
    };
    str::from_utf8(ttl)
        .ok()
        .and_then(|ttl| ttl.parse::<i64>().ok())
        .and_then(|ttl| ttl.checked_mul(factor))
        .filter(|ttl| (1..=MAX_EXPIRY_MS).contains(ttl))
        .ok_or("ERR expiry must be positive and at most 30 days")
}

pub async fn execute<T>(
    tx: &mut KvTransaction<T>,
    command: Command,
    now: i64,
) -> Result<Frame, BTreeError>
where
    T: BTreeTransaction<Vec<u8>, Vec<u8>>,
{
    Ok(match command {
        Command::Ping(message) => pong(message),
        Command::Get(key) => match tx.get(&key, now).await? {
            Some(Value::Blob(bytes)) => value_frame(bytes),
            Some(Value::Text(text)) => value_frame(text.into_bytes()),
            None => Frame::Null,
            Some(_) => error("WRONGTYPE value is not a Redis string"),
        },
        Command::Set(key, value, expiry) => {
            let expiry = expiry
                .map(|ttl| now.checked_add(ttl).ok_or(BTreeError::UnsupportedOperation))
                .transpose()?;
            tx.set(&key, Value::Blob(value), expiry).await?;
            simple("OK")
        }
        Command::Delete(keys) => {
            let mut deleted = 0;
            for key in keys {
                if tx.get(&key, now).await?.is_some() {
                    tx.delete(&key).await?;
                    deleted += 1;
                }
            }
            Frame::Integer(deleted)
        }
        Command::Scan => {
            let Some(keys) = tx.scan_keys_bounded(now, MAX_SCAN_DOCUMENTS).await? else {
                return Ok(error("LIMIT scan exceeds 128 generations"));
            };
            if keys.iter().any(|key| key.len() > MAX_KEY) {
                return Ok(error("LIMIT scan contains a key larger than 1024 bytes"));
            }
            Frame::Array(vec![
                Frame::BulkString(b"0".to_vec()),
                Frame::Array(
                    keys.into_iter()
                        .map(|key| Frame::BulkString(key.into_bytes()))
                        .collect(),
                ),
            ])
        }
        Command::Multi | Command::Exec | Command::Discard => {
            unreachable!("connection handles transaction control commands")
        }
    })
}

fn value_frame(bytes: Vec<u8>) -> Frame {
    if bytes.len() > MAX_VALUE {
        error("LIMIT value exceeds 64 KiB")
    } else {
        Frame::BulkString(bytes)
    }
}

pub fn pong(message: Option<Vec<u8>>) -> Frame {
    message.map_or_else(|| simple("PONG"), Frame::BulkString)
}

pub fn simple(message: &str) -> Frame {
    Frame::SimpleString(message.as_bytes().to_vec())
}

pub fn error(message: &str) -> Frame {
    Frame::Error(message.to_owned())
}
