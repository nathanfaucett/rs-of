use std::{
    any::Any,
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use crate::repo::RawKeyringRepo;
use keyring_core::api::CredentialStoreApi;
use keyring_core::mock::{Cred, Store as KeyringStore};

struct Store(Arc<KeyringStore>);

impl Store {
    fn new() -> Result<Arc<Self>, keyring_core::Error> {
        KeyringStore::new().map(|s| Arc::new(Self(s)))
    }
}

impl CredentialStoreApi for Store {
    fn vendor(&self) -> String {
        self.0.vendor()
    }
    fn id(&self) -> String {
        self.0.id()
    }
    fn build(
        &self,
        service: &str,
        user: &str,
        _: Option<&HashMap<&str, &str>>,
    ) -> keyring_core::Result<keyring_core::Entry> {
        self.0.build(service, user, None)
    }
    fn search(&self, spec: &HashMap<&str, &str>) -> keyring_core::Result<Vec<keyring_core::Entry>> {
        self.0.search(spec)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

// The default store is process-wide, so tests that replace it cannot overlap.
static DEFAULT_STORE: Mutex<()> = Mutex::new(());

#[test]
fn repositories_pin_the_startup_default_and_injection_does_not_replace_it() {
    let _guard = DEFAULT_STORE.lock().unwrap_or_else(PoisonError::into_inner);
    let first_store: Arc<dyn CredentialStoreApi + Send + Sync> =
        Store::new().expect("startup mock store");
    let second_store: Arc<dyn CredentialStoreApi + Send + Sync> =
        Store::new().expect("injected mock store");
    keyring_core::set_default_store(Arc::clone(&first_store));
    let raw = RawKeyringRepo::new("startup-service").expect("mock startup raw provider");
    raw.store("user", "client", "secret", b"startup-secret")
        .expect("store startup raw secret");
    keyring_core::set_default_store(second_store);
    assert_eq!(
        raw.load("user", "client", "secret")
            .expect("pinned startup raw backend"),
        Some(b"startup-secret".to_vec())
    );
    raw.delete("user", "client", "secret")
        .expect("delete pinned startup secret");
    assert!(
        raw.load("user", "client", "secret")
            .expect("deleted startup secret")
            .is_none()
    );
}

#[test]
fn independent_device_endpoint_slot_keeps_its_exact_reference_and_fails_closed() {
    use crate::setup_credentials::{create_setup_secret, delete_setup_secrets, load_setup_secret};

    let _guard = DEFAULT_STORE.lock().unwrap_or_else(PoisonError::into_inner);
    let store: Arc<dyn CredentialStoreApi + Send + Sync> =
        Store::new().expect("isolated independent provider");
    keyring_core::set_default_store(Arc::clone(&store));
    let service = "independent-setup:/isolated/device/setup-host";
    create_setup_secret(service, "endpoint").expect("fresh independent Device endpoint");
    let original = load_setup_secret(service, "endpoint").expect("existing endpoint");
    assert!(
        create_setup_secret(service, "endpoint").is_err(),
        "must not overwrite attempted material"
    );
    assert_eq!(
        load_setup_secret(service, "endpoint").expect("exact stable material"),
        original
    );
    let unrelated = store
        .build(service, "unrelated", None)
        .expect("unrelated slot");
    unrelated.set_secret(b"foreign").expect("foreign material");
    let endpoint = store
        .build(service, "endpoint", None)
        .expect("exact endpoint slot");
    endpoint
        .as_any()
        .downcast_ref::<Cred>()
        .expect("mock provider")
        .set_error(keyring_core::Error::Invalid(
            "provider".into(),
            "unavailable".into(),
        ));
    load_setup_secret(service, "endpoint").unwrap_err();
    assert_eq!(
        load_setup_secret(service, "endpoint").expect("provider recovery"),
        original
    );
    delete_setup_secrets(service, &[("endpoint".into(), true)]).expect("exact reset");
    assert!(
        load_setup_secret(service, "endpoint").is_err(),
        "missing attempted material is not regenerated"
    );
    delete_setup_secrets(service, &[("endpoint".into(), true)]).expect("reset continuation");
    assert_eq!(
        unrelated.get_secret().expect("foreign entry retained"),
        b"foreign"
    );
}
