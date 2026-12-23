use std::{
    ffi::OsString,
    fmt,
    fs::File,
    io::{self, Read, Write},
    os::unix::fs::MetadataExt,
    path::{Component, Path},
    sync::{Arc, Mutex},
};

use axum::{
    extract::{Request, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    middleware::Next,
    response::{IntoResponse, Response},
};
use rustix::fs::{AtFlags, Mode, OFlags, mkdirat, open, openat, renameat, statat, unlinkat};
use rustix::io::Errno;
use rustix::process;
use std::env;
use std::fs::TryLockError;
use subtle::ConstantTimeEq;

use crate::setup_lock::SetupLock;

/// Host-local initial admission, not Installation identity, OAuth, peer enrollment,
/// or administrator authentication. Only wire this to setup routes.
///
/// The host must enforce HTTPS and origin/CORS restrictions. Explicit Authorization
/// avoids ambient-cookie/form CSRF, but is not an origin policy. Retrieve the code
/// from the private `state` file through protected host management only; never
/// return it over HTTP, log it, or put it in a URL. These Unix permissions protect
/// this capability, not existing domain private keys or their secure providers.
///
/// Methods perform synchronous durable IO; async hosts should use `spawn_blocking`.
/// Binding authorizes an exact retry, not mutual exclusion of provisioning work.
/// The host must coordinate that work and explicitly retire after completion;
/// dropping this handle or cancelling a request does neither.
pub struct SetupAdmission {
    inner: Mutex<LocalState>,
}

struct LocalState {
    parent: File,
    name: OsString,
    directory: File,
    lock: SetupLock,
    failed: bool,
    history: Option<Arc<dyn SetupAdmissionHistory>>,
}

/// Host-owned workflow persistence, independent of the temporary setup capability.
/// Implementations must bind exactly and retire atomically with host completion.
pub trait SetupAdmissionHistory: Send + Sync {
    /// Read the admission state.
    ///
    /// # Errors
    /// Returns an error if the state cannot be read.
    fn read(&self) -> io::Result<(String, bool)>;
    /// Bind an intent.
    ///
    /// # Errors
    /// Returns an error if the intent cannot be bound.
    fn bind(&self, intent: &str) -> io::Result<()>;
    /// Retire an intent.
    ///
    /// # Errors
    /// Returns an error if the intent cannot be retired.
    fn retire(&self, intent: &str) -> io::Result<()>;
}

struct Retained {
    code: Option<String>,
    intent: String,
}

/// Deliberately contains no credential, intent, path, or underlying IO error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupAdmissionError {
    Denied,
    Conflict,
    InvalidIntent,
    Unavailable,
}

impl fmt::Display for SetupAdmissionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Denied => "setup admission denied",
            Self::Conflict => "setup operation conflict",
            Self::InvalidIntent => "invalid setup operation identifier",
            Self::Unavailable => "setup admission unavailable",
        })
    }
}

#[allow(clippy::absolute_paths, reason = "std trait impl")]
impl std::error::Error for SetupAdmissionError {}

impl IntoResponse for SetupAdmissionError {
    fn into_response(self) -> Response {
        match self {
            Self::Denied => StatusCode::UNAUTHORIZED,
            Self::Conflict => StatusCode::CONFLICT,
            Self::InvalidIntent => StatusCode::BAD_REQUEST,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        }
        .into_response()
    }
}

impl fmt::Debug for SetupAdmission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SetupAdmission { .. }")
    }
}

#[allow(clippy::absolute_paths, reason = "std type alias")]
type Result<T> = std::result::Result<T, SetupAdmissionError>;

impl SetupAdmission {
    /// Protected local management only; never expose this capability through HTTP.
    /// Reads existing private state without creating admission or acquiring its worker lock.
    /// Get the protected code.
    ///
    /// # Errors
    /// Returns an error if the code cannot be read.
    pub fn protected_code(root: &Path) -> Result<Option<String>> {
        Self::protected_code_inner(root, None)
    }

    /// Get the protected code with history.
    ///
    /// # Errors
    /// Returns an error if the code cannot be read.
    pub fn protected_code_with_history(
        root: &Path,
        history: Arc<dyn SetupAdmissionHistory>,
    ) -> Result<Option<String>> {
        Self::protected_code_inner(root, Some(history))
    }

    fn protected_code_inner(
        root: &Path,
        history: Option<Arc<dyn SetupAdmissionHistory>>,
    ) -> Result<Option<String>> {
        if let Some(history) = &history {
            let (_, retired) = read_history(history).map_err(unavailable)?;
            if retired {
                return Ok(None);
            }
        }
        let (parent, name) = open_parent(root).map_err(unavailable)?;
        private(&parent, true).map_err(unavailable)?;
        let directory: File = openat(&parent, &name, directory_flags(), Mode::empty())
            .map_err(io::Error::from)
            .map_err(unavailable)?
            .into();
        private(&directory, true).map_err(unavailable)?;
        let lock_name = if history.is_some() { "state" } else { "lock" };
        let lock = local_file(&directory, lock_name, false).map_err(unavailable)?;
        LocalState {
            parent,
            name,
            directory,
            lock: SetupLock::unlocked(lock),
            failed: false,
            history,
        }
        .read()
        .map_err(unavailable)
        .map(|retained| retained.code)
    }

    /// Automatically generate only when a dedicated root is absent in an existing
    /// private, euid-owned parent. An existing root must contain valid retained
    /// state and lock; missing/corrupt state is never regenerated or repaired.
    /// All path components must be nonsymlink directories. The host must establish
    /// that this admission root belongs to a genuinely fresh host, not use a new
    /// root to bypass lost admission or already-provisioned owner state.
    /// Host opening preserves IO kinds; authorization methods redact local failures.
    /// Open the admission.
    ///
    /// # Errors
    /// Returns an error if the admission cannot be opened.
    pub fn open(root: &Path) -> io::Result<Self> {
        Self::open_inner(root, None)
    }

    /// Open the admission with history.
    ///
    /// # Errors
    /// Returns an error if the admission cannot be opened.
    pub fn open_with_history(
        root: &Path,
        history: Arc<dyn SetupAdmissionHistory>,
    ) -> io::Result<Self> {
        Self::open_inner(root, Some(history))
    }

    fn open_inner(
        root: &Path,
        history: Option<Arc<dyn SetupAdmissionHistory>>,
    ) -> io::Result<Self> {
        let (parent, name) = open_parent(root)?;
        private(&parent, true)?;
        let retired = history
            .as_ref()
            .map(read_history)
            .transpose()?
            .is_some_and(|(_, retired)| retired);
        let fresh = match mkdirat(&parent, &name, Mode::from_raw_mode(0o700)) {
            Ok(()) => {
                parent.sync_all()?;
                true
            }
            Err(Errno::EXIST) => false,
            Err(error) => return Err(error.into()),
        };
        let directory: File = openat(&parent, &name, directory_flags(), Mode::empty())?.into();
        private(&directory, true)?;
        let history_backed = history.is_some();
        let lock_name = if history_backed { "state" } else { "lock" };
        let missing_retired_state = retired
            && matches!(
                statat(&directory, "state", AtFlags::SYMLINK_NOFOLLOW),
                Err(Errno::NOENT)
            );
        let lock = local_file(&directory, lock_name, fresh || missing_retired_state)?;
        let lock = SetupLock::acquire(lock).map_err(|error| match error {
            TryLockError::WouldBlock => io::Error::new(
                io::ErrorKind::WouldBlock,
                "another setup operation owns admission",
            ),
            TryLockError::Error(error) => error,
        })?;
        let mut local = LocalState {
            parent,
            name,
            directory,
            lock,
            failed: false,
            history,
        };
        if fresh && !retired {
            local.lock.file().sync_all()?;
            local.directory.sync_all()?;
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
            let code: String = bytes.iter().fold(String::new(), |mut s, b| {
                use std::fmt::Write;
                write!(s, "{b:02x}").unwrap();
                s
            });
            if history_backed {
                local.lock.file().write_all(code.as_bytes())?;
                local.lock.file().sync_all()?;
                local.directory.sync_all()?;
            } else {
                local
                    .persist(&Retained {
                        code: Some(code),
                        intent: String::new(),
                    })
                    .map_err(io::Error::other)?;
            }
        }
        local.read()?;
        if history_backed && retired {
            local.cleanup_history();
        }
        Ok(Self {
            inner: Mutex::new(local),
        })
    }

    /// Read the current code through the host-local handle, never through HTTP.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "lock held for current code retrieval"
    )]
    pub(crate) fn current_code(&self) -> Result<Option<String>> {
        let mut local = self.inner.lock().map_err(unavailable)?;
        if local.failed {
            return Err(SetupAdmissionError::Unavailable);
        }
        match local.read().map_err(unavailable) {
            Ok(retained) => Ok(retained.code),
            Err(error) => {
                local.failed = true;
                Err(error)
            }
        }
    }

    /// Validate private retained IO/state and sticky failure only. This is not
    /// admission proof: even valid retired state is healthy. Reveals no code or
    /// intent, and performs synchronous IO like the authorized operations.
    /// Check health.
    ///
    /// # Errors
    /// Returns an error if the health check fails.
    pub fn health(&self) -> Result<()> {
        let mut local = self.inner.lock().map_err(unavailable)?;
        if local.failed {
            return Err(SetupAdmissionError::Unavailable);
        }
        let result = local.read().map_err(unavailable).map(|_| ());
        if result.is_err() {
            local.failed = true;
        }
        result
    }

    /// Check one explicit `Authorization: Setup <64 lowercase hex>` header.
    /// Check admission.
    ///
    /// # Errors
    /// Returns an error if the check fails.
    pub fn check(&self, headers: &HeaderMap) -> Result<()> {
        self.authorized(headers, |_, _| Ok(()))
    }

    /// Read the retained nonsecret intent with current setup authorization only.
    /// Does not bind, persist, or authorize a later request.
    /// Get the bound intent.
    ///
    /// # Errors
    /// Returns an error if the bound intent cannot be retrieved.
    pub fn bound_intent(&self, headers: &HeaderMap) -> Result<Option<String>> {
        let mut intent = None;
        self.authorized(headers, |_, retained| {
            if !retained.intent.is_empty() {
                intent = Some(retained.intent.clone());
            }
            Ok(())
        })?;
        Ok(intent)
    }

    /// Durably bind before any privileged mutation. The host supplies an exact,
    /// validated NONSECRET operation identifier (1..=1024 bytes, no controls).
    /// Never include raw passwords/secrets. This module cannot validate the host's
    /// operation contract or decide whether two different payloads mean a retry.
    /// Bind an intent.
    ///
    /// # Errors
    /// Returns an error if the bind fails.
    pub fn bind(&self, headers: &HeaderMap, intent: &str) -> Result<()> {
        valid_intent(intent)?;
        self.authorized(headers, |local, retained| {
            if retained.intent.is_empty() {
                intent.clone_into(&mut retained.intent);
                local.persist(retained)
            } else if retained.intent == intent {
                Ok(())
            } else {
                Err(SetupAdmissionError::Conflict)
            }
        })
    }

    /// Host lifecycle observation only, not mutation authority or an HTTP recovery contract.
    /// Get the host intent.
    ///
    /// # Errors
    /// Returns an error if the host intent cannot be retrieved.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "lock held for host intent retrieval"
    )]
    pub fn host_intent(&self) -> Result<Option<String>> {
        let mut local = self.inner.lock().map_err(unavailable)?;
        if local.failed {
            return Err(SetupAdmissionError::Unavailable);
        }
        match local.read().map_err(unavailable) {
            Ok(retained) => Ok((!retained.intent.is_empty()).then_some(retained.intent)),
            Err(error) => {
                local.failed = true;
                Err(error)
            }
        }
    }

    /// Inspect durable finalization without granting setup authority or exposing its code.
    /// Check if retired.
    ///
    /// # Errors
    /// Returns an error if the check fails.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "lock held for retirement check"
    )]
    pub fn is_retired(&self) -> Result<bool> {
        let mut local = self.inner.lock().map_err(unavailable)?;
        if local.failed {
            return Err(SetupAdmissionError::Unavailable);
        }
        match local.read().map_err(unavailable) {
            Ok(retained) => Ok(retained.code.is_none()),
            Err(error) => {
                local.failed = true;
                Err(error)
            }
        }
    }

    /// Read-only exact-result lookup after retirement; this grants no mutation authority.
    /// The host must additionally authenticate the completed User through its normal owner API.
    /// Check if retired matches.
    ///
    /// # Errors
    /// Returns an error if the check fails.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "lock held for retirement match check"
    )]
    #[allow(
        clippy::absolute_paths,
        reason = "external crate references in match arms"
    )]
    pub fn retired_matches(&self, intent: &str) -> Result<bool> {
        valid_intent(intent)?;
        let mut local = self.inner.lock().map_err(unavailable)?;
        if local.failed {
            return Err(SetupAdmissionError::Unavailable);
        }
        match local.read().map_err(unavailable) {
            Ok(retained) => Ok(retained.code.is_none() && retained.intent == intent),
            Err(error) => {
                local.failed = true;
                Err(error)
            }
        }
    }

    /// Explicitly retire the bound operation after successful host completion.
    /// Retirement removes the retained code and survives restart.
    /// Retire an intent.
    ///
    /// # Errors
    /// Returns an error if the retire fails.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "lock held for retire operation"
    )]
    pub fn retire(&self, headers: &HeaderMap, intent: &str) -> Result<()> {
        valid_intent(intent)?;
        self.authorized(headers, |local, retained| {
            retire_retained(local, retained, intent)
        })
    }

    /// Retire an already bound operation after the host verifies completion.
    /// This is host lifecycle authority, not an HTTP authorization substitute.
    /// Retire host.
    ///
    /// # Errors
    /// Returns an error if the retire fails.
    #[allow(
        clippy::significant_drop_tightening,
        reason = "lock held for host retire operation"
    )]
    pub fn retire_host(&self, intent: &str) -> Result<()> {
        valid_intent(intent)?;
        let mut local = self.inner.lock().map_err(unavailable)?;
        if local.failed {
            return Err(SetupAdmissionError::Unavailable);
        }
        let result = (|| {
            let mut retained = local.read().map_err(unavailable)?;
            retire_retained(&mut local, &mut retained, intent)
        })();
        if result == Err(SetupAdmissionError::Unavailable) {
            local.failed = true;
        }
        result
    }

    fn authorized(
        &self,
        headers: &HeaderMap,
        operation: impl FnOnce(&mut LocalState, &mut Retained) -> Result<()>,
    ) -> Result<()> {
        let code = header_code(headers)?;
        let mut local = self.inner.lock().map_err(unavailable)?;
        if local.failed {
            return Err(SetupAdmissionError::Unavailable);
        }
        let result = (|| {
            let mut retained = local.read().map_err(unavailable)?;
            let expected = retained.code.as_ref().ok_or(SetupAdmissionError::Denied)?;
            if !bool::from(expected.as_bytes().ct_eq(code.as_bytes())) {
                return Err(SetupAdmissionError::Denied);
            }
            operation(&mut local, &mut retained)
        })();
        if result == Err(SetupAdmissionError::Unavailable) {
            local.failed = true;
        }
        result
    }
}

/// Axum middleware for setup admission.
pub async fn setup_admission_middleware(
    State(admission): State<Arc<SetupAdmission>>,
    request: Request,
    next: Next,
) -> Response {
    let headers = request.headers().clone();
    #[allow(clippy::absolute_paths, reason = "external crate reference")]
    match tokio::task::spawn_blocking(move || admission.check(&headers)).await {
        Ok(Ok(())) => next.run(request).await,
        Ok(Err(error)) => error.into_response(),
        Err(_) => SetupAdmissionError::Unavailable.into_response(),
    }
}

impl LocalState {
    fn read(&self) -> io::Result<Retained> {
        private(&self.directory, true)?;
        match statat(&self.directory, "pending", AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => (),
            Ok(_) => return Err(invalid_state()),
            Err(error) => return Err(error.into()),
        }
        let history_backed = self.history.is_some();
        if let Some(history) = &self.history {
            let (intent, retired) = read_history(history)?;
            if retired {
                return Ok(Retained { code: None, intent });
            }
        }
        let lock_name = if history_backed { "state" } else { "lock" };
        let lock = local_file(&self.directory, lock_name, false)?;
        let held = self.lock.file().metadata()?;
        let current = lock.metadata()?;
        if held.ino() != current.ino() || held.dev() != current.dev() {
            return Err(invalid_state());
        }
        if history_backed {
            let intent = read_history(self.history.as_ref().expect("history-backed state"))?.0;
            let file = local_file(&self.directory, "state", false)?;
            let mut text = String::new();
            file.take(1200).read_to_string(&mut text)?;
            if !valid_code(&text) {
                return Err(invalid_state());
            }
            return Ok(Retained {
                code: Some(text),
                intent,
            });
        }
        let file = local_file(&self.directory, "state", false)?;
        let mut text = String::new();
        file.take(1200).read_to_string(&mut text)?;
        let mut parts = text.splitn(3, '\n');
        if parts.next() != Some("setup-admission-v1") {
            return Err(invalid_state());
        }
        let code = parts.next().ok_or_else(invalid_state)?;
        let intent = parts.next().ok_or_else(invalid_state)?.to_owned();
        if !intent.is_empty() && valid_intent(&intent).is_err() {
            return Err(invalid_state());
        }
        let code = if code == "retired" && !intent.is_empty() {
            None
        } else if valid_code(code) {
            Some(code.to_owned())
        } else {
            return Err(invalid_state());
        };
        Ok(Retained { code, intent })
    }

    fn persist(&mut self, retained: &Retained) -> Result<()> {
        if let Some(history) = &self.history {
            let result = if retained.code.is_none() {
                history.retire(&retained.intent)
            } else {
                history.bind(&retained.intent)
            };
            if result.is_err() {
                self.failed = true;
            }
            result.map_err(unavailable)?;
            if retained.code.is_none() {
                // Durable retirement wins even if temporary-code cleanup fails.
                self.cleanup_history();
            }
            return Ok(());
        }
        let result = (|| {
            let mut file = local_file(&self.directory, "pending", true).map_err(unavailable)?;
            write!(
                file,
                "setup-admission-v1\n{}\n{}",
                retained.code.as_deref().unwrap_or("retired"),
                retained.intent
            )
            .map_err(unavailable)?;
            file.sync_all().map_err(unavailable)?;
            renameat(&self.directory, "pending", &self.directory, "state").map_err(unavailable)?;
            self.directory.sync_all().map_err(unavailable)
        })();
        if result.is_err() {
            self.failed = true;
        }
        result
    }

    fn cleanup_history(&self) {
        let _ = unlinkat(&self.directory, "state", AtFlags::empty());
        let _ = self.directory.sync_all();
        let _ = unlinkat(&self.parent, &self.name, AtFlags::REMOVEDIR);
        let _ = self.parent.sync_all();
    }
}

fn retire_retained(local: &mut LocalState, retained: &mut Retained, intent: &str) -> Result<()> {
    if retained.intent != intent {
        return Err(SetupAdmissionError::Conflict);
    }
    if retained.code.is_none() {
        return Ok(());
    }
    retained.code = None;
    local.persist(retained)
}

fn read_history(history: &Arc<dyn SetupAdmissionHistory>) -> io::Result<(String, bool)> {
    let (intent, retired) = history.read()?;
    if (!intent.is_empty() && valid_intent(&intent).is_err()) || (retired && intent.is_empty()) {
        return Err(invalid_state());
    }
    Ok((intent, retired))
}

fn header_code(headers: &HeaderMap) -> Result<&str> {
    let mut values = headers.get_all(AUTHORIZATION).iter();
    let value = values.next().ok_or(SetupAdmissionError::Denied)?;
    if values.next().is_some() {
        return Err(SetupAdmissionError::Denied);
    }
    let code = value
        .to_str()
        .ok()
        .and_then(|value| value.strip_prefix("Setup "))
        .filter(|code| valid_code(code))
        .ok_or(SetupAdmissionError::Denied)?;
    Ok(code)
}

fn valid_code(code: &str) -> bool {
    code.len() == 64
        && code
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn valid_intent(intent: &str) -> Result<()> {
    if intent.is_empty() || intent.len() > 1024 || intent.chars().any(char::is_control) {
        Err(SetupAdmissionError::InvalidIntent)
    } else {
        Ok(())
    }
}

fn private(file: &File, directory: bool) -> io::Result<()> {
    let metadata = file.metadata()?;
    if metadata.uid() != process::geteuid().as_raw()
        || metadata.mode() & 0o077 != 0
        || if directory {
            !metadata.is_dir()
        } else {
            !metadata.is_file() || metadata.nlink() != 1 || metadata.len() > 1190
        }
    {
        return Err(invalid_state());
    }
    Ok(())
}

fn local_file(directory: &File, name: &str, fresh: bool) -> io::Result<File> {
    let flags = OFlags::RDWR
        | OFlags::NOFOLLOW
        | OFlags::CLOEXEC
        | OFlags::NONBLOCK
        | if fresh {
            OFlags::CREATE | OFlags::EXCL
        } else {
            OFlags::empty()
        };
    let file: File = openat(directory, name, flags, Mode::from_raw_mode(0o600))?.into();
    private(&file, false)?;
    Ok(file)
}

fn directory_flags() -> OFlags {
    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC
}

fn open_parent(root: &Path) -> io::Result<(File, OsString)> {
    let name = root.file_name().ok_or_else(invalid_state)?.to_os_string();
    let parent = open_directory(root.parent().ok_or_else(invalid_state)?)?;
    Ok((parent, name))
}

fn open_directory(path: &Path) -> io::Result<File> {
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        env::current_dir()?.join(path)
    };
    let mut directory: File = open("/", directory_flags(), Mode::empty())?.into();
    for component in absolute.components() {
        match component {
            Component::RootDir | Component::CurDir => (),
            Component::Normal(name) => {
                directory = openat(&directory, name, directory_flags(), Mode::empty())?.into();
            }
            _ => return Err(invalid_state()),
        }
    }
    Ok(directory)
}

fn unavailable<T>(_: T) -> SetupAdmissionError {
    SetupAdmissionError::Unavailable
}

fn invalid_state() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid retained setup admission evidence",
    )
}

#[cfg(test)]
mod lock_tests {
    use std::{fs, os::unix::fs::PermissionsExt};

    use super::SetupAdmission;

    #[test]
    fn drop_releases_lock_with_a_duplicate_descriptor_open() {
        let parent = tempfile::tempdir().expect("private parent");
        fs::set_permissions(parent.path(), fs::Permissions::from_mode(0o700))
            .expect("private parent permissions");
        let root = parent.path().join("admission");
        let mut admission = SetupAdmission::open(&root).expect("fresh admission");
        let duplicate = admission
            .inner
            .get_mut()
            .expect("admission state")
            .lock
            .file()
            .try_clone()
            .expect("duplicate descriptor models inheritance before exec");
        drop(admission);
        let reopened = SetupAdmission::open(&root);
        drop(duplicate);
        reopened.expect("admission lock released with its owner");
    }
}
