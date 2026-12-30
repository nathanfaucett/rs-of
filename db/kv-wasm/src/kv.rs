use std::rc::Rc;

use ofdb_kv::{Client as InnerKvClient, Database, Transaction as InnerKvTransaction};
use serde_json::Value as Json;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::error::{facade_error, js_error};

use crate::value::{parse_json, value_to_json, write_json};

#[wasm_bindgen]
pub struct KvDatabase {
    database: Rc<Database>,
}

#[wasm_bindgen]
impl KvDatabase {
    /// Open a KV database backed by IndexedDB.
    pub async fn open(name: String) -> Result<KvDatabase, JsValue> {
        let database = Database::open_indexeddb(&name)
            .await
            .map_err(facade_error)?;
        Ok(Self {
            database: Rc::new(database),
        })
    }

    /// Create a query handle sharing this database's storage.
    pub fn client(&self) -> KvClient {
        KvClient {
            client: self.database.client(),
        }
    }

    /// Reconcile KV history over a caller-owned ordered transport.
    /// Aborting a session does not roll back batches already committed.
    #[cfg(feature = "sync")]
    pub async fn synchronize_history(
        &self,
        transport: &crate::kv_sync::KvSyncTransport,
        role: crate::kv_sync::KvSyncRole,
        can_apply: js_sys::Function,
    ) -> Result<(), JsValue> {
        crate::kv_sync::exchange_history(
            &self.database,
            transport,
            role,
            &can_apply,
            &[ofdb_kv::KvInvalidation::All],
        )
        .await
    }

    /// Exchanges the work captured for one peer.
    #[cfg(feature = "sync")]
    pub async fn synchronize_history_selected(
        &self,
        transport: &crate::kv_sync::KvSyncTransport,
        role: crate::kv_sync::KvSyncRole,
        can_apply: js_sys::Function,
        work: &crate::kv_sync::KvSyncWork,
    ) -> Result<(), JsValue> {
        work.exchange(&self.database, transport, role, &can_apply)
            .await
    }

    /// Observe committed changes for caller-owned synchronization.
    #[cfg(feature = "sync")]
    pub fn sync_changes(&self) -> Result<crate::kv_sync::KvChangeSubscription, JsValue> {
        crate::kv_sync::KvChangeSubscription::new(Rc::clone(&self.database))
    }
}

#[wasm_bindgen]
pub struct KvClient {
    client: InnerKvClient,
}

#[wasm_bindgen]
impl KvClient {
    pub async fn get(&self, key: String) -> Result<Option<String>, JsValue> {
        let value = self.client.get(&key).await.map_err(facade_error)?;
        Ok(value.map(|v| write_json(&value_to_json(&v)).unwrap_or_default()))
    }

    pub async fn set(&self, key: String, value: String) -> Result<(), JsValue> {
        let json_val: Json = parse_json(&value)?;
        let kv_value = crate::value::value_from_json(&json_val);
        self.client
            .set(&key, kv_value, None)
            .await
            .map_err(facade_error)?;
        Ok(())
    }

    pub async fn set_with_expiry(
        &self,
        key: String,
        value: String,
        expiry_ms: u64,
    ) -> Result<(), JsValue> {
        let json_val: Json = parse_json(&value)?;
        let kv_value = crate::value::value_from_json(&json_val);
        self.client
            .set(&key, kv_value, Some(expiry_ms as i64))
            .await
            .map_err(facade_error)?;
        Ok(())
    }

    pub async fn delete(&self, key: String) -> Result<(), JsValue> {
        self.client.delete(&key).await.map_err(facade_error)?;
        Ok(())
    }

    pub async fn scan(&self, start: String, end: String) -> Result<String, JsValue> {
        let results = self.client.scan(&start, &end).await.map_err(facade_error)?;
        let json_results: Vec<Json> = results
            .iter()
            .map(|(k, v)| {
                Json::Object(
                    [
                        ("key".to_owned(), Json::String(k.clone())),
                        ("value".to_owned(), value_to_json(v)),
                    ]
                    .into_iter()
                    .collect(),
                )
            })
            .collect();
        write_json(&Json::Array(json_results))
    }

    pub async fn scan_prefix(&self, prefix: String) -> Result<String, JsValue> {
        let results = self
            .client
            .scan_prefix(&prefix)
            .await
            .map_err(facade_error)?;
        let json_results: Vec<Json> = results
            .iter()
            .map(|(k, v)| {
                Json::Object(
                    [
                        ("key".to_owned(), Json::String(k.clone())),
                        ("value".to_owned(), value_to_json(v)),
                    ]
                    .into_iter()
                    .collect(),
                )
            })
            .collect();
        write_json(&Json::Array(json_results))
    }

    pub async fn scan_all(&self) -> Result<String, JsValue> {
        let results = self.client.scan_all().await.map_err(facade_error)?;
        let json_results: Vec<Json> = results
            .iter()
            .map(|(k, v)| {
                Json::Object(
                    [
                        ("key".to_owned(), Json::String(k.clone())),
                        ("value".to_owned(), value_to_json(v)),
                    ]
                    .into_iter()
                    .collect(),
                )
            })
            .collect();
        write_json(&Json::Array(json_results))
    }

    pub async fn transaction(&self) -> Result<KvTransaction, JsValue> {
        let tx = self.client.transaction().await.map_err(facade_error)?;
        Ok(KvTransaction { tx: Some(tx) })
    }

    pub fn with_deadline(&self, ms: u64) -> KvClient {
        KvClient {
            client: self
                .client
                .clone()
                .with_deadline(std::time::Duration::from_millis(ms)),
        }
    }

    pub fn clone_client(&self) -> KvClient {
        KvClient {
            client: self.client.clone(),
        }
    }
}

#[wasm_bindgen]
pub struct KvTransaction {
    tx: Option<InnerKvTransaction>,
}

impl KvTransaction {
    fn active_tx(&mut self) -> Result<&mut InnerKvTransaction, JsValue> {
        self.tx.as_mut().ok_or_else(transaction_closed)
    }
}

fn transaction_closed() -> JsValue {
    js_error("rejected", "transaction is closed")
}

#[wasm_bindgen]
impl KvTransaction {
    pub async fn get(&mut self, key: String) -> Result<Option<String>, JsValue> {
        let value = self.active_tx()?.get(&key).await.map_err(facade_error)?;
        Ok(value.map(|v| write_json(&value_to_json(&v)).unwrap_or_default()))
    }

    pub async fn set(&mut self, key: String, value: String) -> Result<(), JsValue> {
        let tx = self.active_tx()?;
        let json_val: Json = parse_json(&value)?;
        let kv_value = crate::value::value_from_json(&json_val);
        tx.set(&key, kv_value, None).await.map_err(facade_error)?;
        Ok(())
    }

    pub async fn set_with_expiry(
        &mut self,
        key: String,
        value: String,
        expiry_ms: u64,
    ) -> Result<(), JsValue> {
        let tx = self.active_tx()?;
        let json_val: Json = parse_json(&value)?;
        let kv_value = crate::value::value_from_json(&json_val);
        tx.set(&key, kv_value, Some(expiry_ms as i64))
            .await
            .map_err(facade_error)?;
        Ok(())
    }

    pub async fn delete(&mut self, key: String) -> Result<(), JsValue> {
        self.active_tx()?.delete(&key).await.map_err(facade_error)?;
        Ok(())
    }

    pub async fn scan(&mut self, start: String, end: String) -> Result<String, JsValue> {
        let results = self
            .active_tx()?
            .scan(&start, &end)
            .await
            .map_err(facade_error)?;
        let json_results: Vec<Json> = results
            .iter()
            .map(|(k, v)| {
                Json::Object(
                    [
                        ("key".to_owned(), Json::String(k.clone())),
                        ("value".to_owned(), value_to_json(v)),
                    ]
                    .into_iter()
                    .collect(),
                )
            })
            .collect();
        write_json(&Json::Array(json_results))
    }

    pub async fn scan_prefix(&mut self, prefix: String) -> Result<String, JsValue> {
        let results = self
            .active_tx()?
            .scan_prefix(&prefix)
            .await
            .map_err(facade_error)?;
        let json_results: Vec<Json> = results
            .iter()
            .map(|(k, v)| {
                Json::Object(
                    [
                        ("key".to_owned(), Json::String(k.clone())),
                        ("value".to_owned(), value_to_json(v)),
                    ]
                    .into_iter()
                    .collect(),
                )
            })
            .collect();
        write_json(&Json::Array(json_results))
    }

    pub async fn scan_all(&mut self) -> Result<String, JsValue> {
        let results = self.active_tx()?.scan_all().await.map_err(facade_error)?;
        let json_results: Vec<Json> = results
            .iter()
            .map(|(k, v)| {
                Json::Object(
                    [
                        ("key".to_owned(), Json::String(k.clone())),
                        ("value".to_owned(), value_to_json(v)),
                    ]
                    .into_iter()
                    .collect(),
                )
            })
            .collect();
        write_json(&Json::Array(json_results))
    }

    pub async fn commit(&mut self) -> Result<(), JsValue> {
        self.tx
            .take()
            .ok_or_else(transaction_closed)?
            .commit()
            .await
            .map_err(facade_error)?;
        Ok(())
    }

    pub async fn rollback(&mut self) -> Result<(), JsValue> {
        self.tx
            .take()
            .ok_or_else(transaction_closed)?
            .rollback()
            .await
            .map_err(facade_error)?;
        Ok(())
    }
}
