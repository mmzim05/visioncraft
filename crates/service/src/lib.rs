//! The runtime service: accounts and roles, and the HTTP API that the studio, the operator page
//! and tools such as the MCP server use.
//!
//! [`router`] gives an `axum` router over a [`App`]. Putting HTTPS in front of it is the job of
//! whoever serves it. Everything is denied until the first account is made (`POST /api/setup`),
//! and every other call needs a bearer token (`POST /api/login`, or an access token) whose role
//! has the permission the call needs.

mod accounts;
mod api;
mod throttle;
mod tls;

use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

pub use accounts::{ADMIN_ROLE, AccountError, Accounts, Permission};
pub use api::router;
pub use axum_server::Handle;
use runtime::Runtime;
pub use tls::{TlsIdentity, fingerprint, serve_tls};

/// How long a login lasts.
const SESSION_HOURS: u64 = 12;

/// A signed-in user.
pub(crate) struct Session {
    /// The account that signed in.
    pub(crate) name: String,
    pub(crate) role: String,
    pub(crate) expires: Instant,
}

/// What the API works on: the runtime and who may talk to it.
pub struct App {
    pub(crate) runtime: Runtime,
    pub(crate) accounts: Mutex<Accounts>,
    pub(crate) sessions: Mutex<HashMap<String, Session>>,
    pub(crate) throttle: Mutex<throttle::Throttle>,
    /// The program file an upgrade replaces. `None`: this runtime refuses upgrades.
    pub(crate) upgrade_target: Mutex<Option<std::path::PathBuf>>,
    /// Woken after an upgrade was written, so the runtime can stop and be started again.
    pub(crate) upgraded: tokio::sync::Notify,
}

impl App {
    /// Wraps a runtime. The accounts live in `<data_dir>/accounts.json`.
    ///
    /// # Errors
    ///
    /// [`AccountError`] when the accounts file cannot be read.
    pub fn new(runtime: Runtime, data_dir: &Path) -> Result<Arc<Self>, AccountError> {
        Ok(Arc::new(Self {
            runtime,
            accounts: Mutex::new(Accounts::open(&data_dir.join("accounts.json"))?),
            sessions: Mutex::new(HashMap::new()),
            throttle: Mutex::new(throttle::Throttle::default()),
            upgrade_target: Mutex::new(None),
            upgraded: tokio::sync::Notify::new(),
        }))
    }

    /// Lets a user with the `update_runtime` permission replace the program file `target` over the
    /// network. Without this call upgrades are refused.
    pub fn allow_upgrade(&self, target: &Path) {
        *self.upgrade_target.lock() = Some(target.to_owned());
    }

    /// Resolves after an upgrade was written. The runtime then stops, and the service manager
    /// (systemd) starts the new program.
    pub async fn upgraded(&self) {
        self.upgraded.notified().await;
    }

    /// The runtime behind the API.
    #[must_use]
    pub const fn runtime(&self) -> &Runtime {
        &self.runtime
    }
}

/// A new random token, 32 bytes as hex.
pub(crate) fn random_token() -> String {
    let mut bytes = [0_u8; 32];
    // A runtime that cannot get random numbers must not hand out guessable tokens.
    if getrandom::fill(&mut bytes).is_err() {
        std::process::abort();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What is kept of a token: its SHA-256 as hex.
pub(crate) fn hash_token(token: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) const fn session_lifetime() -> std::time::Duration {
    std::time::Duration::from_secs(SESSION_HOURS * 3600)
}
