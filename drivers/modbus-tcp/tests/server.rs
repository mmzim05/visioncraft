//! The server against a real Modbus TCP client over the loopback address.

use std::collections::BTreeMap;
use std::error::Error;

use driver_api::{BoundTag, Link, Mapping};
use driver_modbus_tcp::ModbusServer;
use tokio_modbus::ExceptionCode;
use tokio_modbus::client::{Reader, Writer, tcp};
use tool_api::{IntKind, ParamValue, Params, PortType, Value};

fn tag(name: &str, port_type: PortType, area: &str, address: i64, writable: bool) -> BoundTag {
    BoundTag {
        mapping: Mapping {
            tag: name.to_owned(),
            address: Params::new()
                .with("area", ParamValue::Choice(area.to_owned()))
                .with("address", ParamValue::Integer(address)),
            writable,
        },
        port_type,
    }
}

/// The server counts a client when it accepts the connection, a moment after the client connects.
async fn wait_for_clients(server: &ModbusServer, wanted: usize) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while server.clients() != wanted && std::time::Instant::now() < end {
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(server.clients(), wanted);
}

#[tokio::test]
async fn a_plc_reads_results_writes_what_is_allowed_and_gets_exceptions_for_the_rest()
-> Result<(), Box<dyn Error>> {
    let mut server = ModbusServer::start("127.0.0.1:0", false)?;
    let problems = server.bind(&[
        tag(
            "Squares",
            PortType::Integer(IntKind::DInt),
            "holding register",
            0,
            false,
        ),
        tag("Ratio", PortType::Real, "input register", 10, false),
        tag("Go", PortType::Bool, "coil", 0, true),
        tag("Done", PortType::Bool, "discrete input", 0, false),
        tag(
            "Limit",
            PortType::Integer(IntKind::Int),
            "holding register",
            20,
            true,
        ),
    ]);
    assert!(problems.is_empty(), "{problems:?}");
    server.publish(&BTreeMap::from([
        ("Squares".to_owned(), Value::integer(IntKind::DInt, 72)?),
        ("Ratio".to_owned(), Value::Real(0.25)),
        ("Done".to_owned(), Value::Bool(true)),
        ("Limit".to_owned(), Value::integer(IntKind::Int, 5)?),
    ]));

    let mut plc = tcp::connect(server.local_addr()).await?;
    wait_for_clients(&server, 1).await;
    // Results: a 32 bit count in two registers (high word first), a REAL, a discrete input.
    assert_eq!(plc.read_holding_registers(0, 2).await??, vec![0, 72]);
    assert_eq!(
        plc.read_input_registers(10, 2).await??,
        vec![0x3E80, 0x0000]
    );
    assert_eq!(plc.read_discrete_inputs(0, 1).await??, vec![true]);

    // Commands: a writable coil and a writable register reach the runtime.
    plc.write_single_coil(0, true).await??;
    plc.write_single_register(20, 9).await??;
    assert_eq!(
        server.take_writes(),
        vec![
            ("Go".to_owned(), Value::Bool(true)),
            ("Limit".to_owned(), Value::integer(IntKind::Int, 9)?),
        ]
    );

    // Everything else is an exception, as on a real device.
    assert_eq!(
        plc.read_holding_registers(5, 1).await?,
        Err(ExceptionCode::IllegalDataAddress)
    );
    assert_eq!(
        plc.read_holding_registers(1, 2).await?,
        Err(ExceptionCode::IllegalDataAddress)
    );
    assert_eq!(
        plc.write_single_register(0, 1).await?,
        Err(ExceptionCode::IllegalDataAddress)
    );
    assert_eq!(
        plc.read_coils(0, 2).await?,
        Err(ExceptionCode::IllegalDataAddress)
    );
    assert_eq!(
        plc.write_multiple_registers(20, &[1, 2]).await?,
        Err(ExceptionCode::IllegalDataAddress)
    );
    assert!(
        server.take_writes().is_empty(),
        "refused writes never reach the runtime"
    );

    drop(plc);
    // The connection count goes down when the client leaves.
    wait_for_clients(&server, 0).await;
    Ok(())
}

#[test]
fn a_bad_listen_address_is_an_error_and_a_taken_port_too() -> Result<(), Box<dyn Error>> {
    assert!(ModbusServer::start("not an address", false).is_err());
    let first = ModbusServer::start("127.0.0.1:0", false)?;
    assert!(ModbusServer::start(&first.local_addr().to_string(), false).is_err());
    Ok(())
}
