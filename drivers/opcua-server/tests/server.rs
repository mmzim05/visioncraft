//! The server against a real OPC UA client on the loopback address.

use std::collections::BTreeMap;
use std::error::Error;
use std::sync::Arc;
use std::time::Duration;

use driver_api::{BoundTag, DriverError, Link, Mapping};
use driver_opcua_server::{OpcUaServer, Options};
use opcua::client::{ClientBuilder, IdentityToken, Session};
use opcua::crypto::SecurityPolicy;
use opcua::types::{
    AttributeId, DataValue, MessageSecurityMode, NodeId, ReadValueId, StatusCode,
    TimestampsToReturn, Variant, WriteValue,
};
use tool_api::{IntKind, ParamValue, Params, PortType, Value};

fn tag(name: &str, port_type: PortType, writable: bool) -> BoundTag {
    BoundTag {
        mapping: Mapping {
            tag: name.to_owned(),
            address: Params::new().with("name", ParamValue::Text(String::new())),
            writable,
        },
        port_type,
    }
}

fn options(listen: &str, user: &str, password: &str, folder: &str) -> Options {
    Options {
        listen: listen.to_owned(),
        user: user.to_owned(),
        password: password.to_owned(),
        pki_folder: std::env::temp_dir().join(format!("opcua-{folder}-{}", std::process::id())),
    }
}

async fn connect(server: &OpcUaServer, id: &str) -> Result<Arc<Session>, Box<dyn Error>> {
    let mut client = ClientBuilder::new()
        .application_name("test client")
        .application_uri("urn:test:client")
        .pki_dir(std::env::temp_dir().join(format!("opcua-client-{id}-{}", std::process::id())))
        .create_sample_keypair(true)
        .trust_server_certs(true)
        .session_retry_limit(1)
        .client()
        .map_err(|errors| errors.join("; "))?;
    let url = format!("opc.tcp://{}/", server.local_addr());
    let (session, events) = client
        .connect_to_matching_endpoint(
            (
                url.as_str(),
                SecurityPolicy::None.to_str(),
                MessageSecurityMode::None,
            ),
            IdentityToken::Anonymous,
        )
        .await?;
    events.spawn();
    tokio::time::timeout(Duration::from_secs(10), session.wait_for_connection())
        .await
        .map_err(|_| "no connection")?;
    Ok(session)
}

async fn read(session: &Session, node: &NodeId) -> Result<DataValue, Box<dyn Error>> {
    let one = ReadValueId {
        node_id: node.clone(),
        attribute_id: AttributeId::Value as u32,
        ..Default::default()
    };
    Ok(session
        .read(&[one], TimestampsToReturn::Neither, 0.0)
        .await?
        .remove(0))
}

async fn write(
    session: &Session,
    node: &NodeId,
    value: Variant,
) -> Result<StatusCode, Box<dyn Error>> {
    let one = WriteValue {
        node_id: node.clone(),
        attribute_id: AttributeId::Value as u32,
        index_range: Default::default(),
        value: DataValue::new_now(value),
    };
    Ok(session.write(&[one]).await?.remove(0))
}

#[tokio::test]
async fn a_client_reads_results_and_writes_only_what_is_allowed() -> Result<(), Box<dyn Error>> {
    let mut server = OpcUaServer::start(&options("127.0.0.1:0", "", "", "plain"))?;
    let problems = server.bind(&[
        tag("Squares", PortType::Integer(IntKind::DInt), false),
        tag("Cell/Ratio", PortType::Real, false),
        tag("Go", PortType::Bool, true),
        tag("Limit", PortType::Integer(IntKind::Int), true),
        tag("Name", PortType::Text, false),
        tag("Image", PortType::Image, false),
    ]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("Image"));
    server.publish(&BTreeMap::from([
        ("Squares".to_owned(), Value::integer(IntKind::DInt, 72)?),
        ("Cell/Ratio".to_owned(), Value::Real(0.25)),
        ("Go".to_owned(), Value::Bool(false)),
        ("Limit".to_owned(), Value::integer(IntKind::Int, 5)?),
        ("Name".to_owned(), Value::Text("washers".to_owned())),
    ]));
    let session = connect(&server, "plain").await?;
    // Results are readable, with the tag's own type.
    let squares = read(&session, &server.node_of("Squares")).await?;
    assert_eq!(squares.value, Some(Variant::Int32(72)));
    assert_eq!(
        read(&session, &server.node_of("Cell/Ratio")).await?.value,
        Some(Variant::Float(0.25))
    );
    assert_eq!(
        read(&session, &server.node_of("Name")).await?.value,
        Some(Variant::from("washers"))
    );
    // A tag that is not writable refuses a write; a writable one takes it, and the runtime gets it.
    let refused = write(&session, &server.node_of("Squares"), Variant::Int32(1)).await?;
    assert!(refused.is_bad(), "{refused:?}");
    assert_eq!(
        write(&session, &server.node_of("Go"), Variant::Boolean(true)).await?,
        StatusCode::Good
    );
    assert_eq!(
        write(&session, &server.node_of("Limit"), Variant::Int16(9)).await?,
        StatusCode::Good
    );
    // The wrong type is refused and changes nothing.
    assert!(
        write(&session, &server.node_of("Limit"), Variant::Double(1.5))
            .await?
            .is_bad()
    );
    assert_eq!(
        server.take_writes(),
        vec![
            ("Go".to_owned(), Value::Bool(true)),
            ("Limit".to_owned(), Value::integer(IntKind::Int, 9)?),
        ]
    );
    assert!(server.take_writes().is_empty());
    // What the PLC wrote reads back until the runtime publishes its own value.
    assert_eq!(
        read(&session, &server.node_of("Limit")).await?.value,
        Some(Variant::Int16(9))
    );
    let _ = session.disconnect().await;
    Ok(())
}

#[test]
fn opening_the_server_to_the_network_needs_a_user_and_a_password() -> Result<(), Box<dyn Error>> {
    // No security on a public address is refused.
    let open = OpcUaServer::start(&options("0.0.0.0:0", "", "", "open"));
    assert!(matches!(open, Err(DriverError::Config(message)) if message.contains("user name")));
    // A short password is refused.
    let short = OpcUaServer::start(&options("0.0.0.0:0", "olga", "short", "short"));
    assert!(matches!(short, Err(DriverError::Config(message)) if message.contains("8 characters")));
    // With a user and a good password it starts.
    let secured = OpcUaServer::start(&options(
        "0.0.0.0:0",
        "olga",
        "long enough password",
        "secured",
    ))?;
    assert!(secured.local_addr().port() > 0);
    assert!(matches!(
        OpcUaServer::start(&options("not an address", "", "", "bad")),
        Err(DriverError::Config(_))
    ));
    Ok(())
}

#[tokio::test]
async fn a_secured_server_takes_only_the_user_with_the_password_over_an_encrypted_channel()
-> Result<(), Box<dyn Error>> {
    let mut server = OpcUaServer::start(&options(
        "127.0.0.1:0",
        "olga",
        "long enough password",
        "secure",
    ))?;
    assert!(
        server
            .bind(&[tag("Squares", PortType::Integer(IntKind::DInt), false)])
            .is_empty()
    );
    server.publish(&BTreeMap::from([(
        "Squares".to_owned(),
        Value::integer(IntKind::DInt, 3)?,
    )]));
    let url = format!("opc.tcp://{}/", server.local_addr());
    let client = |id: &str| {
        ClientBuilder::new()
            .application_name("test client")
            .application_uri("urn:test:client")
            .pki_dir(std::env::temp_dir().join(format!("opcua-client-{id}-{}", std::process::id())))
            .create_sample_keypair(true)
            .trust_server_certs(true)
            .session_retry_limit(1)
            .client()
            .map_err(|errors| errors.join("; "))
    };
    // The right user and password, signed and encrypted: reads the value.
    let mut good = client("good")?;
    let (session, events) = good
        .connect_to_matching_endpoint(
            (
                url.as_str(),
                SecurityPolicy::Basic256Sha256.to_str(),
                MessageSecurityMode::SignAndEncrypt,
            ),
            IdentityToken::UserName("olga".to_owned(), "long enough password".to_owned().into()),
        )
        .await?;
    events.spawn();
    tokio::time::timeout(Duration::from_secs(10), session.wait_for_connection())
        .await
        .map_err(|_| "no connection")?;
    assert_eq!(
        read(&session, &server.node_of("Squares")).await?.value,
        Some(Variant::Int32(3))
    );
    let _ = session.disconnect().await;
    // No security and no user: there is no such endpoint.
    let mut open = client("open")?;
    let refused = open
        .connect_to_matching_endpoint(
            (
                url.as_str(),
                SecurityPolicy::None.to_str(),
                MessageSecurityMode::None,
            ),
            IdentityToken::Anonymous,
        )
        .await;
    assert!(refused.is_err(), "an open session on a secured server");
    Ok(())
}
