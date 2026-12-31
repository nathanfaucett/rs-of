use std::{
    env, fs,
    io::{self, Write},
    path::PathBuf,
};

use db::open_private_storage;
use idp_server::{SIGNING_SECRET, read_signing_secret};
use idp_service::repo::EncryptedKeys;
use server_common::{random_capability, setup_files};

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let directory = PathBuf::from(
        args.next()
            .filter(|_| args.next().is_none())
            .ok_or_else(|| io::Error::other("usage: rewrap-signing-keys DATA_DIRECTORY"))?,
    );
    let current = directory.join(SIGNING_SECRET);
    let staged = directory.join("idp-signing.next");
    let old = read_signing_secret(&current)?;
    let unified = directory.join("unified.redb");
    let standalone = directory.join("idp-keys.redb");
    let path = match (unified.is_file(), standalone.is_file()) {
        (true, false) => unified,
        (false, true) => standalone,
        _ => return Err(io::Error::other("expected exactly one signing database")),
    };
    let host = open_private_storage(&path)?;
    let existing = setup_files::present(&staged)?;
    let keys = EncryptedKeys::open(&host, old);
    if !existing {
        keys.as_ref().map_err(|e| io::Error::other(e.to_string()))?;
        let mut file = setup_files::private_options(true).open(&staged)?;
        file.write_all(random_capability()?.as_bytes())?;
        file.sync_all()?;
        setup_files::sync_ancestry(&directory)?;
    }
    let next = read_signing_secret(&staged)?;
    match keys {
        Ok(mut repo) => repo.rewrap(next).map_err(io::Error::other)?,
        Err(_) => {
            EncryptedKeys::open(&host, next).map_err(io::Error::other)?;
        }
    }
    fs::rename(staged, current)?;
    setup_files::sync_ancestry(&directory)?;
    println!("Back up the replacement IdP signing secret separately from the database.");
    Ok(())
}
