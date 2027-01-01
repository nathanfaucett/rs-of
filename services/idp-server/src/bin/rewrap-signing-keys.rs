use std::{env, ffi::OsString, io, path::PathBuf};

use idp_server::{AppConfig, SigningDeployment, replace_lost_signing_secret, rewrap_signing_keys};

const USAGE: &str = "usage: rewrap-signing-keys DATA_DIRECTORY
       rewrap-signing-keys --replace-lost-secret DATA_DIRECTORY [--identity-database PATH] [--key-namespace NAME]
       rewrap-signing-keys [--replace-lost-secret] --config IDP_CONFIG (for an IdP that uses a Node)";

#[tokio::main]
async fn main() -> io::Result<()> {
    let usage = || io::Error::other(USAGE);
    let mut args = env::args_os().skip(1).peekable();
    let recover = args
        .next_if(|value| value == "--replace-lost-secret")
        .is_some();
    if args.next_if(|value| value == "--config").is_some() {
        let path = args.next().map(PathBuf::from).ok_or_else(usage)?;
        if args.next().is_some() {
            return Err(usage());
        }
        let config = AppConfig::try_from(path.as_path()).map_err(io::Error::other)?;
        let deployment = SigningDeployment::on_node(&config).await?;
        return if recover {
            replace_lost(&deployment, &config.key_namespace).await
        } else {
            rewrap(&deployment)
        };
    }
    let directory = args
        .next()
        .filter(|value| !value.to_string_lossy().starts_with('-'))
        .map(PathBuf::from)
        .ok_or_else(usage)?;
    if !recover {
        if args.next().is_some() {
            return Err(usage());
        }
        return rewrap(&SigningDeployment::local(&directory, None)?);
    }
    let mut identity = None;
    let mut namespace = AppConfig::default().key_namespace;
    while let Some(option) = args.next() {
        let value: OsString = args.next().ok_or_else(usage)?;
        match option.to_str() {
            Some("--identity-database") => identity = Some(PathBuf::from(value)),
            Some("--key-namespace") => namespace = value.into_string().map_err(|_value| usage())?,
            _ => return Err(usage()),
        }
    }
    let deployment = SigningDeployment::local(&directory, identity.as_deref())?;
    replace_lost(&deployment, &namespace).await
}

fn rewrap(deployment: &SigningDeployment) -> io::Result<()> {
    rewrap_signing_keys(deployment)?;
    println!(
        "Back up the replacement IdP signing secret separately from the database.
The issuer key did not change. If someone may have the old secret, start the IdP and rotate the issuer key in Management now. They can still read the issuer key from any copy of the database, old or new. Rotation signs everyone out."
    );
    Ok(())
}

async fn replace_lost(deployment: &SigningDeployment, namespace: &str) -> io::Result<()> {
    replace_lost_signing_secret(deployment, namespace).await?;
    println!(
        "The IdP has a working signing secret and issuer key. Unless this run finished an interrupted secret replacement, the issuer key is new and everyone must sign in again.
Back up the new IdP signing secret separately from the database."
    );
    Ok(())
}
