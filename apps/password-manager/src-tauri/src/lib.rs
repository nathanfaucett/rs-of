#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "linux")]
mod clipboard;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(mobile)]
mod mobile;
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(mobile)]
    let builder = builder
        .plugin(
            tauri::plugin::Builder::<_>::new("mobile-autofill")
                .js_init_script(include_str!("mobile.js"))
                .build(),
        )
        .invoke_handler(tauri::generate_handler![mobile::update_autofill]);
    #[cfg(any(target_os = "android", target_os = "linux"))]
    let builder = builder.plugin(tauri_plugin_clipboard_manager::init());
    #[cfg(target_os = "linux")]
    let builder = builder.invoke_handler(tauri::generate_handler![clipboard::check_clipboard]);
    builder
        .run(tauri::generate_context!())
        .expect("Password Manager must start");
}
