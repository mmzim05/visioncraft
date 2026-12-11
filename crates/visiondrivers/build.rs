//! Writes the list of built-in drivers from the `driver-*` dependencies in `Cargo.toml`, so adding
//! a driver is one line there (`scripts/new-driver.sh` adds it) and nothing in the Rust code.

use std::fmt::Write as _;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=Cargo.toml");
    let manifest = std::fs::read_to_string("Cargo.toml")?;
    let mut list = String::from("[\n");
    for line in manifest.lines() {
        let Some((name, _)) = line.split_once(" = ") else {
            continue;
        };
        // `driver-api.workspace = true` has a dot and is the interface, not a driver.
        if name.starts_with("driver-") && !name.contains('.') {
            writeln!(
                list,
                "    driver_api::Driver::from({}::driver()),",
                name.replace('-', "_")
            )?;
        }
    }
    list.push_str("]\n");
    let out = PathBuf::from(std::env::var("OUT_DIR")?).join("drivers.rs");
    std::fs::write(out, list)?;
    Ok(())
}
