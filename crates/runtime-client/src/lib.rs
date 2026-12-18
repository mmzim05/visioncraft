//! A blocking client for the runtime API.
//!
//! A runtime makes its own certificate, so there is no authority to trust. The first time the
//! studio connects it asks for the fingerprint ([`fetch_fingerprint`]), the user compares it with
//! the one the runtime printed and confirms, and from then on every connection to that runtime
//! passes the pinned fingerprint to [`Client::connect`], which accepts that certificate and no
//! other.

use parking_lot::Mutex;
use std::collections::BTreeMap;
use std::sync::Arc;

use package::{Hash, Manifest};
use reqwest::blocking::Client as Http;
use rustls::DigitallySignedStruct;
use rustls::SignatureScheme;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{CryptoProvider, ring};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// Why a call to a runtime failed.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// The connection or the TLS handshake failed, for example because the certificate is not
    /// the pinned one.
    #[error("connection: {0}")]
    Connection(String),
    /// The runtime answered with an error.
    #[error("the runtime says ({status}): {message}")]
    Runtime {
        /// The HTTP status.
        status: u16,
        /// What the runtime said.
        message: String,
    },
    /// The answer was not what the API promises.
    #[error("unexpected answer: {0}")]
    Answer(String),
}

impl From<reqwest::Error> for ClientError {
    fn from(error: reqwest::Error) -> Self {
        // reqwest nests the cause (the rejected certificate) several errors deep.
        let mut text = error.to_string();
        let mut cause = std::error::Error::source(&error);
        while let Some(inner) = cause {
            text = format!("{text}: {inner}");
            cause = inner.source();
        }
        Self::Connection(text)
    }
}

/// The SHA-256 of a DER certificate as hex pairs with colons, the form people compare.
#[must_use]
pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Accepts the certificate with the pinned fingerprint, or any certificate while recording it
/// (the first contact, where the user has not confirmed a fingerprint yet).
#[derive(Debug)]
struct Pinned {
    pin: Option<String>,
    seen: Mutex<Option<String>>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let seen = fingerprint(end_entity.as_ref());
        *self.seen.lock() = Some(seen.clone());
        match &self.pin {
            Some(pin) if *pin != seen => Err(rustls::Error::General(format!(
                "the certificate is not the pinned one (it is {seen})"
            ))),
            _ => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            signature,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

// The `ring` backend has no post-quantum key exchange, which is why rustls marks it deprecated.
// The maintainer chose `ring` because it needs no more than a C compiler to build.
#[allow(deprecated)]
fn http(verifier: Arc<Pinned>) -> Result<Http, ClientError> {
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|error| ClientError::Connection(error.to_string()))?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    Ok(Http::builder().use_preconfigured_tls(config).build()?)
}

#[allow(deprecated)]
fn verifier(pin: Option<&str>) -> Arc<Pinned> {
    Arc::new(Pinned {
        pin: pin.map(str::to_owned),
        seen: Mutex::new(None),
        provider: Arc::new(ring::default_provider()),
    })
}

/// Connects once without trusting anything and returns the fingerprint of the certificate the
/// runtime at `address` (`host:port`) shows. The user must compare it with the one the runtime
/// printed before it is pinned.
///
/// # Errors
///
/// [`ClientError::Connection`] when the runtime cannot be reached.
pub fn fetch_fingerprint(address: &str) -> Result<String, ClientError> {
    let check = verifier(None);
    let client = http(Arc::clone(&check))?;
    // Any answer, even 401, means the handshake happened.
    client.get(format!("https://{address}/api/status")).send()?;
    let seen = check.seen.lock().clone();
    seen.ok_or_else(|| ClientError::Answer("no certificate was shown".to_owned()))
}

/// What `GET /api/status` says.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Status {
    /// `"activated"` or `"deactivated"`.
    pub state: String,
    /// What stopped the runtime, if anything.
    pub fault: Option<String>,
    /// The active program's package id.
    pub program: Option<String>,
    /// The name of the GPU the runtime runs on.
    pub gpu: String,
    /// Whether the GPU kernels were made ready.
    pub kernels_prepared: bool,
    /// The runtime's version.
    pub version: String,
}

/// What `GET /api/accounts` says: who may sign in, and what each role may do.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct AccountsAnswer {
    /// The role of each account, by account name.
    pub accounts: BTreeMap<String, String>,
    /// The permissions of each role, by role name. The permission names are the runtime's
    /// (`view_status`, `deploy`, ...).
    pub roles: BTreeMap<String, std::collections::BTreeSet<String>>,
}

/// A crash report the runtime wrote and nobody has acknowledged.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct CrashReport {
    /// The report's file name.
    pub name: Option<String>,
    /// The report: version, thread, message, location, what the runtime was doing, backtrace.
    pub text: String,
}

/// What a scan reported.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct ScanAnswer {
    /// The scan counter.
    pub number: u64,
    /// How long the scan took.
    pub duration_ms: f64,
    /// How many nodes failed.
    pub failed_nodes: usize,
    /// The first failure: node and message.
    pub first_failure: Option<(String, String)>,
    /// How each node did.
    #[serde(default)]
    pub nodes: Vec<NodeAnswer>,
}

/// How one node did in a scan.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct NodeAnswer {
    /// The node ids from the top of the program down to the node.
    pub path: Vec<String>,
    /// The node's name.
    pub name: String,
    /// `ok`, `failed`, `skipped` or `disabled`.
    pub status: String,
    /// The failure message, when it failed.
    pub message: Option<String>,
    /// How long the tool ran, in milliseconds.
    pub duration_ms: f64,
    /// Whether the result came from the cache.
    pub cached: bool,
    /// The outputs as short text by output name (not images).
    #[serde(default)]
    pub shown: BTreeMap<String, String>,
}

/// The package ids a runtime keeps.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Packages {
    /// The active one.
    pub active: Option<String>,
    /// All of them, newest last.
    pub history: Vec<String>,
}

/// Whether a device is usable.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct DeviceState {
    /// Whether the device works.
    pub connected: bool,
    /// Why not, when it does not.
    #[serde(default)]
    pub reason: Option<String>,
}

/// What `GET /api/devices` says.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct DevicesAnswer {
    /// What the runtime is configured with.
    pub config: devices::DevicesConfig,
    /// How each camera is doing, by name.
    pub camera_status: BTreeMap<String, DeviceState>,
    /// How each protocol link is doing, in configuration order.
    pub link_status: Vec<DeviceState>,
    /// What is wrong with the tag mappings of the running program.
    pub link_problems: Vec<String>,
}

/// One tag as the runtime reports it.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct TagEntry {
    /// The tag's permanent id.
    pub id: String,
    /// The tag's path, folders and name.
    pub name: String,
    /// The value as of the end of the last scan.
    pub value: tool_api::Value,
}

/// A connection to one runtime.
pub struct Client {
    http: Http,
    base: String,
    token: Option<String>,
}

impl Client {
    /// Prepares calls to the runtime at `address` (`host:port`). With `pin` only the certificate
    /// with that fingerprint is accepted.
    ///
    /// # Errors
    ///
    /// [`ClientError::Connection`] when the TLS setup fails.
    pub fn connect(address: &str, pin: &str) -> Result<Self, ClientError> {
        Ok(Self {
            http: http(verifier(Some(pin)))?,
            base: format!("https://{address}"),
            token: None,
        })
    }

    /// Uses an access token (made by an administrator) instead of a sign-in.
    #[must_use]
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::blocking::RequestBuilder {
        let request = self.http.request(method, format!("{}{path}", self.base));
        match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    /// Turns a non-success answer into an error carrying the runtime's message.
    fn check(
        response: reqwest::blocking::Response,
    ) -> Result<reqwest::blocking::Response, ClientError> {
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status().as_u16();
        let text = response.text().unwrap_or_default();
        let message = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|json| {
                json.get("error")
                    .and_then(|e| e.as_str())
                    .map(str::to_owned)
            })
            .unwrap_or(text);
        Err(ClientError::Runtime { status, message })
    }

    fn json<T: serde::de::DeserializeOwned>(
        &self,
        response: reqwest::blocking::Response,
    ) -> Result<T, ClientError> {
        Self::check(response)?
            .json()
            .map_err(|error| ClientError::Answer(error.to_string()))
    }

    /// Makes the first account (an administrator) on a runtime that has none.
    ///
    /// # Errors
    ///
    /// The runtime refuses, for example because an account exists.
    pub fn setup(&self, name: &str, password: &str) -> Result<(), ClientError> {
        let body = serde_json::json!({ "name": name, "password": password });
        Self::check(
            self.request(reqwest::Method::POST, "/api/setup")
                .json(&body)
                .send()?,
        )?;
        Ok(())
    }

    /// Signs in and keeps the session token for the next calls.
    ///
    /// # Errors
    ///
    /// The runtime refuses the name or password.
    pub fn login(&mut self, name: &str, password: &str) -> Result<(), ClientError> {
        let body = serde_json::json!({ "name": name, "password": password });
        let answer: serde_json::Value = self.json(
            self.request(reqwest::Method::POST, "/api/login")
                .json(&body)
                .send()?,
        )?;
        let token = answer
            .get("token")
            .and_then(|token| token.as_str())
            .ok_or_else(|| ClientError::Answer("no token".to_owned()))?;
        self.token = Some(token.to_owned());
        Ok(())
    }

    /// The runtime's state.
    ///
    /// # Errors
    ///
    /// The call fails or the role may not view the status.
    pub fn status(&self) -> Result<Status, ClientError> {
        self.json(self.request(reqwest::Method::GET, "/api/status").send()?)
    }

    /// Activates or deactivates the runtime.
    ///
    /// # Errors
    ///
    /// The call fails or the role may not change the state.
    pub fn set_state(&self, activated: bool) -> Result<(), ClientError> {
        let state = if activated {
            "activated"
        } else {
            "deactivated"
        };
        Self::check(
            self.request(reqwest::Method::POST, "/api/state")
                .json(&serde_json::json!({ "state": state }))
                .send()?,
        )?;
        Ok(())
    }

    /// Runs one scan now.
    ///
    /// # Errors
    ///
    /// The runtime has no program or is deactivated and refuses manual scans, or the call fails.
    pub fn scan(&self) -> Result<ScanAnswer, ClientError> {
        self.json(self.request(reqwest::Method::POST, "/api/scan").send()?)
    }

    /// The last image as PNG bytes and the scan that made it.
    ///
    /// # Errors
    ///
    /// No scan has made an image yet, or the call fails.
    pub fn last_image(&self) -> Result<(u64, Vec<u8>), ClientError> {
        let response = Self::check(
            self.request(reqwest::Method::GET, "/api/image/last")
                .send()?,
        )?;
        let scan = response
            .headers()
            .get("x-scan")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok())
            .unwrap_or(0);
        Ok((scan, response.bytes()?.to_vec()))
    }

    /// The overlay of the last scan's image: the scan number and the items to draw.
    ///
    /// # Errors
    ///
    /// No scan has made an image yet, or the call fails.
    pub fn last_overlay(&self) -> Result<(u64, Vec<tool_api::OverlayItem>), ClientError> {
        #[derive(Deserialize)]
        struct Overlay {
            scan: u64,
            overlay: Vec<tool_api::OverlayItem>,
        }
        let answer: Overlay = self.json(
            self.request(reqwest::Method::GET, "/api/overlay/last")
                .send()?,
        )?;
        Ok((answer.scan, answer.overlay))
    }

    /// Every tag with its id, path and value as of the end of the last scan.
    ///
    /// # Errors
    ///
    /// The role may not read tags, or the call fails.
    pub fn tag_list(&self) -> Result<Vec<TagEntry>, ClientError> {
        self.json(self.request(reqwest::Method::GET, "/api/tag-list").send()?)
    }

    /// The package ids the runtime keeps.
    ///
    /// # Errors
    ///
    /// The call fails.
    pub fn packages(&self) -> Result<Packages, ClientError> {
        self.json(self.request(reqwest::Method::GET, "/api/packages").send()?)
    }

    /// Makes an earlier package the active one again (`POST /api/packages/{id}/rollback`). It is
    /// activated as a deploy is, so it needs the same care: the runtime stops its scans between
    /// two scans and starts the older program.
    ///
    /// # Errors
    ///
    /// The role may not roll back, the runtime does not know the package, or the call fails.
    pub fn rollback(&self, id: &str) -> Result<(), ClientError> {
        Self::check(
            self.request(
                reqwest::Method::POST,
                &format!("/api/packages/{id}/rollback"),
            )
            .send()?,
        )?;
        Ok(())
    }

    /// The devices the runtime is configured with and how each one is doing.
    ///
    /// # Errors
    ///
    /// The role may not manage devices, or the call fails.
    pub fn devices(&self) -> Result<DevicesAnswer, ClientError> {
        self.json(self.request(reqwest::Method::GET, "/api/devices").send()?)
    }

    /// Replaces the devices. The runtime saves them and runs its program again with them.
    ///
    /// # Errors
    ///
    /// The role may not manage devices, or the call fails.
    pub fn set_devices(&self, wanted: &devices::DevicesConfig) -> Result<(), ClientError> {
        Self::check(
            self.request(reqwest::Method::PUT, "/api/devices")
                .json(wanted)
                .send()?,
        )?;
        Ok(())
    }

    /// The accounts and roles.
    ///
    /// # Errors
    ///
    /// The role may not manage accounts, or the call fails.
    pub fn accounts(&self) -> Result<AccountsAnswer, ClientError> {
        self.json(self.request(reqwest::Method::GET, "/api/accounts").send()?)
    }

    /// Defines a role, or replaces the permissions of one.
    ///
    /// # Errors
    ///
    /// The role may not manage accounts, a permission is unknown, or the call fails.
    pub fn define_role(
        &self,
        name: &str,
        permissions: &std::collections::BTreeSet<String>,
    ) -> Result<(), ClientError> {
        Self::check(
            self.request(reqwest::Method::POST, "/api/roles")
                .json(&serde_json::json!({ "name": name, "permissions": permissions }))
                .send()?,
        )?;
        Ok(())
    }

    /// Makes an account with a role.
    ///
    /// # Errors
    ///
    /// The role may not manage accounts, the name is taken, the password is too short, the role
    /// is unknown, or the call fails.
    pub fn add_account(&self, name: &str, password: &str, role: &str) -> Result<(), ClientError> {
        Self::check(
            self.request(reqwest::Method::POST, "/api/accounts")
                .json(&serde_json::json!({ "name": name, "password": password, "role": role }))
                .send()?,
        )?;
        Ok(())
    }

    /// Removes an account. Whoever is signed in as it is signed out.
    ///
    /// # Errors
    ///
    /// The role may not manage accounts, the account is unknown or the last administrator, or the
    /// call fails.
    pub fn remove_account(&self, name: &str) -> Result<(), ClientError> {
        Self::check(
            self.request(reqwest::Method::DELETE, &format!("/api/accounts/{name}"))
                .send()?,
        )?;
        Ok(())
    }

    /// Gives another account a new password. That account is signed out.
    ///
    /// # Errors
    ///
    /// The role may not manage accounts, the account is unknown, the password is too short, or
    /// the call fails.
    pub fn reset_password(&self, name: &str, password: &str) -> Result<(), ClientError> {
        Self::check(
            self.request(
                reqwest::Method::PUT,
                &format!("/api/accounts/{name}/password"),
            )
            .json(&serde_json::json!({ "password": password }))
            .send()?,
        )?;
        Ok(())
    }

    /// Changes the password of the account that is signed in.
    ///
    /// # Errors
    ///
    /// The current password is wrong, the new one is too short, the session is an access token,
    /// or the call fails.
    pub fn change_password(&self, current: &str, new: &str) -> Result<(), ClientError> {
        Self::check(
            self.request(reqwest::Method::POST, "/api/password")
                .json(&serde_json::json!({ "current": current, "new": new }))
                .send()?,
        )?;
        Ok(())
    }

    /// The crash reports nobody has acknowledged yet.
    ///
    /// # Errors
    ///
    /// The role may not view the status, or the call fails.
    pub fn crashes(&self) -> Result<Vec<CrashReport>, ClientError> {
        #[derive(Deserialize)]
        struct Crashes {
            reports: Vec<CrashReport>,
        }
        let answer: Crashes =
            self.json(self.request(reqwest::Method::GET, "/api/crashes").send()?)?;
        Ok(answer.reports)
    }

    /// Marks the crash reports as read, so the boot state applies again at the next start. Answers
    /// how many it marked.
    ///
    /// # Errors
    ///
    /// The role may not activate the runtime, or the call fails.
    pub fn acknowledge_crashes(&self) -> Result<usize, ClientError> {
        #[derive(Deserialize)]
        struct Done {
            acknowledged: usize,
        }
        let answer: Done = self.json(
            self.request(reqwest::Method::POST, "/api/crashes/acknowledge")
                .send()?,
        )?;
        Ok(answer.acknowledged)
    }

    /// The installed drivers with the schemas of their settings.
    ///
    /// # Errors
    ///
    /// The role may not manage devices, or the call fails.
    pub fn drivers(&self) -> Result<Vec<driver_api::DriverDescriptor>, ClientError> {
        #[derive(Deserialize)]
        struct Drivers {
            drivers: Vec<driver_api::DriverDescriptor>,
        }
        let answer: Drivers =
            self.json(self.request(reqwest::Method::GET, "/api/drivers").send()?)?;
        Ok(answer.drivers)
    }

    /// Sends a new runtime program. The runtime must be deactivated; it stops after it has
    /// replaced its file, and the service manager starts the new one.
    ///
    /// # Errors
    ///
    /// The runtime refuses, or a call fails.
    pub fn upgrade(&self, program: &[u8]) -> Result<(), ClientError> {
        use sha2::Digest;
        let sum: String = sha2::Sha256::digest(program)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Self::check(
            self.request(reqwest::Method::POST, "/api/upgrade")
                .header("x-sha256", sum)
                .body(program.to_vec())
                .send()?,
        )
        .map(|_| ())
    }

    /// Deploys a package: asks which files the runtime lacks, uploads only those, then
    /// activates. `confirm` is needed when the runtime is activated.
    ///
    /// # Errors
    ///
    /// The runtime refuses, or a call fails.
    pub fn deploy(
        &self,
        manifest: &Manifest,
        objects: &BTreeMap<Hash, Vec<u8>>,
        confirm: bool,
    ) -> Result<String, ClientError> {
        let plan: serde_json::Value = self.json(
            self.request(reqwest::Method::POST, "/api/deploy/plan")
                .json(manifest)
                .send()?,
        )?;
        let missing = plan
            .get("missing")
            .and_then(|list| list.as_array())
            .ok_or_else(|| ClientError::Answer("no list of missing files".to_owned()))?;
        for hash in missing.iter().filter_map(|hash| hash.as_str()) {
            let parsed: Hash = hash
                .parse()
                .map_err(|_| ClientError::Answer(format!("'{hash}' is not a hash")))?;
            let bytes = objects.get(&parsed).ok_or_else(|| {
                ClientError::Answer(format!(
                    "the runtime wants {hash}, which the package does not hold"
                ))
            })?;
            Self::check(
                self.request(reqwest::Method::PUT, &format!("/api/objects/{hash}"))
                    .body(bytes.clone())
                    .send()?,
            )?;
        }
        let answer: serde_json::Value = self.json(
            self.request(reqwest::Method::POST, "/api/deploy/activate")
                .json(&serde_json::json!({ "manifest": manifest, "confirm": confirm }))
                .send()?,
        )?;
        Ok(answer
            .get("active")
            .and_then(|id| id.as_str())
            .unwrap_or_default()
            .to_owned())
    }
}
