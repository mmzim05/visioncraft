//! Records the `naga` version from the lock file, so a kernel bundle can say what made it.

use std::fs;

fn main() {
    println!("cargo:rerun-if-changed=../../Cargo.lock");
    let lock = fs::read_to_string("../../Cargo.lock").unwrap_or_default();
    let version = lock
        .split("[[package]]")
        .find(|package| package.lines().any(|line| line.trim() == "name = \"naga\""))
        .and_then(|package| {
            package
                .lines()
                .find_map(|line| line.trim().strip_prefix("version = \"")?.strip_suffix('"'))
        })
        .unwrap_or("unknown");
    println!("cargo:rustc-env=VISIONCRAFT_NAGA_VERSION={version}");
}
