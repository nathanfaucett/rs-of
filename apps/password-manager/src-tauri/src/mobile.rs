use std::{fs, io::ErrorKind, sync::Mutex};
#[cfg(target_os = "android")]
use tauri::Manager;

static REVISION: Mutex<Option<String>> = Mutex::new(None);

#[tauri::command]
pub fn update_autofill(
    _app: tauri::AppHandle,
    revision: String,
    encrypted: Option<String>,
) -> Result<(), String> {
    #[cfg(target_os = "android")]
    let path = _app
        .path()
        .app_data_dir()
        .map_err(|_| "Missing app directory")?
        .join("autofill.json");
    #[cfg(target_os = "ios")]
    let path = crate::ios::snapshot_path();
    let mut current = REVISION.lock().map_err(|_| "Snapshot unavailable")?;
    if let Some(data) = encrypted {
        if current.as_ref() != Some(&revision) {
            return Ok(());
        }
        let temp = path.with_extension("tmp");
        fs::write(&temp, data)
            .and_then(|()| fs::rename(temp, path))
            .map_err(|_| "Cannot save snapshot")?;
        *current = None;
    } else {
        *current = None;
        match fs::remove_file(path) {
            Ok(()) => {}
            // iOS without the App Group has a non-directory parent and never saved a snapshot.
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(_) => return Err("Cannot invalidate snapshot".into()),
        }
        *current = Some(revision);
    }
    Ok(())
}
