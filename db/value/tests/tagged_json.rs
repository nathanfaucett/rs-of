#![cfg(feature = "serde_json")]

use serde_json::json;
use value::{JsonNumber, JsonValue, Value, ValueType, encode_value, parse_value};

#[test]
fn all_types_round_trip_losslessly() {
    let values = [
        Value::Null,
        Value::Type(ValueType::Json),
        Value::Uuid(
            "00000000-0000-0000-0000-000000000000"
                .parse()
                .expect("valid UUID"),
        ),
        Value::Bool(true),
        Value::Integer(i64::MIN),
        Value::Float(f64::from_bits(0x7ff8_0000_0000_0042)),
        Value::Float(-0.0),
        Value::Text("AP8=".into()),
        Value::Blob(vec![0, 255]),
        Value::Json(JsonValue::Object(
            [(
                "$number".into(),
                JsonValue::Array(vec![
                    JsonValue::Null,
                    JsonValue::Bool(false),
                    JsonValue::String("AP8=".into()),
                    JsonValue::Number(JsonNumber::U64(u64::MAX)),
                    JsonValue::Number(JsonNumber::I64(i64::MIN)),
                    JsonValue::Number(JsonNumber::F64(f64::from_bits(0x7ff8_0000_0000_0001))),
                ]),
            )]
            .into(),
        )),
    ];
    assert_eq!(
        encode_value(Value::Text("AP8=".into())),
        json!({"type":"text","value":"AP8="})
    );
    assert_eq!(
        encode_value(
            parse_value(&json!({"type":"uuid","value":"AABBCCDD000000000000000000000000"}))
                .expect("valid UUID")
        ),
        json!({"type":"uuid","value":"aabbccdd-0000-0000-0000-000000000000"})
    );
    assert_eq!(
        parse_value(&json!({"type":"json","value":{"type":"object","value":{
            "$number":{"type":"u64","value":"18446744073709551615"}
        }}}))
        .expect("valid nested integer"),
        Value::Json(JsonValue::Object(
            [(
                "$number".into(),
                JsonValue::Number(JsonNumber::U64(u64::MAX))
            )]
            .into()
        ))
    );
    for value in values {
        let encoded = encode_value(value);
        let bytes = serde_json::to_vec(&encoded).expect("encode tagged JSON");
        let json = serde_json::from_slice(&bytes).expect("read tagged JSON");
        let decoded = parse_value(&json).expect("decode tagged value");
        assert_eq!(encode_value(decoded), encoded);
    }
}

#[test]
fn rejects_untagged_or_invalid_values() {
    for json in [
        json!("text"),
        json!({"type":"integer","value":42}),
        json!({"type":"json","value":{"a":1}}),
        json!({"type":"null","value":"ignored"}),
        json!({"type":"blob","value":"!"}),
        json!({"type":"uuid","value":"not-a-uuid"}),
        json!({"type":"missing"}),
        json!({"type":"type","value":"Unknown"}),
        json!({"type":"bool","value":true,"extra":0}),
        json!({"type":"integer","value":"9223372036854775808"}),
        json!({"type":"float","value":"0"}),
        json!({"type":"json","value":{"type":"null","extra":0}}),
        json!({"type":"json","value":{"type":"array","value":{}}}),
        json!({"type":"json","value":{"type":"u64","value":"18446744073709551616"}}),
    ] {
        assert!(parse_value(&json).is_err(), "accepted {json}");
    }
}

#[test]
fn preserves_float_bits_at_both_levels() {
    for (hex, bits) in [
        ("0000000000000000", 0),
        ("8000000000000000", 1 << 63),
        ("0000000000000001", 1),
        ("3ff8000000000000", 1.5_f64.to_bits()),
        ("7ff0000000000000", f64::INFINITY.to_bits()),
        ("fff0000000000000", f64::NEG_INFINITY.to_bits()),
        ("7ff0000000000001", 0x7ff0_0000_0000_0001),
        ("fff8000000000042", 0xfff8_0000_0000_0042),
    ] {
        for (tagged, value) in [
            (
                json!({"type":"float","value":hex}),
                Value::Float(f64::from_bits(bits)),
            ),
            (
                json!({"type":"json","value":{"type":"f64","value":hex}}),
                Value::Json(JsonValue::Number(JsonNumber::F64(f64::from_bits(bits)))),
            ),
        ] {
            let decoded = match parse_value(&tagged).expect("valid float") {
                Value::Float(value) | Value::Json(JsonValue::Number(JsonNumber::F64(value))) => {
                    value
                }
                other => panic!("expected float, got {other:?}"),
            };
            assert_eq!(decoded.to_bits(), bits);
            assert_eq!(encode_value(value), tagged);
        }
    }
}
