use crate::Error;

pub const CONFLICT_FILE: &str = ".offs-conflict";
const MAX_PATH_BYTES: usize = 16 * 1024 - CONFLICT_FILE.len() - 1;

pub fn file(path: &str) -> Result<(), Error> {
    if path.is_empty() || path.ends_with('/') {
        return Err(Error::InvalidPath);
    }
    components(path)
}

pub fn directory(path: &str) -> Result<(), Error> {
    if path.is_empty() {
        return Ok(());
    }
    components(path)
}

fn components(path: &str) -> Result<(), Error> {
    let base = path.strip_suffix("/.offs-conflict").unwrap_or(path);
    if base.len() > MAX_PATH_BYTES {
        return Err(Error::SyncCapacity {
            item: "path bytes",
            max: MAX_PATH_BYTES,
        });
    }
    if path.starts_with('/')
        || path
            .split('/')
            .any(|component| component.is_empty() || matches!(component, "." | ".." | ".data"))
        || base.split('/').any(|component| component == CONFLICT_FILE)
        || base.is_empty()
    {
        return Err(Error::InvalidPath);
    }
    Ok(())
}
