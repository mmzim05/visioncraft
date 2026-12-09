//! The Modbus TCP server driver: shares tags with a PLC.
//!
//! The runtime is the server (the "slave"): the PLC reads the results from registers and coils and
//! can write the tags the user marked writable, for example a bit that starts a scan. Which tag
//! sits
//! at which address is part of the runtime's configuration, so the same program runs on systems
//! with other addresses. Modbus has no login, so the server listens on the loopback address
//! unless the user chooses another one.

mod bank;

use std::collections::BTreeMap;
use std::future::{Ready, ready};
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use bank::{Area, Bank, Refusal};
use driver_api::{BoundTag, DeviceStatus, DriverDescriptor, DriverError, Link, ProtocolDriver};
use tokio_modbus::server::Service;
use tokio_modbus::server::tcp::{Server, accept_tcp_connection};
use tokio_modbus::{ExceptionCode, Request, Response};
use tool_api::{ParamKind, ParamSpec, ParamValue, Params, Value};

/// The driver id.
pub const ID: &str = "vision.modbus-tcp";

/// The areas a tag can be mapped to, as the address field names them.
const AREAS: [&str; 4] = [
    "coil",
    "discrete input",
    "holding register",
    "input register",
];

/// The words of 32 and 64 bit values, as the field names them.
const WORD_ORDERS: [&str; 2] = ["high word first", "low word first"];

fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        id: ID.to_owned(),
        version: 1,
        name: "Modbus TCP server".to_owned(),
        config: vec![
            ParamSpec {
                name: "listen".to_owned(),
                label: "Listen on (address:port)".to_owned(),
                kind: ParamKind::Text,
                default: ParamValue::Text("127.0.0.1:5020".to_owned()),
            },
            ParamSpec {
                name: "word_order".to_owned(),
                label: "Words of 32 and 64 bit values".to_owned(),
                kind: ParamKind::Choice {
                    options: WORD_ORDERS.map(str::to_owned).to_vec(),
                },
                default: ParamValue::Choice(WORD_ORDERS[0].to_owned()),
            },
        ],
        settings: Vec::new(),
        addresses: vec![
            ParamSpec {
                name: "area".to_owned(),
                label: "Area".to_owned(),
                kind: ParamKind::Choice {
                    options: AREAS.map(str::to_owned).to_vec(),
                },
                default: ParamValue::Choice(AREAS[2].to_owned()),
            },
            ParamSpec {
                name: "address".to_owned(),
                label: "Address (from 0)".to_owned(),
                kind: ParamKind::Integer {
                    min: 0,
                    max: 65_535,
                },
                default: ParamValue::Integer(0),
            },
        ],
        changelog: "First version. Coils, discrete inputs, holding and input registers for BOOL, \
                    the integers, REAL and LREAL."
            .to_owned(),
    }
}

/// What the server tasks and the link share.
struct Shared {
    bank: Mutex<Bank>,
    clients: AtomicUsize,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// One client's connection: answers its requests from the bank.
struct Session {
    shared: Arc<Shared>,
}

impl Session {
    fn new(shared: &Arc<Shared>) -> Self {
        shared.clients.fetch_add(1, Ordering::SeqCst);
        Self {
            shared: Arc::clone(shared),
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.clients.fetch_sub(1, Ordering::SeqCst);
    }
}

fn exception(refusal: Refusal) -> ExceptionCode {
    match refusal {
        Refusal::Address => ExceptionCode::IllegalDataAddress,
        Refusal::Value => ExceptionCode::IllegalDataValue,
    }
}

impl Service for Session {
    type Request = Request<'static>;
    type Response = Response;
    type Exception = ExceptionCode;
    type Future = Ready<Result<Response, ExceptionCode>>;

    fn call(&self, request: Self::Request) -> Self::Future {
        let mut bank = locked(&self.shared.bank);
        let answer = match request {
            Request::ReadCoils(start, count) => bank
                .read_bits(Area::Coil, start, count)
                .map(Response::ReadCoils),
            Request::ReadDiscreteInputs(start, count) => bank
                .read_bits(Area::Discrete, start, count)
                .map(Response::ReadDiscreteInputs),
            Request::ReadHoldingRegisters(start, count) => bank
                .read_words(Area::Holding, start, count)
                .map(Response::ReadHoldingRegisters),
            Request::ReadInputRegisters(start, count) => bank
                .read_words(Area::Input, start, count)
                .map(Response::ReadInputRegisters),
            Request::WriteSingleCoil(address, bit) => bank
                .write_bits(address, &[bit])
                .map(|()| Response::WriteSingleCoil(address, bit)),
            Request::WriteMultipleCoils(address, bits) => bank
                .write_bits(address, &bits)
                .map(|()| Response::WriteMultipleCoils(address, bits.len() as u16)),
            Request::WriteSingleRegister(address, word) => bank
                .write_words(address, &[word])
                .map(|()| Response::WriteSingleRegister(address, word)),
            Request::WriteMultipleRegisters(address, words) => bank
                .write_words(address, &words)
                .map(|()| Response::WriteMultipleRegisters(address, words.len() as u16)),
            _ => return ready(Err(ExceptionCode::IllegalFunction)),
        };
        ready(answer.map_err(exception))
    }
}

/// A running Modbus TCP server.
pub struct ModbusServer {
    shared: Arc<Shared>,
    address: SocketAddr,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl ModbusServer {
    /// Starts listening on `listen` (`address:port`). Port 0 picks a free one.
    ///
    /// # Errors
    ///
    /// The address is not valid or cannot be used.
    pub fn start(listen: &str, low_word_first: bool) -> io::Result<Self> {
        let address: SocketAddr = listen
            .parse()
            .map_err(|_| io::Error::other(format!("'{listen}' is not an address:port")))?;
        let socket = std::net::TcpListener::bind(address)?;
        socket.set_nonblocking(true)?;
        let address = socket.local_addr()?;
        let shared = Arc::new(Shared {
            bank: Mutex::new(Bank::new(low_word_first)),
            clients: AtomicUsize::new(0),
        });
        let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
        let served = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("modbus-tcp".to_owned())
            .spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1)
                    .enable_all()
                    .build()
                else {
                    return;
                };
                runtime.block_on(async move {
                    let Ok(listener) = tokio::net::TcpListener::from_std(socket) else {
                        return;
                    };
                    let on_connected = |stream, peer| {
                        ready(accept_tcp_connection(stream, peer, |_| {
                            Ok(Some(Session::new(&served)))
                        }))
                    };
                    // How the server ended shows in the status: the finished thread reads as a
                    // stopped server.
                    let _ = Server::new(listener)
                        .serve_until(&on_connected, |_| {}, async move {
                            let _ = stopped.await;
                        })
                        .await;
                });
            })?;
        Ok(Self {
            shared,
            address,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// The address the server listens on.
    #[must_use]
    pub const fn local_addr(&self) -> SocketAddr {
        self.address
    }

    /// How many clients are connected.
    #[must_use]
    pub fn clients(&self) -> usize {
        self.shared.clients.load(Ordering::SeqCst)
    }
}

impl Drop for ModbusServer {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            // The server may have stopped by itself, and then nobody hears the stop.
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            // A server thread that panicked has nothing left to clean up.
            let _ = thread.join();
        }
    }
}

impl Link for ModbusServer {
    fn bind(&mut self, tags: &[BoundTag]) -> Vec<String> {
        locked(&self.shared.bank).bind(tags)
    }

    fn publish(&mut self, values: &BTreeMap<String, Value>) {
        locked(&self.shared.bank).publish(values);
    }

    fn take_writes(&mut self) -> Vec<(String, Value)> {
        locked(&self.shared.bank).take_writes()
    }

    fn status(&self) -> DeviceStatus {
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
        let listen = config
            .text("listen")
            .map_err(|error| DriverError::Config(error.to_string()))?;
        let low_word_first = matches!(
            config.get("word_order"),
            Some(ParamValue::Choice(order)) if order == WORD_ORDERS[1]
        );
        ModbusServer::start(listen, low_word_first)
            .map(|server| Box::new(server) as Box<dyn Link>)
            .map_err(|error| DriverError::Device(format!("cannot listen on {listen}: {error}")))
    }
}

/// The driver, to register with a [`driver_api::DriverRegistry`].
#[must_use]
pub fn driver() -> Arc<dyn ProtocolDriver> {
    Arc::new(Driver(descriptor()))
}
