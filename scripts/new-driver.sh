#!/usr/bin/env bash
set -euo pipefail

# Make a new built-in driver crate and add it to visiondrivers (issue #92).
# Usage: scripts/new-driver.sh camera|protocol <name>   (name in kebab-case, for example "usb3-vision")

readonly ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

main() {
  if [[ $# -ne 2 || ! "$1" =~ ^(camera|protocol)$ || ! "$2" =~ ^[a-z][a-z0-9]*(-[a-z0-9]+)*$ ]]; then
    echo "Usage: $0 camera|protocol <kebab-case-name>" >&2
    exit 1
  fi
  local kind="$1" name="$2"
  local dir="$ROOT/drivers/$name"
  if [[ -e "$dir" ]]; then
    echo "Error: $dir already exists" >&2
    exit 1
  fi
  local title="${name//-/ }"
  title="${title^}"
  mkdir -p "$dir/src"
  cat > "$dir/Cargo.toml" <<TOML
[package]
name = "driver-$name"
description = "VisionCraft $kind driver: $title"
version.workspace = true
edition.workspace = true
rust-version.workspace = true
license.workspace = true
repository.workspace = true
publish = false

[dependencies]
driver-api.workspace = true
tool-api.workspace = true

[lints]
workspace = true
TOML
  if [[ "$kind" == "camera" ]]; then
    camera_source "$dir" "$name" "$title"
  else
    protocol_source "$dir" "$name" "$title"
  fi
  sed -i "s|^driver-opcua-server = .*|&\ndriver-$name = { path = \"../../drivers/$name\" }|" \
    "$ROOT/crates/visiondrivers/Cargo.toml"
  echo "Made drivers/$name and added it to crates/visiondrivers/Cargo.toml."
  echo "Next: edit drivers/$name/src/lib.rs, then run cargo test -p driver-$name -p visiondrivers."
}

camera_source() {
  local dir="$1" name="$2" title="$3"
  cat > "$dir/src/lib.rs" <<RUST
//! $title: replace this line with what the camera is.

use std::sync::Arc;

use driver_api::{Camera, CameraDriver, DeviceStatus, DriverDescriptor, DriverError};
use tool_api::{Image, Layout, ParamSpec, Params};

/// The driver id.
pub const ID: &str = "vision.$name";

fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        id: ID.to_owned(),
        version: 1,
        name: "$title".to_owned(),
        config: vec![ParamSpec::text("address", "Camera address", "")],
        settings: Vec::new(),
        addresses: Vec::new(),
        changelog: "First version.".to_owned(),
    }
}

struct Device;

impl Camera for Device {
    fn grab(&mut self, _: &Params) -> Result<Image, DriverError> {
        Ok(Image::from_u8(2, 2, Layout::Mono, vec![0; 4])?)
    }

    fn status(&self) -> DeviceStatus {
        DeviceStatus::Connected
    }
}

struct Driver {
    descriptor: DriverDescriptor,
}

impl CameraDriver for Driver {
    fn descriptor(&self) -> &DriverDescriptor {
        &self.descriptor
    }

    fn open(&self, _config: &Params) -> Result<Box<dyn Camera>, DriverError> {
        Ok(Box::new(Device))
    }
}

/// The driver, ready to register.
pub fn driver() -> Arc<dyn CameraDriver> {
    Arc::new(Driver {
        descriptor: descriptor(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_descriptor_is_valid_and_a_camera_grabs() -> Result<(), DriverError> {
        let driver = driver();
        driver.descriptor().validate()?;
        let mut camera = driver.open(&Params::new())?;
        assert_eq!(camera.grab(&Params::new())?.width(), 2);
        Ok(())
    }
}
RUST
}

protocol_source() {
  local dir="$1" name="$2" title="$3"
  cat > "$dir/src/lib.rs" <<RUST
//! $title: replace this line with what the protocol is.

use std::collections::BTreeMap;
use std::sync::Arc;

use driver_api::{BoundTag, DeviceStatus, DriverDescriptor, DriverError, Link, ProtocolDriver};
use tool_api::{ParamSpec, Params, Value};

/// The driver id.
pub const ID: &str = "vision.$name";

fn descriptor() -> DriverDescriptor {
    DriverDescriptor {
        id: ID.to_owned(),
        version: 1,
        name: "$title".to_owned(),
        config: vec![ParamSpec::text(
            "listen",
            "Listen on (address:port)",
            "127.0.0.1:0",
        )],
        settings: Vec::new(),
        addresses: vec![ParamSpec::integer("address", "Address", 0, 65_535, 0)],
        changelog: "First version.".to_owned(),
    }
}

struct Connection;

impl Link for Connection {
    fn bind(&mut self, _tags: &[BoundTag]) -> Vec<String> {
        Vec::new()
    }

    fn publish(&mut self, _values: &BTreeMap<String, Value>) {}

    fn take_writes(&mut self) -> Vec<(String, Value)> {
        Vec::new()
    }

    fn status(&self) -> DeviceStatus {
        DeviceStatus::Connected
    }
}

struct Driver {
    descriptor: DriverDescriptor,
}

impl ProtocolDriver for Driver {
    fn descriptor(&self) -> &DriverDescriptor {
        &self.descriptor
    }

    fn open(&self, _config: &Params) -> Result<Box<dyn Link>, DriverError> {
        Ok(Box::new(Connection))
    }
}

/// The driver, ready to register.
pub fn driver() -> Arc<dyn ProtocolDriver> {
    Arc::new(Driver {
        descriptor: descriptor(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_descriptor_is_valid_and_a_link_opens() -> Result<(), DriverError> {
        let driver = driver();
        driver.descriptor().validate()?;
        let mut link = driver.open(&Params::new())?;
        assert!(link.bind(&[]).is_empty());
        Ok(())
    }
}
RUST
}

main "$@"
