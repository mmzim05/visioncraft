//! The OPC UA server driver: shares tags with a PLC or an HMI.
//!
//! Each mapped tag becomes a variable under the folder `VisionCraft` in the namespace
//! `urn:visioncraft`, with the tag's path as its string node id. A tag is writable from the outside
//! only when its mapping says so. The server listens on the loopback address with no security
//! unless the user chooses another address, which is only allowed together with a user name and
//! password: the endpoint is then `Basic256Sha256` with signing and encryption, and anonymous
//! sessions are refused.

mod values;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use driver_api::{BoundTag, DeviceStatus, DriverDescriptor, DriverError, Link, ProtocolDriver};
use opcua::crypto::SecurityPolicy;
use opcua::server::address_space::{AccessLevel, VariableBuilder};
use opcua::server::diagnostics::NamespaceMetadata;
use opcua::server::node_manager::memory::{SimpleNodeManager, simple_node_manager};
use opcua::server::{ANONYMOUS_USER_TOKEN_ID, ServerBuilder, ServerHandle, ServerUserToken};
use opcua::types::{DataValue, MessageSecurityMode, NodeId, ObjectId, StatusCode, Variant};
use tool_api::{ParamKind, ParamSpec, ParamValue, Params, PortType, Value};

/// The driver id.
pub const ID: &str = "vision.opcua-server";

/// The namespace the tags live in.
pub const NAMESPACE: &str = "urn:visioncraft";

const USER_TOKEN: &str = "operator";

fn descriptor() -> DriverDescriptor {
    let text = |name: &str, label: &str, default: &str| ParamSpec {
        name: name.to_owned(),
        label: label.to_owned(),
        kind: ParamKind::Text,
        default: ParamValue::Text(default.to_owned()),
    };
    DriverDescriptor {
        id: ID.to_owned(),
        version: 1,
        name: "OPC UA server".to_owned(),
        config: vec![
            text("listen", "Listen on (address:port)", "127.0.0.1:4840"),
            text(
                "user",
                "User name (needed to listen on other than the loopback address)",
                "",
            ),
            text("password", "Password", ""),
            text(
                "pki_folder",
                "Folder for the server's certificate",
                "pki-opcua",
            ),
        ],
        settings: Vec::new(),
        addresses: vec![text("name", "Display name (empty: the tag's own name)", "")],
        changelog: "First version. BOOL, the integers, REAL, LREAL and STRING tags as variables."
            .to_owned(),
    }
}

/// What the callbacks of the server and the link share.
struct Shared {
    /// The value of each tag by path.
    values: Mutex<BTreeMap<String, Value>>,
    /// What the outside wrote and the runtime has not taken yet.
    pending: Mutex<BTreeMap<String, Value>>,
    /// Why the last publish of values failed, if it did.
    publish_error: Mutex<Option<String>>,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The server's configuration. A builder cannot be sent to another thread, so the server's own
/// thread calls this.
fn server_builder(options: &Options, address: SocketAddr, secured: bool) -> ServerBuilder {
    let mut builder = ServerBuilder::new()
        .application_name("VisionCraft runtime")
        .application_uri("urn:visioncraft:runtime")
        .product_uri("urn:visioncraft")
        .create_sample_keypair(true)
        .pki_dir(&options.pki_folder)
        .host(address.ip().to_string())
        .port(address.port())
        .discovery_urls(vec![format!("opc.tcp://{address}/")])
        .with_node_manager(simple_node_manager(
            NamespaceMetadata {
                namespace_uri: NAMESPACE.to_owned(),
                ..Default::default()
            },
            "visioncraft",
        ));
    if secured {
        // A client's certificate is accepted without the administrator copying it over by hand:
        // the user name and password are what a client must have.
        builder = builder
            .trust_client_certs(true)
            .add_user_token(
                USER_TOKEN,
                ServerUserToken::user_pass(&options.user, &options.password),
            )
            .add_endpoint(
                "secure",
                (
                    "/",
                    SecurityPolicy::Basic256Sha256,
                    MessageSecurityMode::SignAndEncrypt,
                    &[USER_TOKEN] as &[&str],
                ),
            );
    } else {
        builder = builder.add_endpoint(
            "open",
            (
                "/",
                SecurityPolicy::None,
                MessageSecurityMode::None,
                &[ANONYMOUS_USER_TOKEN_ID] as &[&str],
            ),
        );
    }
    builder
}

/// A running OPC UA server.
pub struct OpcUaServer {
    shared: Arc<Shared>,
    manager: Arc<SimpleNodeManager>,
    handle: ServerHandle,
    namespace: u16,
    address: SocketAddr,
    nodes: Vec<NodeId>,
    types: BTreeMap<String, PortType>,
    thread: Option<std::thread::JoinHandle<()>>,
}

/// What `start` needs from the user.
pub struct Options {
    /// `address:port`; port 0 picks a free one.
    pub listen: String,
    /// The user name, empty for none.
    pub user: String,
    /// The password.
    pub password: String,
    /// Where the server keeps its certificate and private key.
    pub pki_folder: PathBuf,
}

impl OpcUaServer {
    /// Starts the server.
    ///
    /// # Errors
    ///
    /// The address is not valid or in use, or it is not the loopback address and no user name and
    /// password are set.
    pub fn start(options: &Options) -> Result<Self, DriverError> {
        let address: SocketAddr = options.listen.parse().map_err(|_| {
            DriverError::Config(format!("'{}' is not an address:port", options.listen))
        })?;
        let secured = !options.user.is_empty();
        if !address.ip().is_loopback() && !secured {
            return Err(DriverError::Config(
                "an OPC UA server open to the network needs a user name and a password".to_owned(),
            ));
        }
        if secured && options.password.chars().count() < 8 {
            return Err(DriverError::Config(
                "the OPC UA password needs at least 8 characters".to_owned(),
            ));
        }
        let socket = std::net::TcpListener::bind(address)
            .map_err(|error| DriverError::Device(format!("cannot listen on {address}: {error}")))?;
        socket
            .set_nonblocking(true)
            .map_err(|error| DriverError::Device(error.to_string()))?;
        let address = socket
            .local_addr()
            .map_err(|error| DriverError::Device(error.to_string()))?;

        // Building the server starts tasks, so it needs a Tokio runtime around it: the server's own
        // thread makes one, builds there and hands back what the link needs.
        let (ready, answer) = std::sync::mpsc::channel();
        let thread_options = Options {
            listen: options.listen.clone(),
            user: options.user.clone(),
            password: options.password.clone(),
            pki_folder: options.pki_folder.clone(),
        };
        let thread = std::thread::Builder::new()
            .name("opcua".to_owned())
            .spawn(move || {
                let builder = server_builder(&thread_options, address, secured);
                let runtime = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        // The starter has given up waiting for the server, so nobody reads this answer.
                        let _ = ready.send(Err(DriverError::Device(error.to_string())));
                        return;
                    }
                };
                let built = {
                    let _inside = runtime.enter();
                    builder.build().map_err(DriverError::Config)
                };
                let (server, handle) = match built {
                    Ok(pair) => pair,
                    Err(error) => {
                        // The starter has given up waiting for the server, so nobody reads this answer.
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                let found = (
                    handle.node_managers().get_of_type::<SimpleNodeManager>(),
                    handle.get_namespace_index(NAMESPACE),
                );
                let (Some(manager), Some(namespace)) = found else {
                    // The starter has given up waiting for the server, so nobody reads this answer.
                    let _ = ready.send(Err(DriverError::Device(
                        "the node manager or its namespace is missing".to_owned(),
                    )));
                    return;
                };
                // The starter has given up waiting for the server, so nobody reads this answer.
                let _ = ready.send(Ok((handle, manager, namespace)));
                runtime.block_on(async move {
                    let Ok(listener) = tokio::net::TcpListener::from_std(socket) else {
                        return;
                    };
                    // How it ended shows in the status: the finished thread reads as a stopped
                    // server.
                    let _ = server.run_with(listener).await;
                });
            })
            .map_err(|error| DriverError::Device(error.to_string()))?;
        let (handle, manager, namespace) = answer
            .recv()
            .map_err(|_| DriverError::Device("the OPC UA server did not start".to_owned()))??;
        Ok(Self {
            shared: Arc::new(Shared {
                values: Mutex::new(BTreeMap::new()),
                pending: Mutex::new(BTreeMap::new()),
                publish_error: Mutex::new(None),
            }),
            manager,
            handle,
            namespace,
            address,
            nodes: Vec::new(),
            types: BTreeMap::new(),
            thread: Some(thread),
        })
    }

    /// The address the server listens on.
    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.address
    }

    /// The node id of a tag.
    #[must_use]
    pub fn node_of(&self, tag: &str) -> NodeId {
        NodeId::new(self.namespace, tag.to_owned())
    }
}

impl Drop for OpcUaServer {
    fn drop(&mut self) {
        self.handle.cancel();
        if let Some(thread) = self.thread.take() {
            // A server thread that panicked has nothing left to clean up.
            let _ = thread.join();
        }
    }
}

impl Link for OpcUaServer {
    fn bind(&mut self, tags: &[BoundTag]) -> Vec<String> {
        let mut problems = Vec::new();
        let folder = NodeId::new(self.namespace, "VisionCraft");
        let mut space = self.manager.address_space().write();
        for old in self.nodes.drain(..) {
            space.delete(&old, true);
        }
        space.delete(&folder, true);
        space.add_folder(
            &folder,
            "VisionCraft",
            "VisionCraft",
            &ObjectId::ObjectsFolder.into(),
        );
        locked(&self.shared.values).clear();
        locked(&self.shared.pending).clear();
        self.types.clear();
        for tag in tags {
            let Some((data_type, initial)) = values::start_of(&tag.port_type) else {
                problems.push(format!(
                    "'{}': a tag of type {} cannot be shared over OPC UA",
                    tag.mapping.tag, tag.port_type
                ));
                continue;
            };
            let name = tag
                .mapping
                .address
                .text("name")
                .ok()
                .filter(|name| !name.is_empty())
                .map_or_else(
                    || tag.mapping.tag.rsplit('/').next().unwrap_or("").to_owned(),
                    str::to_owned,
                );
            let id = NodeId::new(self.namespace, tag.mapping.tag.clone());
            let mut builder = VariableBuilder::new(&id, name.as_str(), name.as_str())
                .data_type(data_type)
                .value(initial.clone())
                .organized_by(folder.clone());
            if tag.mapping.writable {
                builder = builder
                    .writable()
                    .user_access_level(AccessLevel::CURRENT_READ | AccessLevel::CURRENT_WRITE);
            }
            if !builder.insert(&mut *space) {
                problems.push(format!("'{}': the node already exists", tag.mapping.tag));
                continue;
            }
            self.nodes.push(id.clone());
            self.types
                .insert(tag.mapping.tag.clone(), tag.port_type.clone());
            let (shared, path, port_type) = (
                Arc::clone(&self.shared),
                tag.mapping.tag.clone(),
                tag.port_type.clone(),
            );
            self.manager.inner().add_read_callback(id.clone(), {
                let (shared, path, initial) = (Arc::clone(&shared), path.clone(), initial);
                move |_, _, _| {
                    let value = locked(&shared.values)
                        .get(&path)
                        .map_or(initial.clone(), values::to_variant);
                    Ok(DataValue::new_now(value))
                }
            });
            if tag.mapping.writable {
                self.manager.inner().add_write_callback(id, move |data, _| {
                    let Some(variant) = data.value else {
                        return StatusCode::BadTypeMismatch;
                    };
                    match values::from_variant(&variant, &port_type) {
                        Some(value) => {
                            locked(&shared.values).insert(path.clone(), value.clone());
                            locked(&shared.pending).insert(path.clone(), value);
                            StatusCode::Good
                        }
                        None => StatusCode::BadTypeMismatch,
                    }
                });
            }
        }
        problems
    }

    fn publish(&mut self, values: &BTreeMap<String, Value>) {
        let pending = locked(&self.shared.pending);
        let mut shown = locked(&self.shared.values);
        let mut changed = Vec::new();
        for path in self.types.keys() {
            if pending.contains_key(path) {
                continue;
            }
            if let Some(value) = values.get(path)
                && shown.get(path) != Some(value)
            {
                shown.insert(path.clone(), value.clone());
                changed.push(path.clone());
            }
        }
        drop(shown);
        drop(pending);
        // Tell the clients that subscribed.
        let nodes: Vec<(NodeId, Variant)> = changed
            .iter()
            .filter_map(|path| {
                values
                    .get(path)
                    .map(|value| (self.node_of(path), values::to_variant(value)))
            })
            .collect();
        let published = self.manager.set_values(
            self.handle.subscriptions(),
            nodes
                .iter()
                .map(|(id, variant)| (id, None, DataValue::new_now(variant.clone()))),
        );
        *locked(&self.shared.publish_error) = published
            .err()
            .map(|code| format!("cannot publish the values: {code}"));
    }

    fn take_writes(&mut self) -> Vec<(String, Value)> {
        std::mem::take(&mut *locked(&self.shared.pending))
            .into_iter()
            .collect()
    }

    fn status(&self) -> DeviceStatus {
        if let Some(problem) = locked(&self.shared.publish_error).clone() {
            return DeviceStatus::Disconnected(problem);
        }
        match &self.thread {
            Some(thread) if !thread.is_finished() => DeviceStatus::Connected,
            _ => DeviceStatus::Disconnected("the server stopped".to_owned()),
        }
    }
}

struct Driver(DriverDescriptor);

impl ProtocolDriver for Driver {
    fn descriptor(&self) -> &DriverDescriptor {
        &self.0
    }

    fn open(&self, config: &Params) -> Result<Box<dyn Link>, DriverError> {
        let text = |name: &str| {
            config
                .text(name)
                .map(str::to_owned)
                .map_err(|error| DriverError::Config(error.to_string()))
        };
        let options = Options {
            listen: text("listen")?,
            user: text("user")?,
            password: text("password")?,
            pki_folder: PathBuf::from(text("pki_folder")?),
        };
        OpcUaServer::start(&options).map(|server| Box::new(server) as Box<dyn Link>)
    }
}

/// The driver, to register with a [`driver_api::DriverRegistry`].
#[must_use]
pub fn driver() -> Arc<dyn ProtocolDriver> {
    Arc::new(Driver(descriptor()))
}
