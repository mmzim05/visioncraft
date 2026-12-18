//! The HTTP API.

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;

use axum::Extension;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use package::{Hash, Manifest};
use runtime::{RuntimeError, ScanReport, State as RunState};
use serde::{Deserialize, Serialize};
use tool_api::Value;
use visioncore::TagId;

use crate::accounts::{AccountError, Permission};
use crate::{App, Session, hash_token, random_token, session_lifetime};

/// The API as an `axum` router.
pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/api/setup", post(setup))
        .route("/api/login", post(login))
        .route("/api/status", get(status))
        .route("/api/live", get(live))
        .route("/api/state", post(set_state))
        .route("/api/scan", post(scan))
        .route("/api/image/last", get(last_image))
        .route("/api/overlay/last", get(last_overlay))
        .route("/", get(page))
        .route("/api/tag-list", get(tag_list))
        .route("/api/tags", get(tags))
        .route("/api/tags/{id}", put(write_tag))
        .route("/api/deploy/plan", post(plan))
        .route("/api/objects/{hash}", put(upload))
        .route("/api/deploy/activate", post(activate))
        .route("/api/packages", get(packages))
        .route("/api/packages/{id}/rollback", post(rollback))
        .route("/api/roles", post(define_role))
        .route("/api/accounts", get(list_accounts).post(add_account))
        .route(
            "/api/accounts/{name}",
            axum::routing::delete(remove_account),
        )
        .route("/api/accounts/{name}/password", put(reset_password))
        .route("/api/password", post(change_password))
        .route("/api/tokens", post(make_token))
        .route("/api/devices", get(get_devices).put(put_devices))
        .route("/api/drivers", get(drivers))
        .route(
            "/api/tag-permissions",
            get(get_tag_permissions).put(put_tag_permissions),
        )
        .route(
            "/api/upgrade",
            post(upgrade)
                .layer(axum::extract::DefaultBodyLimit::max(512 * 1024 * 1024))
                // Outside the body limit and the extractor: a caller without the permission is
                // turned away before any of the program is read into memory.
                .layer(axum::middleware::from_fn_with_state(
                    Arc::clone(&app),
                    upgrade_gate,
                )),
        )
        .route("/api/crashes", get(crashes))
        .route("/api/crashes/acknowledge", post(acknowledge_crashes))
        .with_state(app)
}

/// An error answer: a status and `{"error": "..."}`.
struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

impl From<AccountError> for ApiError {
    fn from(error: AccountError) -> Self {
        let status = match error {
            AccountError::AlreadySetUp => StatusCode::CONFLICT,
            AccountError::Unknown(_) => StatusCode::NOT_FOUND,
            AccountError::Invalid(_) => StatusCode::BAD_REQUEST,
            AccountError::Io(_) | AccountError::Format(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self(status, error.to_string())
    }
}

impl From<RuntimeError> for ApiError {
    fn from(error: RuntimeError) -> Self {
        let status = match error {
            RuntimeError::NoProgram | RuntimeError::Deactivated => StatusCode::CONFLICT,
            RuntimeError::Program(_)
            | RuntimeError::NoSuchProgram(_)
            | RuntimeError::Tag(_)
            | RuntimeError::Kernels(_) => StatusCode::UNPROCESSABLE_ENTITY,
            RuntimeError::Package(_) => StatusCode::BAD_REQUEST,
            RuntimeError::Stopped | RuntimeError::Thread(_) | RuntimeError::NoGpu(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        Self(status, error.to_string())
    }
}

fn bad(message: impl ToString) -> ApiError {
    ApiError(StatusCode::BAD_REQUEST, message.to_string())
}

type Reply<T> = Result<Json<T>, ApiError>;

/// Checks the bearer token and that its role may do `needed`.
fn authorize(app: &App, headers: &HeaderMap, needed: Permission) -> Result<String, ApiError> {
    let denied = |status, message: &str| ApiError(status, message.to_owned());
    let accounts = app.accounts.lock();
    if accounts.is_empty() {
        return Err(denied(
            StatusCode::UNAUTHORIZED,
            "no account exists yet: set up the first account",
        ));
    }
    let token = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| denied(StatusCode::UNAUTHORIZED, "sign in first"))?;
    let session_role = {
        let mut sessions = app.sessions.lock();
        sessions.retain(|_, session| session.expires > Instant::now());
        sessions
            .get(&hash_token(token))
            .map(|session| session.role.clone())
    };
    let role = session_role
        .or_else(|| accounts.token_role(token))
        .ok_or_else(|| denied(StatusCode::UNAUTHORIZED, "the token is not valid"))?;
    if accounts.permissions(&role).contains(&needed) {
        Ok(role)
    } else {
        Err(denied(
            StatusCode::FORBIDDEN,
            &format!("this role may not do that ({needed:?})"),
        ))
    }
}

/// Runs a call that may wait for the scan thread off the async threads.
async fn blocking<T, F>(app: &Arc<App>, work: F) -> Result<T, ApiError>
where
    T: Send + 'static,
    F: FnOnce(&App) -> Result<T, ApiError> + Send + 'static,
{
    let app = Arc::clone(app);
    tokio::task::spawn_blocking(move || work(&app))
        .await
        .map_err(|error| ApiError(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?
}

#[derive(Deserialize)]
struct Credentials {
    name: String,
    password: String,
}

async fn setup(
    State(app): State<Arc<App>>,
    Json(body): Json<Credentials>,
) -> Reply<serde_json::Value> {
    blocking(&app, move |app| {
        app.accounts
            .lock()
            .create_first(&body.name, &body.password)?;
        Ok(Json(serde_json::json!({ "created": body.name })))
    })
    .await
}

async fn login(
    State(app): State<Arc<App>>,
    address: Option<Extension<ConnectInfo<SocketAddr>>>,
    Json(body): Json<Credentials>,
) -> Result<Response, ApiError> {
    let keys = [
        Some(format!("user:{}", body.name)),
        address.map(|Extension(ConnectInfo(address))| format!("ip:{}", address.ip())),
    ];
    let keys: Vec<String> = keys.into_iter().flatten().collect();
    // A key that has failed too often waits, and says for how long.
    let now = Instant::now();
    {
        let mut throttle = app.throttle.lock();
        let wait = keys
            .iter()
            .filter_map(|key| throttle.blocked_for(key, now))
            .max();
        if let Some(wait) = wait {
            let seconds = wait.as_secs() + 1;
            return Ok((
                StatusCode::TOO_MANY_REQUESTS,
                [("retry-after", seconds.to_string())],
                Json(serde_json::json!({
                    "error": format!("too many wrong passwords: try again in {seconds} s")
                })),
            )
                .into_response());
        }
    }
    let answer = blocking(&app, move |app| {
        let role = app.accounts.lock().verify(&body.name, &body.password);
        let name = body.name.clone();
        let mut throttle = app.throttle.lock();
        let Some(role) = role else {
            for key in &keys {
                throttle.fail(key, Instant::now());
            }
            return Err(ApiError(
                StatusCode::UNAUTHORIZED,
                "wrong name or password".to_owned(),
            ));
        };
        for key in &keys {
            throttle.clear(key);
        }
        drop(throttle);
        let token = random_token();
        app.sessions.lock().insert(
            hash_token(&token),
            Session {
                name,
                role,
                expires: Instant::now() + session_lifetime(),
            },
        );
        Ok(Json(serde_json::json!({ "token": token })))
    })
    .await?;
    Ok(answer.into_response())
}

fn state_name(state: RunState) -> &'static str {
    match state {
        RunState::Activated => "activated",
        RunState::Deactivated => "deactivated",
    }
}

/// How often the live socket looks for a change.
const LIVE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(200);

/// What the live socket tells a page: the numbers it needs to know whether to fetch again.
fn live_state(app: &App) -> serde_json::Value {
    serde_json::json!({
        "scan": app.runtime.last_frame().map(|frame| frame.scan),
        "state": state_name(app.runtime.state()),
        "fault": app.runtime.fault(),
        "program": app.runtime.active_program().map(|id| id.to_string()),
        "tags": app.runtime.tags(),
    })
}

/// `GET /api/live`: a WebSocket that tells a page at once when something changed, so the page
/// fetches the image and the tags only then, and does not poll. A browser cannot set headers on a
/// WebSocket, and a token in the address would end up in logs, so the first message the page sends
/// is its token: `{"token": "..."}`. A wrong token or a missing permission closes the socket.
async fn live(State(app): State<Arc<App>>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| live_session(app, socket))
}

async fn live_session(app: Arc<App>, mut socket: WebSocket) {
    let first = tokio::time::timeout(std::time::Duration::from_secs(10), socket.recv()).await;
    let token = match first {
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|value| value.get("token")?.as_str().map(str::to_owned)),
        _ => None,
    };
    let mut headers = HeaderMap::new();
    if let Some(value) = token.and_then(|token| format!("Bearer {token}").parse().ok()) {
        headers.insert("authorization", value);
    }
    if let Err(ApiError(_, message)) = authorize(&app, &headers, Permission::ViewStatus) {
        let _ = socket
            .send(Message::Text(
                serde_json::json!({ "error": message }).to_string().into(),
            ))
            .await;
        return;
    }
    let mut last = None;
    let mut ticker = tokio::time::interval(LIVE_INTERVAL);
    loop {
        tokio::select! {
            _ = ticker.tick() => {
                let now = live_state(&app);
                if last.as_ref() != Some(&now) {
                    if socket.send(Message::Text(now.to_string().into())).await.is_err() {
                        return;
                    }
                    last = Some(now);
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
        }
    }
}

async fn status(State(app): State<Arc<App>>, headers: HeaderMap) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ViewStatus)?;
    let runtime = &app.runtime;
    let (links, link_problems) = runtime.links();
    let links: Vec<serde_json::Value> = links
        .into_iter()
        .map(|(driver, status)| match status {
            driver_api::DeviceStatus::Connected => {
                serde_json::json!({ "driver": driver, "connected": true })
            }
            driver_api::DeviceStatus::Disconnected(reason) => {
                serde_json::json!({ "driver": driver, "connected": false, "reason": reason })
            }
        })
        .collect();
    Ok(Json(serde_json::json!({
        "links": links,
        "link_problems": link_problems,
        "state": state_name(runtime.state()),
        "fault": runtime.fault(),
        "program": runtime.active_program().map(|id| id.to_string()),
        "gpu": runtime.gpu_name(),
        "kernels_prepared": runtime.kernels_prepared(),
        "version": env!("CARGO_PKG_VERSION"),
    })))
}

#[derive(Deserialize)]
struct StateRequest {
    state: String,
}

async fn set_state(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(body): Json<StateRequest>,
) -> Reply<serde_json::Value> {
    let (wanted, needed) = match body.state.as_str() {
        "activated" => (RunState::Activated, Permission::Activate),
        "deactivated" => (RunState::Deactivated, Permission::Deactivate),
        other => return Err(bad(format!("'{other}' is not a state"))),
    };
    authorize(&app, &headers, needed)?;
    app.runtime.set_state(wanted);
    Ok(Json(serde_json::json!({ "state": state_name(wanted) })))
}

#[derive(Serialize)]
struct ScanAnswer {
    number: u64,
    duration_ms: f64,
    failed_nodes: usize,
    first_failure: Option<(String, String)>,
    nodes: Vec<NodeAnswer>,
}

/// How one node did, as the API tells it.
#[derive(Serialize)]
struct NodeAnswer {
    /// The node ids from the top of the program down to the node, as text.
    path: Vec<String>,
    name: String,
    /// `ok`, `failed`, `skipped` or `disabled`.
    status: &'static str,
    /// The failure message, when it failed.
    message: Option<String>,
    duration_ms: f64,
    cached: bool,
    /// The outputs as short text by output name (not images).
    shown: BTreeMap<String, String>,
}

impl From<ScanReport> for ScanAnswer {
    fn from(report: ScanReport) -> Self {
        Self {
            number: report.number,
            duration_ms: report.duration.as_secs_f64() * 1000.0,
            failed_nodes: report.failed_nodes,
            first_failure: report.first_failure,
            nodes: report
                .nodes
                .into_iter()
                .map(|node| {
                    let (status, message) = match node.status {
                        visioncore::NodeStatus::Ok => ("ok", None),
                        visioncore::NodeStatus::Failed(message) => ("failed", Some(message)),
                        visioncore::NodeStatus::Skipped => ("skipped", None),
                        visioncore::NodeStatus::Disabled => ("disabled", None),
                    };
                    NodeAnswer {
                        path: node.path.iter().map(ToString::to_string).collect(),
                        name: node.name,
                        status,
                        message,
                        duration_ms: node.duration.as_secs_f64() * 1000.0,
                        cached: node.cached,
                        shown: node.shown,
                    }
                })
                .collect(),
        }
    }
}

async fn scan(State(app): State<Arc<App>>, headers: HeaderMap) -> Reply<ScanAnswer> {
    authorize(&app, &headers, Permission::ManualTrigger)?;
    let report = blocking(&app, |app| Ok(app.runtime.scan_now()?)).await?;
    Ok(Json(report.into()))
}

async fn tags(State(app): State<Arc<App>>, headers: HeaderMap) -> Reply<BTreeMap<String, Value>> {
    authorize(&app, &headers, Permission::ReadTags)?;
    Ok(Json(
        app.runtime
            .tags()
            .into_iter()
            .map(|(id, value)| (id.to_string(), value))
            .collect(),
    ))
}

async fn write_tag(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(value): Json<Value>,
) -> Reply<serde_json::Value> {
    let role = authorize(&app, &headers, Permission::WriteTags)?;
    let id: TagId = id
        .parse()
        .map_err(|_| bad(format!("'{id}' is not a tag id")))?;
    // The tag's own list of roles, when it has one.
    if let Some(path) = app.runtime.tag_names().get(&id) {
        let allowed = app.accounts.lock().may_write_tag(&role, path);
        if !allowed {
            return Err(ApiError(
                StatusCode::FORBIDDEN,
                format!("this role may not write the tag '{path}'"),
            ));
        }
    }
    // Asking for another program by name is going to another program: it needs the permission
    // to roll back, not only to write tags.
    if id == visioncore::system::PROGRAM_REQUEST {
        authorize(&app, &headers, Permission::Rollback)?;
    }
    blocking(&app, move |app| Ok(app.runtime.set_tag(id, value)?)).await?;
    Ok(Json(serde_json::json!({ "written": id.to_string() })))
}

/// Which files of a manifest the runtime lacks.
async fn plan(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(manifest): Json<Manifest>,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::Deploy)?;
    let missing: Vec<String> = app
        .runtime
        .store()
        .missing(&manifest)
        .iter()
        .map(ToString::to_string)
        .collect();
    Ok(Json(serde_json::json!({ "missing": missing })))
}

/// Stores one file, checking it against the hash it is uploaded under.
async fn upload(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(hash): Path<String>,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    authorize(&app, &headers, Permission::Deploy)?;
    let hash: Hash = hash.parse().map_err(bad)?;
    app.runtime.store().put_verified(hash, &body).map_err(bad)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct ActivateRequest {
    manifest: Manifest,
    /// Needed when the runtime is activated: the extra confirmation of the design.
    #[serde(default)]
    confirm: bool,
}

async fn activate(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(body): Json<ActivateRequest>,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::Deploy)?;
    if app.runtime.state() == RunState::Activated && !body.confirm {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "the runtime is activated: send confirm to deploy anyway".to_owned(),
        ));
    }
    let id = blocking(&app, move |app| {
        let id = app
            .runtime
            .store()
            .put_manifest(&body.manifest)
            .map_err(RuntimeError::from)?;
        let before = app.runtime.tag_names();
        app.runtime.activate_package(&id)?;
        Ok((id, follow_renames(app, &before)))
    })
    .await?;
    let (id, warnings) = id;
    Ok(Json(
        serde_json::json!({ "active": id.to_string(), "warnings": warnings }),
    ))
}

async fn packages(State(app): State<Arc<App>>, headers: HeaderMap) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ViewStatus)?;
    let store = app.runtime.store();
    let history: Vec<String> = store
        .history()
        .map_err(RuntimeError::from)?
        .iter()
        .map(ToString::to_string)
        .collect();
    Ok(Json(serde_json::json!({
        "active": store.active().map_err(RuntimeError::from)?.map(|id| id.to_string()),
        "history": history,
    })))
}

async fn rollback(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::Rollback)?;
    let id: Hash = id.parse().map_err(bad)?;
    blocking(&app, move |app| {
        app.runtime
            .store()
            .rollback(&id)
            .map_err(RuntimeError::from)?;
        let before = app.runtime.tag_names();
        app.runtime.activate_package(&id)?;
        // A rename that could not be followed is not worth undoing a rollback for.
        let _ = follow_renames(app, &before);
        Ok(())
    })
    .await?;
    Ok(Json(serde_json::json!({ "active": id.to_string() })))
}

/// After a program became active: a tag that has the same id as in the program before but
/// another path was renamed. The device mappings and the per-tag write permissions of the runtime
/// are keyed by path, so they follow the rename. The program is already active by now, so a
/// failure here is reported as a warning in the answer and does not undo the deploy.
fn follow_renames(
    app: &App,
    before: &std::collections::BTreeMap<visioncore::TagId, String>,
) -> Vec<String> {
    let after = app.runtime.tag_names();
    let renames: std::collections::BTreeMap<&String, &String> = after
        .iter()
        .filter_map(|(id, new)| {
            before
                .get(id)
                .filter(|old| *old != new)
                .map(|old| (old, new))
        })
        .collect();
    let mut warnings = Vec::new();
    if renames.is_empty() {
        return warnings;
    }
    let mut devices = app.runtime.devices_config();
    let mut changed = false;
    for mapping in devices
        .protocols
        .iter_mut()
        .flat_map(|protocol| protocol.mappings.iter_mut())
    {
        if let Some(new) = renames.get(&mapping.tag) {
            mapping.tag.clone_from(new);
            changed = true;
        }
    }
    if changed && let Err(error) = app.runtime.set_devices(devices) {
        warnings.push(format!("the device mappings were not renamed: {error}"));
    }
    let mut accounts = app.accounts.lock();
    // Built anew from the old keys, so two tags that swap names do not overwrite each other.
    let old = accounts.tag_write_roles();
    if old.keys().any(|path| renames.contains_key(path)) {
        let moved = old
            .into_iter()
            .map(|(path, allowed)| {
                (
                    renames.get(&path).map_or(path, |new| (*new).clone()),
                    allowed,
                )
            })
            .collect();
        if let Err(error) = accounts.set_tag_write_roles(moved) {
            warnings.push(format!("the tag permissions were not renamed: {error}"));
        }
    }
    warnings
}

/// Refuses an upgrade from a caller who may not make one, before its body is read.
async fn upgrade_gate(
    State(app): State<Arc<App>>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<Response, ApiError> {
    authorize(&app, request.headers(), Permission::UpdateRuntime)?;
    Ok(next.run(request).await)
}

/// Replaces the program file with the body. The sha-256 of the body must come in the header
/// `x-sha256`, the runtime must be deactivated, and the file must look like a program for this
/// system. The old file is kept whole when anything fails. The checksum only catches a damaged
/// transfer: whoever may upgrade (the `update_runtime` permission) can run any program as the
/// runtime's user.
async fn upgrade(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    body: Bytes,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::UpdateRuntime)?;
    let Some(target) = app.upgrade_target.lock().clone() else {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "this runtime does not accept upgrades over the network".to_owned(),
        ));
    };
    if app.runtime.state() == runtime::State::Activated {
        return Err(bad("deactivate the runtime before upgrading it"));
    }
    let sent = headers
        .get("x-sha256")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !sent.eq_ignore_ascii_case(&updater::verify::sha256_hex(&body)) {
        return Err(bad(
            "the checksum in x-sha256 is not the checksum of the file",
        ));
    }
    if cfg!(target_os = "linux") && !body.starts_with(b"\x7fELF") {
        return Err(bad("the file is not a program for this system"));
    }
    updater::install::replace_program(&target, &body).map_err(bad)?;
    app.upgraded.notify_one();
    Ok(Json(
        serde_json::json!({ "replaced": target.display().to_string() }),
    ))
}

#[derive(Deserialize)]
struct RoleRequest {
    name: String,
    permissions: BTreeSet<Permission>,
}

async fn define_role(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(body): Json<RoleRequest>,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageAccounts)?;
    app.accounts
        .lock()
        .define_role(&body.name, body.permissions)?;
    Ok(Json(serde_json::json!({ "role": body.name })))
}

#[derive(Deserialize)]
struct AccountRequest {
    name: String,
    password: String,
    role: String,
}

async fn add_account(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(body): Json<AccountRequest>,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageAccounts)?;
    blocking(&app, move |app| {
        app.accounts
            .lock()
            .add_account(&body.name, &body.password, &body.role)?;
        Ok(Json(serde_json::json!({ "created": body.name })))
    })
    .await
}

#[derive(Deserialize)]
struct TokenRequest {
    role: String,
}

async fn make_token(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(body): Json<TokenRequest>,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageAccounts)?;
    let token = app.accounts.lock().create_token(&body.role)?;
    Ok(Json(serde_json::json!({ "token": token })))
}

/// The last image as a PNG: the open image endpoint, so any HMI can show the camera.
async fn last_image(State(app): State<Arc<App>>, headers: HeaderMap) -> Result<Response, ApiError> {
    authorize(&app, &headers, Permission::ViewImages)?;
    let png = blocking(&app, |app| {
        let frame = app.runtime.last_frame().ok_or_else(|| {
            ApiError(
                StatusCode::NOT_FOUND,
                "no scan has made an image yet".to_owned(),
            )
        })?;
        let broken = |error: String| ApiError(StatusCode::INTERNAL_SERVER_ERROR, error);
        let image = frame.image().map_err(|error| broken(error.to_string()))?;
        let rgb = vision_toolkit::to_rgb8(image).map_err(|error| broken(error.to_string()))?;
        let mut bytes = Vec::new();
        image::ImageEncoder::write_image(
            image::codecs::png::PngEncoder::new(&mut bytes),
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|error| broken(error.to_string()))?;
        Ok((frame.scan, bytes))
    })
    .await?;
    Ok((
        [
            ("content-type", "image/png".to_owned()),
            ("x-scan", png.0.to_string()),
        ],
        png.1,
    )
        .into_response())
}

/// The overlay of the last scan, as data, to draw over the image.
async fn last_overlay(State(app): State<Arc<App>>, headers: HeaderMap) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ViewImages)?;
    let frame = app.runtime.last_frame().ok_or_else(|| {
        ApiError(
            StatusCode::NOT_FOUND,
            "no scan has made an image yet".to_owned(),
        )
    })?;
    Ok(Json(
        serde_json::json!({ "scan": frame.scan, "overlay": frame.overlay }),
    ))
}

/// The operator page: one file, served as it is. It signs in through the API and shows the last
/// image, the tags and the controls the signed-in role is allowed to use.
async fn page() -> impl IntoResponse {
    (
        [
            ("content-type", "text/html; charset=utf-8"),
            ("cache-control", "no-store"),
        ],
        include_str!("operator.html"),
    )
}

/// The tags with their names, for the operator page: `[{"id": ..., "name": ..., "value": ...}]`.
async fn tag_list(State(app): State<Arc<App>>, headers: HeaderMap) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ReadTags)?;
    let names = app.runtime.tag_names();
    let list: Vec<serde_json::Value> = app
        .runtime
        .tags()
        .into_iter()
        .map(|(id, value)| {
            serde_json::json!({
                "id": id.to_string(),
                "name": names.get(&id).cloned().unwrap_or_else(|| id.to_string()),
                "value": value,
            })
        })
        .collect();
    Ok(Json(serde_json::Value::Array(list)))
}

/// The devices the runtime is configured with, and how each one is doing.
async fn get_devices(State(app): State<Arc<App>>, headers: HeaderMap) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageDevices)?;
    let config = app.runtime.devices_config();
    let status = |status: driver_api::DeviceStatus| match status {
        driver_api::DeviceStatus::Connected => serde_json::json!({ "connected": true }),
        driver_api::DeviceStatus::Disconnected(reason) => {
            serde_json::json!({ "connected": false, "reason": reason })
        }
    };
    let cameras = app.runtime.camera_status();
    let (links, link_problems) = app.runtime.links();
    Ok(Json(serde_json::json!({
        "config": config,
        "camera_status": cameras
            .into_iter()
            .map(|(name, found)| (name, status(found)))
            .collect::<BTreeMap<_, _>>(),
        "link_status": links.into_iter().map(|(_, found)| status(found)).collect::<Vec<_>>(),
        "link_problems": link_problems,
    })))
}

/// Replaces the devices. They are saved on the runtime and the running program starts again with
/// them.
async fn put_devices(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(wanted): Json<devices::DevicesConfig>,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageDevices)?;
    blocking(&app, move |app| Ok(app.runtime.set_devices(wanted)?)).await?;
    Ok(Json(serde_json::json!({ "saved": true })))
}

/// The installed drivers with the schemas of their settings, so a studio can build the forms.
async fn drivers(State(app): State<Arc<App>>, headers: HeaderMap) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageDevices)?;
    let list: Vec<&driver_api::DriverDescriptor> = app.runtime.drivers().descriptors().collect();
    Ok(Json(serde_json::json!({ "drivers": list })))
}

/// The crash reports nobody has acknowledged, with their text.
async fn crashes(State(app): State<Arc<App>>, headers: HeaderMap) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ViewStatus)?;
    let reports: Vec<serde_json::Value> = app
        .runtime
        .crash_reports()
        .into_iter()
        .map(|path| {
            serde_json::json!({
                "name": path.file_name().map(|name| name.to_string_lossy().into_owned()),
                "text": runtime::crash::read(&path).unwrap_or_default(),
            })
        })
        .collect();
    Ok(Json(serde_json::json!({ "reports": reports })))
}

/// Marks the crash reports as read, so the boot state applies again at the next start. It takes
/// the same permission as activating the runtime.
async fn acknowledge_crashes(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::Activate)?;
    let count = blocking(&app, |app| {
        app.runtime
            .acknowledge_crashes()
            .map_err(|error| ApiError(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))
    })
    .await?;
    Ok(Json(serde_json::json!({ "acknowledged": count })))
}

/// Which roles may write which tags (by tag path).
async fn get_tag_permissions(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageAccounts)?;
    let roles = app.accounts.lock().tag_write_roles();
    Ok(Json(serde_json::json!({ "tags": roles })))
}

/// Replaces which roles may write which tags. A tag that is not listed is open to every role that
/// may write tags.
async fn put_tag_permissions(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(body): Json<BTreeMap<String, BTreeSet<String>>>,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageAccounts)?;
    app.accounts.lock().set_tag_write_roles(body)?;
    Ok(Json(serde_json::json!({ "saved": true })))
}

/// The accounts, the roles and what each role may do.
async fn list_accounts(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageAccounts)?;
    let accounts = app.accounts.lock();
    Ok(Json(serde_json::json!({
        "accounts": accounts.account_roles(),
        "roles": accounts.roles(),
    })))
}

async fn remove_account(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageAccounts)?;
    app.accounts.lock().remove_account(&name)?;
    // Whoever was signed in as that account is signed out.
    app.sessions
        .lock()
        .retain(|_, session| session.name != name);
    Ok(Json(serde_json::json!({ "removed": name })))
}

#[derive(Deserialize)]
struct NewPassword {
    password: String,
}

/// An administrator gives another account a new password. That account is signed out.
async fn reset_password(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Path(name): Path<String>,
    Json(body): Json<NewPassword>,
) -> Reply<serde_json::Value> {
    authorize(&app, &headers, Permission::ManageAccounts)?;
    blocking(&app, move |app| {
        app.accounts.lock().set_password(&name, &body.password)?;
        app.sessions
            .lock()
            .retain(|_, session| session.name != name);
        Ok(Json(serde_json::json!({ "changed": name })))
    })
    .await
}

#[derive(Deserialize)]
struct ChangePassword {
    current: String,
    new: String,
}

/// A signed-in user changes their own password: the current one must be right.
async fn change_password(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(body): Json<ChangePassword>,
) -> Reply<serde_json::Value> {
    // Any signed-in account may; the permission asked for is one every role could lack, so look
    // the session up directly.
    let token = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or_else(|| ApiError(StatusCode::UNAUTHORIZED, "sign in first".to_owned()))?
        .to_owned();
    let name = app
        .sessions
        .lock()
        .get(&hash_token(&token))
        .filter(|session| session.expires > Instant::now())
        .map(|session| session.name.clone())
        .ok_or_else(|| {
            ApiError(
                StatusCode::UNAUTHORIZED,
                "sign in with a name and password first (an access token has no password)"
                    .to_owned(),
            )
        })?;
    blocking(&app, move |app| {
        // Guessing the current password through a stolen session is slowed down like a login.
        let key = format!("user:{name}");
        let mut throttle = app.throttle.lock();
        if let Some(wait) = throttle.blocked_for(&key, Instant::now()) {
            return Err(ApiError(
                StatusCode::TOO_MANY_REQUESTS,
                format!(
                    "too many wrong passwords: try again in {} s",
                    wait.as_secs() + 1
                ),
            ));
        }
        let mut accounts = app.accounts.lock();
        if accounts.verify(&name, &body.current).is_none() {
            throttle.fail(&key, Instant::now());
            return Err(ApiError(
                StatusCode::UNAUTHORIZED,
                "the current password is wrong".to_owned(),
            ));
        }
        throttle.clear(&key);
        drop(throttle);
        accounts.set_password(&name, &body.new)?;
        drop(accounts);
        // Other sessions of this account end; this one stays.
        app.sessions
            .lock()
            .retain(|key, session| session.name != name || *key == hash_token(&token));
        Ok(Json(serde_json::json!({ "changed": name })))
    })
    .await
}
