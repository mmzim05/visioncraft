//! Spike: load a tool library and run it, with no unsafe code in the host.
#![forbid(unsafe_code)]

use std::path::Path;

use abi_api::{ImageView, ToolModRef};
use abi_stable::library::RootModule;
use abi_stable::std_types::RSlice;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: abi-host <library>")?;
    let module = ToolModRef::load_from_file(Path::new(&path))?;
    println!("descriptor: {}", (module.descriptor())());
    let pixels = vec![10u8; 4096 * 4096];
    let view = ImageView {
        width: 4096,
        height: 4096,
        pixels: RSlice::from_slice(&pixels),
    };
    let started = std::time::Instant::now();
    let result = (module.run())(&view, 2.0);
    println!("run: {result:?} in {:?}", started.elapsed());
    let empty = ImageView {
        width: 0,
        height: 0,
        pixels: RSlice::from_slice(&[]),
    };
    println!("empty: {:?}", (module.run())(&empty, 1.0));
    if std::env::var_os("SPIKE_PANIC").is_some() {
        let bad = ImageView {
            width: 7,
            height: 1,
            pixels: RSlice::from_slice(&[1]),
        };
        println!("panic case: {:?}", (module.run())(&bad, 1.0));
    }
    Ok(())
}
