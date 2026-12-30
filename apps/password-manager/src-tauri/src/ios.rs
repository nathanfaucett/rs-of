use std::path::PathBuf;

use objc2_foundation::{NSFileManager, NSString};

pub fn snapshot_path() -> PathBuf {
    let group = NSString::from_str("group.com.aicacia.passwordmanager");
    NSFileManager::defaultManager()
        .containerURLForSecurityApplicationGroupIdentifier(&group)
        .and_then(|url| url.path())
        .filter(|path| !path.is_empty())
        .map(|path| PathBuf::from(path.to_string()).join("autofill.json"))
        // A non-directory parent makes both writes and temporary-file renames fail.
        .unwrap_or_else(|| PathBuf::from("/dev/null/autofill.json"))
}
