use js_sys::Promise;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

#[wasm_bindgen(module = "/src/indexeddb.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = open)]
    pub fn open(name: &str, kind: &str) -> Result<Promise, JsValue>;
    pub fn close(database: &JsValue);
    #[wasm_bindgen(js_name = watchCommitHints)]
    pub fn watch_commit_hints(name: &str, listener: &js_sys::Function) -> JsValue;
    #[wasm_bindgen(js_name = postCommitHint)]
    pub fn post_commit_hint(channel: &JsValue);
    #[wasm_bindgen(js_name = closeCommitHints)]
    pub fn close_commit_hints(channel: &JsValue);
    #[wasm_bindgen(catch, js_name = ensureOpen)]
    pub fn ensure_open(database: &JsValue) -> Result<(), JsValue>;
    #[wasm_bindgen(catch, js_name = inspectRevision)]
    pub fn inspect_revision(
        database: &JsValue,
        inspect: &js_sys::Function,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch, js_name = inspectLogicalRevision)]
    pub fn inspect_logical_revision(
        database: &JsValue,
        inspect: &js_sys::Function,
        local_only: bool,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch, js_name = rangePage)]
    pub fn range_page(
        database: &JsValue,
        table: &str,
        lower: &JsValue,
        upper: &JsValue,
        lower_open: bool,
        upper_open: bool,
        revision: Option<String>,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    pub fn commit(
        database: &JsValue,
        revision: &str,
        tables: &JsValue,
        records: &JsValue,
        emit_table_invalidations: bool,
        emit_logical: bool,
        local: bool,
    ) -> Result<Promise, JsValue>;
}
