use core::ops::Bound;

#[cfg(not(feature = "std"))]
use alloc::{string::ToString, vec::Vec};

use platform::MaybeSend;

use async_stream::stream;
use futures::{Stream, StreamExt, pin_mut};

use value::{Row, Value};

use crate::{EngineError, EngineResult, ReadTransaction, WriteTransaction};

pub trait RowTable: ReadTransaction {
    fn get_entry(
        &self,
        table: &str,
        key: &Row,
    ) -> impl Future<Output = EngineResult<Option<Row>>> + MaybeSend {
        async move {
            self.get_bytes(table, &encode_key(key))
                .await?
                .map(|bytes| decode_value(&bytes))
                .transpose()
        }
    }

    fn scan_entries<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Row, Row)>> + MaybeSend + 'a {
        self.scan_bytes(table).map(|entry| {
            let (key, value) = entry?;
            Ok((decode_key(&key)?, decode_value(&value)?))
        })
    }

    fn scan_entries_owned<'a>(
        &'a self,
        table: &'a str,
    ) -> impl Stream<Item = EngineResult<(Row, Row)>> + MaybeSend + 'a {
        stream! {
            let entries = self.scan_bytes(table);
            pin_mut!(entries);
            while let Some(entry) = entries.next().await {
                let (key, value) = entry?;
                yield (decode_key(&key).and_then(|key| decode_value(&value).map(|value| (key, value))));
            }
        }
    }

    fn scan_prefix_entries<'a>(
        &'a self,
        table: &'a str,
        prefix: &[Value],
    ) -> impl Stream<Item = EngineResult<(Row, Row)>> + MaybeSend + 'a {
        self.scan_bytes_range(table, prefix_range(encode_prefix(prefix)))
            .map(|entry| {
                let (key, value) = entry?;
                Ok((decode_key(&key)?, decode_value(&value)?))
            })
    }

    fn put_entry(
        &mut self,
        table: &str,
        key: Row,
        value: Row,
    ) -> impl Future<Output = EngineResult<()>> + MaybeSend
    where
        Self: WriteTransaction,
    {
        self.put_bytes(table, encode_key(&key), encode_value(&value))
    }

    fn remove_entry(
        &mut self,
        table: &str,
        key: &Row,
    ) -> impl Future<Output = EngineResult<Option<Row>>> + MaybeSend
    where
        Self: WriteTransaction,
    {
        async move {
            self.remove_bytes(table, &encode_key(key))
                .await?
                .map(|bytes| decode_value(&bytes))
                .transpose()
        }
    }
}

impl<T: ReadTransaction + ?Sized> RowTable for T {}

fn encode_value(row: &Row) -> Vec<u8> {
    postcard::to_allocvec(row).expect("Row serialization failed")
}

fn decode_value(bytes: &[u8]) -> EngineResult<Row> {
    postcard::from_bytes(bytes).map_err(EngineError::custom)
}

#[must_use]
pub fn encode_prefix(values: &[Value]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in values {
        encode_value_order(value, &mut bytes);
    }
    bytes
}

#[must_use]
pub fn prefix_range(prefix: Vec<u8>) -> (Bound<Vec<u8>>, Bound<Vec<u8>>) {
    let mut end = prefix.clone();
    while let Some(last) = end.pop() {
        if last < u8::MAX {
            end.push(last + 1);
            return (Bound::Included(prefix), Bound::Excluded(end));
        }
    }
    (Bound::Included(prefix), Bound::Unbounded)
}

fn encode_key(row: &Row) -> Vec<u8> {
    let mut bytes = encode_prefix(&row.values);
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend(encode_value(row));
    bytes
}

fn encode_value_order(value: &Value, bytes: &mut Vec<u8>) {
    match value {
        Value::Null => bytes.push(1),
        Value::Type(value) => {
            bytes.extend_from_slice(&[2, value.rank() + 1]);
        }
        Value::Uuid(value) => {
            bytes.push(3);
            bytes.extend_from_slice(value.as_bytes());
        }
        Value::Bool(value) => bytes.extend_from_slice(&[4, u8::from(*value) + 1]),
        Value::Integer(value) => {
            bytes.push(5);
            bytes.extend_from_slice(&((*value).cast_unsigned() ^ (1 << 63)).to_be_bytes());
        }
        Value::Float(value) => {
            bytes.push(6);
            bytes.extend_from_slice(&value.to_bits().to_be_bytes());
        }
        Value::Text(value) => {
            bytes.push(7);
            encode_escaped(value.as_bytes(), bytes);
        }
        Value::Json(value) => {
            bytes.push(8);
            encode_escaped(value.to_string().as_bytes(), bytes);
        }
        Value::Blob(value) => {
            bytes.push(9);
            encode_escaped(value, bytes);
        }
    }
}

fn encode_escaped(value: &[u8], bytes: &mut Vec<u8>) {
    for byte in value {
        if *byte == 0 {
            bytes.extend_from_slice(&[0, 255]);
        } else {
            bytes.push(*byte);
        }
    }
    bytes.extend_from_slice(&[0, 0]);
}

fn decode_key(bytes: &[u8]) -> EngineResult<Row> {
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            0 if bytes.get(index + 1) == Some(&0) => {
                return postcard::from_bytes(&bytes[index + 2..]).map_err(EngineError::custom);
            }
            1 => index += 1,
            2 | 4 => index += 2,
            3 => index += 17,
            5 | 6 => index += 9,
            7..=9 => {
                index += 1;
                while index < bytes.len() {
                    match bytes[index] {
                        0 if bytes.get(index + 1) == Some(&0) => {
                            index += 2;
                            break;
                        }
                        0 if bytes.get(index + 1) == Some(&255) => index += 2,
                        _ => index += 1,
                    }
                }
            }
            _ => return Err(EngineError::custom("Invalid row key")),
        }
    }
    Err(EngineError::custom("Invalid row key"))
}

#[cfg(test)]
mod tests {
    use core::ops::Bound;

    use uuid::Uuid;
    use value::{Row, Value};

    use super::{decode_key, decode_value, encode_key, encode_prefix, encode_value, prefix_range};

    #[test]
    fn key_order_and_round_trip() {
        let rows = [
            Row::default(),
            Row::new(vec![Value::Null]),
            Row::new(vec![Value::Integer(-1)]),
            Row::new(vec![Value::Integer(0)]),
            Row::new(vec![Value::Text(String::from("a"))]),
            Row::new(vec![Value::Blob(vec![0, 1])]),
        ];
        for pair in rows.windows(2) {
            assert_eq!(
                pair[0].cmp(&pair[1]),
                encode_key(&pair[0]).cmp(&encode_key(&pair[1]))
            );
            assert_eq!(decode_key(&encode_key(&pair[0])).unwrap(), pair[0]);
        }
    }

    #[test]
    fn value_round_trip_and_malformed_bytes() {
        let row = Row::new(vec![Value::Text(String::from("value"))]);
        assert_eq!(decode_value(&encode_value(&row)).unwrap(), row);
        decode_value(&[255]).unwrap_err();
        decode_key(&[0]).unwrap_err();
    }

    fn in_bounds(key: &[u8], bounds: &(Bound<Vec<u8>>, Bound<Vec<u8>>)) -> bool {
        let lower_ok = match &bounds.0 {
            Bound::Included(start) => key >= start.as_slice(),
            Bound::Excluded(start) => key > start.as_slice(),
            Bound::Unbounded => true,
        };
        let upper_ok = match &bounds.1 {
            Bound::Included(end) => key <= end.as_slice(),
            Bound::Excluded(end) => key < end.as_slice(),
            Bound::Unbounded => true,
        };
        lower_ok && upper_ok
    }

    #[test]
    fn prefix_range_matches_prefix_keys_and_orders_uuid_suffixes() {
        let u1 = Uuid::parse_str("018f0f8e-7b6d-7c4a-8f12-000000000001").expect("u1");
        let u2 = Uuid::parse_str("018f0f8e-7b6d-7c4a-8f12-000000000002").expect("u2");
        let prefix = encode_prefix(&[Value::from("alpha"), Value::Integer(7)]);
        let range = prefix_range(prefix);

        let k1 = encode_key(&Row::new(vec![
            Value::from("alpha"),
            Value::Integer(7),
            Value::Uuid(u1),
        ]));
        let k2 = encode_key(&Row::new(vec![
            Value::from("alpha"),
            Value::Integer(7),
            Value::Uuid(u2),
        ]));
        let other_int = encode_key(&Row::new(vec![
            Value::from("alpha"),
            Value::Integer(8),
            Value::Uuid(u1),
        ]));
        let other_text = encode_key(&Row::new(vec![
            Value::from("alpha!"),
            Value::Integer(7),
            Value::Uuid(u1),
        ]));
        assert!(in_bounds(&k1, &range));
        assert!(in_bounds(&k2, &range));
        assert!(k1 < k2);
        assert!(!in_bounds(&other_int, &range));
        assert!(!in_bounds(&other_text, &range));

        let carry = prefix_range(vec![1, 0xff, 0xff]);
        assert_eq!(
            carry,
            (
                Bound::Included(vec![1, 0xff, 0xff]),
                Bound::Excluded(vec![2])
            )
        );

        let all_max = prefix_range(vec![0xff, 0xff]);
        assert_eq!(
            all_max,
            (Bound::Included(vec![0xff, 0xff]), Bound::Unbounded)
        );
    }
}
