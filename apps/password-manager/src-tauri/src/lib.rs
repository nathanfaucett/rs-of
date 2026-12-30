#[cfg(target_os = "android")]
mod android;
#[cfg(mobile)]
mod mobile;
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(mobile)]
    let builder = builder.plugin(tauri::plugin::Builder::new("mobile-autofill").js_init_script("window.updateAutofill = (revision, encrypted) => window.__TAURI_INTERNALS__.invoke('update_autofill', { revision, encrypted });".to_owned()).build()).invoke_handler(tauri::generate_handler![mobile::update_autofill]);
    builder
        .run(tauri::generate_context!())
        .expect("Password Manager must start");
}
