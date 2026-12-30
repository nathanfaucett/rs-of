use std::{fs, num::NonZeroU32, path::Path};

use base64::{Engine, engine::general_purpose::STANDARD};
use ring::{
    aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey},
    digest::{SHA256, digest},
    pbkdf2,
};
use serde_json::{Value, json};

/// The OS adapter must authenticate the target before calling this function.
/// Without a selection only usernames and snapshot-bound identifiers are returned.
pub fn query(path: &Path, password: &str, target: &str, selection: Option<&str>) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let data: Value = serde_json::from_slice(&bytes).ok()?;
    let decode = |field: &str| STANDARD.decode(data[field].as_str()?).ok();
    let mut key = [0; 32];
    pbkdf2::derive(
        pbkdf2::PBKDF2_HMAC_SHA512,
        NonZeroU32::new(600_000)?,
        &decode("salt")?,
        password.as_bytes(),
        &mut key,
    );
    let cipher = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &key).ok()?);
    let mut buffer = decode("ciphertext")?;
    let plaintext = cipher
        .open_in_place(
            Nonce::try_assume_unique_for_key(&decode("nonce")?).ok()?,
            Aad::from(b"password-manager/autofill"),
            &mut buffer,
        )
        .ok()?;
    let entries: Value = serde_json::from_slice(plaintext).ok()?;
    let revision = STANDARD.encode(digest(&SHA256, &bytes));
    let mut choices = Vec::new();
    for (index, item) in entries.as_array()?.iter().enumerate() {
        if !item["targets"]
            .as_array()?
            .iter()
            .any(|value| value == target)
        {
            continue;
        }
        let token = format!("{revision}:{index}:{target}");
        let username = item["username"].as_str()?;
        if selection == Some(&token) {
            let result = json!({"username":username,"password":item["password"].as_str()?});
            return (fs::read(path).ok()? == bytes).then(|| result.to_string());
        }
        choices.push(json!({"username":username,"selection":token}));
    }
    (selection.is_none() && fs::read(path).ok()? == bytes)
        .then(|| Value::Array(choices).to_string())
}
