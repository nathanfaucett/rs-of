use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use iroh::SecretKey;

/// Reads the private key of the Node in `root`. `create` makes one if there is none.
///
/// # Errors
/// Returns an error if the key file is missing, invalid or cannot be saved.
pub fn device_key(root: &Path, create: bool) -> io::Result<SecretKey> {
    if create {
        fs::create_dir_all(root)?;
    }
    let path = root.join("device.key");
    if create && !path.try_exists()? {
        let key = SecretKey::generate();
        let mut options = fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600)
        };
        let mut file = options.write(true).create_new(true).open(&path)?;
        file.write_all(&key.to_bytes())?;
        file.sync_all()?;
    }
    let bytes = fs::read(path)?.try_into().map_err(|bytes: Vec<u8>| {
        io::Error::other(format!("device key has {} bytes, expected 32", bytes.len()))
    })?;
    Ok(SecretKey::from_bytes(&bytes))
}
