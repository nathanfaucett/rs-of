#[cfg(not(feature = "std"))]
use alloc::{format, string::String, vec::Vec};

use crate::{Error, ErrorKind, Migration, MigrationError, MigrationPhase};

/// Builds a sorted migration list from SQL files that the compiler embeds.
///
/// Paths are relative to the calling file. The result is that of
/// [`Migration::from_files`](crate::Migration::from_files).
#[macro_export]
macro_rules! migrations {
    ($($path:literal),* $(,)?) => {
        $crate::Migration::from_files([$(($path, ::core::include_str!($path))),*])
    };
}

impl Migration {
    /// Builds a migration list from pairs of path and SQL, sorted by version.
    ///
    /// The last path segment must be `<version>_<description>.sql`. The version is a
    /// positive `u32`; leading zeros are permitted. The description contains lowercase
    /// ASCII letters, digits, and underscores.
    ///
    /// # Errors
    ///
    /// Returns a `Plan` error for an invalid file name or a duplicate version.
    pub fn from_files<'a>(
        files: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Vec<Self>, MigrationError> {
        let mut migrations = files
            .into_iter()
            .map(|(path, sql)| {
                let (version, description) = parse_name(path).ok_or_else(|| {
                    plan_error(None, format!("invalid migration file name: {path}"))
                })?;
                Ok(Self::new(version, description, sql))
            })
            .collect::<Result<Vec<_>, MigrationError>>()?;
        migrations.sort_by_key(|migration| migration.version);
        for pair in migrations.windows(2) {
            if pair[0].version == pair[1].version {
                return Err(plan_error(
                    Some(pair[0].version),
                    "duplicate migration version",
                ));
            }
        }
        Ok(migrations)
    }
}

fn parse_name(path: &str) -> Option<(u32, &str)> {
    let (_, name) = path.rsplit_once('/').unwrap_or(("", path));
    let (version, description) = name.strip_suffix(".sql")?.split_once('_')?;
    // `u32::from_str` also accepts a leading plus sign.
    if !version.bytes().all(|byte| byte.is_ascii_digit())
        || description.is_empty()
        || !description
            .bytes()
            .all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
    {
        return None;
    }
    let version = version.parse().ok().filter(|version| *version > 0)?;
    Some((version, description))
}

fn plan_error(version: Option<u32>, message: impl Into<String>) -> MigrationError {
    MigrationError {
        version,
        phase: MigrationPhase::Plan,
        source: Error::new(ErrorKind::Validation, message),
    }
}
