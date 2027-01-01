use sha2::{Digest, Sha256};
use tauri_plugin_clipboard_manager::ClipboardExt;

/// Tells if the clipboard holds the text with this SHA-256 digest, and clears it on request.
///
/// The page never gets the clipboard text. The command is async, because a read on the main thread
/// can deadlock when the text comes from this window.
#[tauri::command(async)]
pub fn check_clipboard(app: tauri::AppHandle, digest: String, clear: bool) -> Result<bool, String> {
    let clipboard = app.clipboard();
    let text = clipboard.read_text().map_err(|error| error.to_string())?;
    let held = matches_digest(&text, &digest);
    if held && clear {
        clipboard
            .write_text("")
            .map_err(|error| error.to_string())?;
    }
    Ok(held)
}

fn matches_digest(text: &str, digest: &str) -> bool {
    Sha256::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        == digest
}

#[cfg(test)]
mod tests {
    use super::matches_digest;

    #[test]
    fn matches_only_the_copied_text() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(matches_digest("abc", abc));
        assert!(!matches_digest("abcd", abc));
        assert!(!matches_digest("", abc));
    }
}
