//! The HTTP API end to end, without a socket: requests go straight to the router.

use std::collections::BTreeMap;
use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use devices::CameraConfig;
use driver_api::DriverRegistry;
use http_body_util::BodyExt;
use image::{GrayImage, Luma};
use package::{Manifest, PackageBuilder};
use runtime::{GpuChoice, Runtime, RuntimeConfig};
use serde_json::{Value as Json, json};
use service::{App, router};
use tool_api::{IntKind, ParamValue, Params, PortType, Registry, Value};
use tower::ServiceExt;
use vision_gpu::{BUNDLE_PATH, KernelBundle};
use visioncore::{Binding, DataType, Job, Node, NodeKind, Tag, TagId, ToolNode};

type TestResult = Result<(), Box<dyn Error>>;

struct Rig {
    app: Arc<App>,
    router: Router,
    folder: PathBuf,
}

fn rig(name: &str) -> Result<Rig, Box<dyn Error>> {
    let base = std::env::temp_dir().join(format!("service-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let folder = base.join("pictures");
    std::fs::create_dir_all(&folder)?;
    let mut picture = GrayImage::from_pixel(40, 30, Luma([20]));
    for dy in 0..6 {
        for dx in 0..6 {
            picture.put_pixel(5 + dx, 5 + dy, Luma([220]));
        }
    }
    picture.save(folder.join("a.png"))?;
    let mut drivers = DriverRegistry::new();
    drivers.register(driver_file_camera::driver())?;
    let mut tools = Registry::new();
    for tool in [
        tool_acquire::tool(),
        tool_threshold::tool(),
        tool_blob::tool(),
    ] {
        tools.register(tool)?;
    }
    let mut config = RuntimeConfig::new(base.join("data"));
    config.gpu = GpuChoice::Software;
    config.cameras = BTreeMap::from([(
        "cam".to_owned(),
        CameraConfig {
            driver: driver_file_camera::ID.to_owned(),
            version: 1,
            config: Params::new().with(
                "path",
                ParamValue::Text(folder.to_string_lossy().into_owned()),
            ),
        },
    )]);
    let runtime = Runtime::open(config, tools, &drivers)?;
    let app = App::new(runtime, &base.join("data"))?;
    Ok(Rig {
        router: router(Arc::clone(&app)),
        app,
        folder: base,
    })
}

/// Sends a request and returns the status and the JSON body.
async fn call(
    rig: &Rig,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Json>,
) -> Result<(StatusCode, Json), Box<dyn Error>> {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let body = match body {
        Some(json) => {
            request = request.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&json)?)
        }
        None => Body::empty(),
    };
    let response = rig.router.clone().oneshot(request.body(body)?).await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    let json = if bytes.is_empty() {
        Json::Null
    } else {
        serde_json::from_slice(&bytes)?
    };
    Ok((status, json))
}

async fn upload(
    rig: &Rig,
    token: &str,
    hash: &str,
    bytes: Vec<u8>,
) -> Result<StatusCode, Box<dyn Error>> {
    let request = Request::builder()
        .method("PUT")
        .uri(format!("/api/objects/{hash}"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(bytes))?;
    Ok(rig.router.clone().oneshot(request).await?.status())
}

fn program() -> (Job, TagId) {
    let mut job = Job::new("count squares");
    let tag = Tag {
        id: TagId::new(),
        name: "Squares".to_owned(),
        folder: None,
        data_type: DataType::Scalar(PortType::Integer(IntKind::DInt)),
        retentive: false,
        initial: None,
        comment: String::new(),
    };
    let tag_id = tag.id;
    job.tags.tags.insert(tag.id, tag);
    let node = |name: &str,
                tool: &str,
                inputs: Vec<(&str, Binding<Value>)>,
                params: Vec<(&str, ParamValue)>| {
        let mut found = ToolNode {
            tool: tool.to_owned(),
            version: 1,
            ..ToolNode::default()
        };
        for (port, binding) in inputs {
            found.inputs.insert(port.to_owned(), binding);
        }
        for (param, value) in params {
            found
                .params
                .insert(param.to_owned(), Binding::Literal(value));
        }
        Node::new(name, NodeKind::Tool(found))
    };
    let grab = node(
        "grab",
        tool_acquire::ID,
        vec![],
        vec![("device", ParamValue::Text("cam".to_owned()))],
    );
    let wire = |from: &Node| Binding::Wire {
        node: from.id,
        output: "image".to_owned(),
    };
    let binarize = node(
        "binarize",
        tool_threshold::ID,
        vec![("image", wire(&grab))],
        vec![],
    );
    let mut count = node(
        "count",
        tool_blob::ID,
        vec![("image", wire(&binarize))],
        vec![],
    );
    count.writes.insert("count".to_owned(), tag_id);
    for node in [grab, binarize, count] {
        job.graph.add(node);
    }
    (job, tag_id)
}

/// A manifest and the files it names, by hash.
type Built = (Manifest, BTreeMap<package::Hash, Vec<u8>>);

fn package(job: &Job) -> Result<Built, Box<dyn Error>> {
    let mut builder = PackageBuilder::new();
    builder.add_job(job)?;
    builder.add_file(BUNDLE_PATH, KernelBundle::compile()?.to_bytes()?)?;
    Ok(builder.build())
}

#[tokio::test]
async fn everything_is_denied_until_the_first_account_and_roles_decide_what_each_may_do()
-> TestResult {
    let rig = rig("accounts")?;
    let (status, _) = call(&rig, "GET", "/api/status", None, None).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let first = json!({ "name": "admin", "password": "correct horse" });
    assert_eq!(
        call(&rig, "POST", "/api/setup", None, Some(first.clone()))
            .await?
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&rig, "POST", "/api/setup", None, Some(first)).await?.0,
        StatusCode::CONFLICT
    );
    // A short password is refused when making accounts.
    let (status, _) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "admin", "password": "wrong password" })),
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "nobody", "password": "wrong password" })),
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (_, login) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "admin", "password": "correct horse" })),
    )
    .await?;
    let admin = login["token"].as_str().ok_or("token")?.to_owned();
    // A role with no permissions at all can do nothing; the user ticks what each role may do.
    let (status, _) = call(
        &rig,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({ "name": "operator", "permissions": ["view_status", "manual_trigger"] })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &rig,
        "POST",
        "/api/accounts",
        Some(&admin),
        Some(json!({ "name": "olga", "password": "short", "role": "operator" })),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &rig,
        "POST",
        "/api/accounts",
        Some(&admin),
        Some(json!({ "name": "olga", "password": "long enough password", "role": "operator" })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let (_, login) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "olga", "password": "long enough password" })),
    )
    .await?;
    let operator = login["token"].as_str().ok_or("token")?.to_owned();
    assert_eq!(
        call(&rig, "GET", "/api/status", Some(&operator), None)
            .await?
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&rig, "GET", "/api/tags", Some(&operator), None)
            .await?
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &rig,
            "POST",
            "/api/state",
            Some(&operator),
            Some(json!({ "state": "activated" }))
        )
        .await?
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &rig,
            "POST",
            "/api/roles",
            Some(&operator),
            Some(json!({ "name": "x", "permissions": [] }))
        )
        .await?
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(&rig, "GET", "/api/status", Some("not a token"), None)
            .await?
            .0,
        StatusCode::UNAUTHORIZED
    );
    // The administrator role cannot be redefined.
    assert_eq!(
        call(
            &rig,
            "POST",
            "/api/roles",
            Some(&admin),
            Some(json!({ "name": "administrator", "permissions": [] }))
        )
        .await?
        .0,
        StatusCode::BAD_REQUEST
    );
    // An access token for a tool gets a role like any account.
    let (status, made) = call(
        &rig,
        "POST",
        "/api/tokens",
        Some(&admin),
        Some(json!({ "role": "operator" })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let token = made["token"].as_str().ok_or("token")?;
    assert_eq!(
        call(&rig, "GET", "/api/status", Some(token), None).await?.0,
        StatusCode::OK
    );
    // Accounts survive a restart: the file is read again, and the token only as a hash.
    let reopened = service::Accounts::open(&rig.folder.join("data").join("accounts.json"))?;
    assert!(!reopened.is_empty());
    assert_eq!(reopened.token_role(token).as_deref(), Some("operator"));
    assert!(
        !std::fs::read_to_string(rig.folder.join("data").join("accounts.json"))?.contains(token)
    );
    Ok(())
}

#[tokio::test]
async fn deploy_uploads_only_what_is_missing_then_runs_and_rolls_back() -> TestResult {
    let rig = rig("deploy")?;
    call(
        &rig,
        "POST",
        "/api/setup",
        None,
        Some(json!({ "name": "admin", "password": "correct horse" })),
    )
    .await?;
    let (_, login) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "admin", "password": "correct horse" })),
    )
    .await?;
    let admin = login["token"].as_str().ok_or("token")?.to_owned();
    let (job, tag) = program();
    let (manifest, objects) = package(&job)?;
    let manifest_json = serde_json::to_value(&manifest)?;
    // The runtime names every file it lacks.
    let (status, plan) = call(
        &rig,
        "POST",
        "/api/deploy/plan",
        Some(&admin),
        Some(manifest_json.clone()),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        plan["missing"].as_array().ok_or("missing")?.len(),
        objects.len()
    );
    // A file under the wrong hash is refused.
    let (some_hash, _) = objects.iter().next().ok_or("objects")?;
    assert_eq!(
        upload(
            &rig,
            &admin,
            &some_hash.to_string(),
            b"not that file".to_vec()
        )
        .await?,
        StatusCode::BAD_REQUEST
    );
    for (hash, bytes) in &objects {
        assert_eq!(
            upload(&rig, &admin, &hash.to_string(), bytes.clone()).await?,
            StatusCode::NO_CONTENT
        );
    }
    let (_, plan) = call(
        &rig,
        "POST",
        "/api/deploy/plan",
        Some(&admin),
        Some(manifest_json.clone()),
    )
    .await?;
    assert!(plan["missing"].as_array().ok_or("missing")?.is_empty());
    let (status, answer) = call(
        &rig,
        "POST",
        "/api/deploy/activate",
        Some(&admin),
        Some(json!({ "manifest": manifest_json })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (_, state) = call(&rig, "GET", "/api/status", Some(&admin), None).await?;
    assert_eq!(state["program"], answer["active"]);
    assert_eq!(state["kernels_prepared"], json!(true));
    assert_eq!(state["state"], json!("deactivated"));
    // A manual scan runs the program and writes the tag.
    let (status, scanned) = call(&rig, "POST", "/api/scan", Some(&admin), None).await?;
    assert_eq!(status, StatusCode::OK, "{scanned}");
    assert_eq!(scanned["failed_nodes"], json!(0));
    let (_, tags) = call(&rig, "GET", "/api/tags", Some(&admin), None).await?;
    assert_eq!(
        tags[tag.to_string()],
        serde_json::to_value(Value::integer(IntKind::DInt, 1)?)?
    );
    // The open image endpoint gives the last image as a PNG, and the overlay as data.
    let request = Request::builder()
        .uri("/api/image/last")
        .header("authorization", format!("Bearer {admin}"))
        .body(Body::empty())?;
    let response = rig.router.clone().oneshot(request).await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "image/png");
    let bytes = response.into_body().collect().await?.to_bytes();
    assert_eq!(&bytes[..4], &[0x89, b'P', b'N', b'G']);
    let decoded = image::load_from_memory(&bytes)?;
    assert_eq!((decoded.width(), decoded.height()), (40, 30));
    let (status, overlay) = call(&rig, "GET", "/api/overlay/last", Some(&admin), None).await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !overlay["overlay"].as_array().ok_or("overlay")?.is_empty(),
        "{overlay}"
    );
    // The operator page is served to anyone, and its tag list has names.
    let request = Request::builder().uri("/").body(Body::empty())?;
    let response = rig.router.clone().oneshot(request).await?;
    assert_eq!(response.status(), StatusCode::OK);
    let page = String::from_utf8(response.into_body().collect().await?.to_bytes().to_vec())?;
    assert!(page.contains("VisionCraft runtime") && page.contains("/api/tag-list"));
    let (status, list) = call(&rig, "GET", "/api/tag-list", Some(&admin), None).await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        list.as_array()
            .ok_or("list")?
            .iter()
            .any(|tag| tag["name"] == "Squares"),
        "{list}"
    );
    // Writing a tag checks its type.
    let uri = format!("/api/tags/{tag}");
    let (status, _) = call(
        &rig,
        "PUT",
        &uri,
        Some(&admin),
        Some(serde_json::to_value(Value::Bool(true))?),
    )
    .await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = call(
        &rig,
        "PUT",
        &uri,
        Some(&admin),
        Some(serde_json::to_value(Value::integer(IntKind::DInt, 9)?)?),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    // Deploying to an activated runtime needs the extra confirmation.
    assert_eq!(
        call(
            &rig,
            "POST",
            "/api/state",
            Some(&admin),
            Some(json!({ "state": "activated" }))
        )
        .await?
        .0,
        StatusCode::OK
    );
    let (other_job, _) = program();
    let (other, other_objects) = package(&other_job)?;
    for (hash, bytes) in &other_objects {
        upload(&rig, &admin, &hash.to_string(), bytes.clone()).await?;
    }
    let body = json!({ "manifest": serde_json::to_value(&other)? });
    assert_eq!(
        call(
            &rig,
            "POST",
            "/api/deploy/activate",
            Some(&admin),
            Some(body)
        )
        .await?
        .0,
        StatusCode::CONFLICT
    );
    let body = json!({ "manifest": serde_json::to_value(&other)?, "confirm": true });
    let (status, second) = call(
        &rig,
        "POST",
        "/api/deploy/activate",
        Some(&admin),
        Some(body),
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_ne!(second["active"], answer["active"]);
    // Roll back to the first package, by hand.
    let first = answer["active"].as_str().ok_or("active")?;
    let (status, _) = call(
        &rig,
        "POST",
        &format!("/api/packages/{first}/rollback"),
        Some(&admin),
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let (_, listing) = call(&rig, "GET", "/api/packages", Some(&admin), None).await?;
    assert_eq!(listing["active"], answer["active"]);
    assert_eq!(listing["history"].as_array().ok_or("history")?.len(), 2);
    drop(rig.app);
    let _ = std::fs::remove_dir_all(&rig.folder);
    Ok(())
}

#[tokio::test]
async fn too_many_wrong_passwords_block_the_account_for_a_while_even_for_the_right_one()
-> TestResult {
    let rig = rig("throttle")?;
    let first = json!({ "name": "admin", "password": "correct horse" });
    call(&rig, "POST", "/api/setup", None, Some(first.clone())).await?;
    let wrong = json!({ "name": "admin", "password": "not it at all" });
    // Five wrong passwords are answered as wrong; the sixth is still checked, and then it blocks.
    for _ in 0..6 {
        let (status, _) = call(&rig, "POST", "/api/login", None, Some(wrong.clone())).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    // Now even the right password waits, and the answer says so.
    let (status, body) = call(&rig, "POST", "/api/login", None, Some(first)).await?;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert!(body["error"].as_str().ok_or("error")?.contains("try again"));
    // Another account is not affected by the block.
    let other = json!({ "name": "someone else", "password": "whatever" });
    let (status, _) = call(&rig, "POST", "/api/login", None, Some(other)).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // The block is short at first: after it ends the right password signs in again.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let (status, _) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "admin", "password": "correct horse" })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let _ = std::fs::remove_dir_all(&rig.folder);
    Ok(())
}

#[tokio::test]
async fn crash_reports_are_listed_and_acknowledged_with_the_activate_permission() -> TestResult {
    let rig = rig("crashes")?;
    let first = json!({ "name": "admin", "password": "correct horse" });
    call(&rig, "POST", "/api/setup", None, Some(first.clone())).await?;
    let (_, login) = call(&rig, "POST", "/api/login", None, Some(first)).await?;
    let admin = login["token"].as_str().ok_or("token")?.to_owned();
    let (_, none) = call(&rig, "GET", "/api/crashes", Some(&admin), None).await?;
    assert_eq!(none["reports"].as_array().map(Vec::len), Some(0));
    runtime::crash::write_report(
        &rig.folder.join("data"),
        &runtime::crash::CrashInfo {
            version: "test".to_owned(),
            when: 7,
            thread: "scan".to_owned(),
            message: "boom".to_owned(),
            location: "here:1".to_owned(),
            context: "scan 1".to_owned(),
            backtrace: String::new(),
        },
    )?;
    let (_, listed) = call(&rig, "GET", "/api/crashes", Some(&admin), None).await?;
    assert_eq!(listed["reports"][0]["name"], "crash-7.txt");
    assert!(
        listed["reports"][0]["text"]
            .as_str()
            .ok_or("text")?
            .contains("boom")
    );
    // A role without Activate may read but not acknowledge.
    call(
        &rig,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({ "name": "viewer", "permissions": ["view_status"] })),
    )
    .await?;
    call(
        &rig,
        "POST",
        "/api/accounts",
        Some(&admin),
        Some(json!({ "name": "eve", "password": "long enough pass", "role": "viewer" })),
    )
    .await?;
    let (_, login) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "eve", "password": "long enough pass" })),
    )
    .await?;
    let viewer = login["token"].as_str().ok_or("token")?.to_owned();
    assert_eq!(
        call(&rig, "GET", "/api/crashes", Some(&viewer), None)
            .await?
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &rig,
            "POST",
            "/api/crashes/acknowledge",
            Some(&viewer),
            None
        )
        .await?
        .0,
        StatusCode::FORBIDDEN
    );
    let (status, done) = call(&rig, "POST", "/api/crashes/acknowledge", Some(&admin), None).await?;
    assert_eq!((status, &done["acknowledged"]), (StatusCode::OK, &json!(1)));
    let (_, after) = call(&rig, "GET", "/api/crashes", Some(&admin), None).await?;
    assert_eq!(after["reports"].as_array().map(Vec::len), Some(0));
    let _ = std::fs::remove_dir_all(&rig.folder);
    Ok(())
}

#[tokio::test]
async fn another_program_needs_the_rollback_permission_not_only_tag_writes() -> TestResult {
    let rig = rig("request")?;
    let first = json!({ "name": "admin", "password": "correct horse" });
    call(&rig, "POST", "/api/setup", None, Some(first.clone())).await?;
    let (_, login) = call(&rig, "POST", "/api/login", None, Some(first)).await?;
    let admin = login["token"].as_str().ok_or("token")?.to_owned();
    call(
        &rig,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({ "name": "writer", "permissions": ["write_tags"] })),
    )
    .await?;
    call(
        &rig,
        "POST",
        "/api/accounts",
        Some(&admin),
        Some(json!({ "name": "plc", "password": "long enough pass", "role": "writer" })),
    )
    .await?;
    let (_, login) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "plc", "password": "long enough pass" })),
    )
    .await?;
    let writer = login["token"].as_str().ok_or("token")?.to_owned();
    let request = visioncore::system::PROGRAM_REQUEST.to_string();
    let (status, _) = call(
        &rig,
        "PUT",
        &format!("/api/tags/{request}"),
        Some(&writer),
        Some(json!({ "Text": "anything" })),
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let _ = std::fs::remove_dir_all(&rig.folder);
    Ok(())
}

#[tokio::test]
async fn a_tag_can_be_limited_to_some_roles_and_the_others_are_refused() -> TestResult {
    let rig = rig("tagroles")?;
    let first = json!({ "name": "admin", "password": "correct horse" });
    call(&rig, "POST", "/api/setup", None, Some(first.clone())).await?;
    let (_, login) = call(&rig, "POST", "/api/login", None, Some(first)).await?;
    let admin = login["token"].as_str().ok_or("token")?.to_owned();
    let (job, tag) = program();
    let (manifest, objects) = package(&job)?;
    let id = rig.app.runtime().store().add_package(&manifest, &objects)?;
    rig.app.runtime().activate_package(&id)?;
    for role in ["operator", "plc"] {
        call(
            &rig,
            "POST",
            "/api/roles",
            Some(&admin),
            Some(json!({ "name": role, "permissions": ["write_tags", "read_tags"] })),
        )
        .await?;
        call(
            &rig,
            "POST",
            "/api/accounts",
            Some(&admin),
            Some(json!({ "name": role, "password": "long enough pass", "role": role })),
        )
        .await?;
    }
    let sign_in = |name: &'static str| {
        let rig = &rig;
        async move {
            let (_, login) = call(
                rig,
                "POST",
                "/api/login",
                None,
                Some(json!({ "name": name, "password": "long enough pass" })),
            )
            .await?;
            Ok::<String, Box<dyn Error>>(login["token"].as_str().ok_or("token")?.to_owned())
        }
    };
    let (operator, plc) = (sign_in("operator").await?, sign_in("plc").await?);
    let uri = format!("/api/tags/{tag}");
    let value = serde_json::to_value(Value::integer(IntKind::DInt, 5)?)?;
    // Until the tag has a list, every role that may write tags may write it.
    assert_eq!(
        call(&rig, "PUT", &uri, Some(&operator), Some(value.clone()))
            .await?
            .0,
        StatusCode::OK
    );
    // Limit it to the PLC. A role that does not exist cannot be named.
    let (status, _) = call(
        &rig,
        "PUT",
        "/api/tag-permissions",
        Some(&admin),
        Some(json!({ "Squares": ["ghost"] })),
    )
    .await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = call(
        &rig,
        "PUT",
        "/api/tag-permissions",
        Some(&admin),
        Some(json!({ "Squares": ["plc"] })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let (status, refused) = call(&rig, "PUT", &uri, Some(&operator), Some(value.clone())).await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        refused["error"]
            .as_str()
            .ok_or("error")?
            .contains("'Squares'")
    );
    assert_eq!(
        call(&rig, "PUT", &uri, Some(&plc), Some(value.clone()))
            .await?
            .0,
        StatusCode::OK
    );
    // The administrator always may, and the list is readable by whoever manages accounts.
    assert_eq!(
        call(&rig, "PUT", &uri, Some(&admin), Some(value)).await?.0,
        StatusCode::OK
    );
    let (_, listed) = call(&rig, "GET", "/api/tag-permissions", Some(&admin), None).await?;
    assert_eq!(listed["tags"]["Squares"], json!(["plc"]));
    assert_eq!(
        call(&rig, "GET", "/api/tag-permissions", Some(&operator), None)
            .await?
            .0,
        StatusCode::FORBIDDEN
    );
    let _ = std::fs::remove_dir_all(&rig.folder);
    Ok(())
}

#[tokio::test]
async fn accounts_are_listed_reset_changed_and_removed_without_locking_everyone_out() -> TestResult
{
    let rig = rig("accounts2")?;
    let first = json!({ "name": "admin", "password": "correct horse" });
    call(&rig, "POST", "/api/setup", None, Some(first.clone())).await?;
    let (_, login) = call(&rig, "POST", "/api/login", None, Some(first)).await?;
    let admin = login["token"].as_str().ok_or("token")?.to_owned();
    call(
        &rig,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({ "name": "operator", "permissions": ["view_status"] })),
    )
    .await?;
    call(
        &rig,
        "POST",
        "/api/accounts",
        Some(&admin),
        Some(json!({ "name": "olga", "password": "first password", "role": "operator" })),
    )
    .await?;
    let (_, listed) = call(&rig, "GET", "/api/accounts", Some(&admin), None).await?;
    assert_eq!(listed["accounts"]["olga"], "operator");
    assert_eq!(listed["accounts"]["admin"], "administrator");
    assert!(
        listed["roles"]["operator"]
            .as_array()
            .ok_or("roles")?
            .contains(&json!("view_status"))
    );
    let login = |name: &'static str, password: &'static str| {
        let rig = &rig;
        async move {
            let (status, body) = call(
                rig,
                "POST",
                "/api/login",
                None,
                Some(json!({ "name": name, "password": password })),
            )
            .await?;
            Ok::<(StatusCode, String), Box<dyn Error>>((
                status,
                body["token"].as_str().unwrap_or_default().to_owned(),
            ))
        }
    };
    let (_, olga) = login("olga", "first password").await?;
    // Olga changes her own password: the current one must be right.
    let (status, _) = call(
        &rig,
        "POST",
        "/api/password",
        Some(&olga),
        Some(json!({ "current": "wrong one here", "new": "second password" })),
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &rig,
        "POST",
        "/api/password",
        Some(&olga),
        Some(json!({ "current": "first password", "new": "short" })),
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "a short new password is refused"
    );
    let (status, _) = call(
        &rig,
        "POST",
        "/api/password",
        Some(&olga),
        Some(json!({ "current": "first password", "new": "second password" })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        login("olga", "first password").await?.0,
        StatusCode::UNAUTHORIZED
    );
    let (status, olga) = login("olga", "second password").await?;
    assert_eq!(status, StatusCode::OK);
    // An administrator resets it; the old session ends.
    let (status, _) = call(
        &rig,
        "PUT",
        "/api/accounts/olga/password",
        Some(&admin),
        Some(json!({ "password": "reset by admin" })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        call(&rig, "GET", "/api/status", Some(&olga), None).await?.0,
        StatusCode::UNAUTHORIZED,
        "signed out"
    );
    assert_eq!(login("olga", "reset by admin").await?.0, StatusCode::OK);
    // An operator may not manage accounts; the last administrator cannot be removed.
    let (_, olga) = login("olga", "reset by admin").await?;
    assert_eq!(
        call(&rig, "GET", "/api/accounts", Some(&olga), None)
            .await?
            .0,
        StatusCode::FORBIDDEN
    );
    let (status, refused) = call(&rig, "DELETE", "/api/accounts/admin", Some(&admin), None).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        refused["error"]
            .as_str()
            .ok_or("error")?
            .contains("last administrator")
    );
    assert_eq!(
        call(&rig, "DELETE", "/api/accounts/olga", Some(&admin), None)
            .await?
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&rig, "GET", "/api/status", Some(&olga), None).await?.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        login("olga", "reset by admin").await?.0,
        StatusCode::UNAUTHORIZED
    );
    let _ = std::fs::remove_dir_all(&rig.folder);
    Ok(())
}

/// Reads the next text message of a live socket as JSON.
async fn next_live<S>(socket: &mut S) -> Result<Json, Box<dyn Error>>
where
    S: futures_util::Stream<
            Item = Result<
                tokio_tungstenite::tungstenite::Message,
                tokio_tungstenite::tungstenite::Error,
            >,
        > + Unpin,
{
    use futures_util::StreamExt;
    let message = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
        .await?
        .ok_or("the socket closed")??;
    Ok(serde_json::from_str(message.to_text()?)?)
}

#[tokio::test]
async fn the_live_socket_tells_a_signed_in_page_when_a_scan_ran_and_refuses_a_wrong_token()
-> TestResult {
    use futures_util::SinkExt;
    use tokio_tungstenite::tungstenite::Message;
    let rig = rig("live")?;
    let first = json!({ "name": "admin", "password": "correct horse" });
    call(&rig, "POST", "/api/setup", None, Some(first.clone())).await?;
    let (_, login) = call(&rig, "POST", "/api/login", None, Some(first)).await?;
    let admin = login["token"].as_str().ok_or("token")?.to_owned();
    // Deploy the program so that a scan makes an image.
    let (job, _) = program();
    let (manifest, objects) = package(&job)?;
    let manifest_json = serde_json::to_value(&manifest)?;
    for (hash, bytes) in &objects {
        upload(&rig, &admin, &hash.to_string(), bytes.clone()).await?;
    }
    let (status, _) = call(
        &rig,
        "POST",
        "/api/deploy/activate",
        Some(&admin),
        Some(json!({ "manifest": manifest_json })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let app = rig.router.clone();
    tokio::spawn(async move {
        let _ = axum::serve(
            listener,
            app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await;
    });
    let url = format!("ws://{address}/api/live");

    // A page with a wrong token is told why and the socket closes.
    let (mut socket, _) = tokio_tungstenite::connect_async(&url).await?;
    socket
        .send(Message::Text(json!({ "token": "nope" }).to_string().into()))
        .await?;
    let refusal = next_live(&mut socket).await?;
    assert!(refusal["error"].is_string(), "{refusal}");

    // A page with the right token gets the state at once.
    let (mut socket, _) = tokio_tungstenite::connect_async(&url).await?;
    socket
        .send(Message::Text(json!({ "token": admin }).to_string().into()))
        .await?;
    let first = next_live(&mut socket).await?;
    assert_eq!(first["state"], "deactivated");
    assert_eq!(first["scan"], Json::Null);

    // The state at connection already names the program; no scan yet.
    assert!(first["program"].is_string());
    // A scan is pushed: the number of the scan and the new tag values.
    let (status, _) = call(&rig, "POST", "/api/scan", Some(&admin), None).await?;
    assert_eq!(status, StatusCode::OK);
    let pushed = next_live(&mut socket).await?;
    assert_eq!(pushed["scan"], json!(1), "{pushed}");
    assert!(
        pushed["tags"]
            .as_object()
            .is_some_and(|tags| !tags.is_empty())
    );
    let _ = std::fs::remove_dir_all(&rig.folder);
    Ok(())
}

async fn upgrade_call(
    rig: &Rig,
    token: &str,
    program: Vec<u8>,
    sum: &str,
) -> Result<StatusCode, Box<dyn Error>> {
    let request = Request::builder()
        .method("POST")
        .uri("/api/upgrade")
        .header("authorization", format!("Bearer {token}"))
        .header("x-sha256", sum)
        .body(Body::from(program))?;
    Ok(rig.router.clone().oneshot(request).await?.status())
}

#[tokio::test]
async fn a_new_runtime_program_replaces_the_file_only_when_it_is_allowed_and_checked() -> TestResult
{
    use sha2::Digest;
    let rig = rig("upgrade")?;
    call(
        &rig,
        "POST",
        "/api/setup",
        None,
        Some(json!({ "name": "admin", "password": "correct horse" })),
    )
    .await?;
    let (_, login) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "admin", "password": "correct horse" })),
    )
    .await?;
    let admin = login["token"].as_str().ok_or("token")?.to_owned();
    let new: Vec<u8> = b"\x7fELF new program".to_vec();
    let sum: String = sha2::Sha256::digest(&new)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    // Refused until the runtime says which file may be replaced.
    assert_eq!(
        upgrade_call(&rig, &admin, new.clone(), &sum).await?,
        StatusCode::FORBIDDEN
    );
    let target = rig.folder.join("visioncraft-runtime");
    std::fs::write(&target, b"old program")?;
    rig.app.allow_upgrade(&target);
    // A wrong checksum and a file that is not a program change nothing.
    assert_eq!(
        upgrade_call(&rig, &admin, new.clone(), "00").await?,
        StatusCode::BAD_REQUEST
    );
    let text = b"not a program".to_vec();
    let text_sum: String = sha2::Sha256::digest(&text)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        upgrade_call(&rig, &admin, text, &text_sum).await?,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(std::fs::read(&target)?, b"old program");
    // An activated runtime must be deactivated first.
    let (status, _) = call(
        &rig,
        "POST",
        "/api/state",
        Some(&admin),
        Some(json!({ "state": "activated" })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        upgrade_call(&rig, &admin, new.clone(), &sum).await?,
        StatusCode::BAD_REQUEST
    );
    call(
        &rig,
        "POST",
        "/api/state",
        Some(&admin),
        Some(json!({ "state": "deactivated" })),
    )
    .await?;
    // Then it works, and the runtime is told to stop.
    assert_eq!(
        upgrade_call(&rig, &admin, new.clone(), &sum).await?,
        StatusCode::OK
    );
    assert_eq!(std::fs::read(&target)?, new);
    tokio::time::timeout(std::time::Duration::from_secs(1), rig.app.upgraded()).await?;
    Ok(())
}

/// Deploys `job` the way the studio does: plan, upload what is missing, activate.
async fn deploy_job(rig: &Rig, admin: &str, job: &Job) -> TestResult {
    let (manifest, objects) = package(job)?;
    let manifest_json = serde_json::to_value(&manifest)?;
    let (_, plan) = call(
        rig,
        "POST",
        "/api/deploy/plan",
        Some(admin),
        Some(manifest_json.clone()),
    )
    .await?;
    for hash in plan["missing"].as_array().ok_or("missing")? {
        let hash = hash.as_str().ok_or("hash")?;
        let bytes = objects.get(&hash.parse()?).ok_or("object")?.clone();
        assert_eq!(
            upload(rig, admin, hash, bytes).await?,
            StatusCode::NO_CONTENT
        );
    }
    let (status, answer) = call(
        rig,
        "POST",
        "/api/deploy/activate",
        Some(admin),
        Some(json!({ "manifest": manifest_json })),
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{answer}");
    Ok(())
}

#[tokio::test]
async fn a_renamed_tag_keeps_its_write_permissions_and_device_mappings() -> TestResult {
    let rig = rig("rename")?;
    call(
        &rig,
        "POST",
        "/api/setup",
        None,
        Some(json!({ "name": "admin", "password": "correct horse" })),
    )
    .await?;
    let (_, login) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "admin", "password": "correct horse" })),
    )
    .await?;
    let admin = login["token"].as_str().ok_or("token")?.to_owned();
    call(
        &rig,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({ "name": "plc", "permissions": ["write_tags"] })),
    )
    .await?;
    let (mut job, tag) = program();
    deploy_job(&rig, &admin, &job).await?;
    call(
        &rig,
        "PUT",
        "/api/tag-permissions",
        Some(&admin),
        Some(json!({ "Squares": ["plc"] })),
    )
    .await?;
    let mut devices = rig.app.runtime().devices_config();
    devices.protocols.push(devices::ProtocolConfig {
        driver: "ghost".to_owned(),
        version: 1,
        config: Params::new(),
        mappings: vec![driver_api::Mapping {
            tag: "Squares".to_owned(),
            address: Params::new(),
            writable: false,
        }],
    });
    rig.app.runtime().set_devices(devices)?;
    // The program is deployed again with the same tag under another name.
    job.tags.tags.get_mut(&tag).ok_or("tag")?.name = "Count".to_owned();
    deploy_job(&rig, &admin, &job).await?;
    let (_, listed) = call(&rig, "GET", "/api/tag-permissions", Some(&admin), None).await?;
    assert_eq!(listed["tags"], json!({ "Count": ["plc"] }));
    let mapped: Vec<String> = rig
        .app
        .runtime()
        .devices_config()
        .protocols
        .iter()
        .flat_map(|p| p.mappings.iter().map(|m| m.tag.clone()))
        .collect();
    assert_eq!(mapped, ["Count"]);
    Ok(())
}

#[tokio::test]
async fn two_tags_that_swap_names_swap_their_permissions_and_an_upgrade_needs_a_login() -> TestResult
{
    let rig = rig("swap")?;
    // Nobody is signed in: refused before the body is looked at.
    let refused = upgrade_call(&rig, "no-such-token", vec![0; 1024], "00").await?;
    assert_eq!(refused, StatusCode::UNAUTHORIZED);
    call(
        &rig,
        "POST",
        "/api/setup",
        None,
        Some(json!({ "name": "admin", "password": "correct horse" })),
    )
    .await?;
    let (_, login) = call(
        &rig,
        "POST",
        "/api/login",
        None,
        Some(json!({ "name": "admin", "password": "correct horse" })),
    )
    .await?;
    let admin = login["token"].as_str().ok_or("token")?.to_owned();
    call(
        &rig,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({ "name": "plc", "permissions": ["write_tags"] })),
    )
    .await?;
    call(
        &rig,
        "POST",
        "/api/roles",
        Some(&admin),
        Some(json!({ "name": "eye", "permissions": ["write_tags"] })),
    )
    .await?;
    let (mut job, first) = program();
    let second = Tag {
        id: TagId::new(),
        name: "Other".to_owned(),
        folder: None,
        data_type: DataType::Scalar(PortType::Integer(IntKind::DInt)),
        retentive: false,
        initial: None,
        comment: String::new(),
    };
    let second_id = second.id;
    job.tags.tags.insert(second.id, second);
    deploy_job(&rig, &admin, &job).await?;
    call(
        &rig,
        "PUT",
        "/api/tag-permissions",
        Some(&admin),
        Some(json!({ "Squares": ["plc"], "Other": ["eye"] })),
    )
    .await?;
    job.tags.tags.get_mut(&first).ok_or("tag")?.name = "Other".to_owned();
    job.tags.tags.get_mut(&second_id).ok_or("tag")?.name = "Squares".to_owned();
    deploy_job(&rig, &admin, &job).await?;
    let (_, listed) = call(&rig, "GET", "/api/tag-permissions", Some(&admin), None).await?;
    // The tag that was Squares is now Other and keeps the plc role.
    assert_eq!(
        listed["tags"],
        json!({ "Other": ["plc"], "Squares": ["eye"] })
    );
    Ok(())
}
