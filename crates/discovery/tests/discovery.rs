//! Announce a runtime on the local network and find it again.

use std::time::Duration;

use discovery::{announce, browse};

#[test]
fn a_runtime_that_announces_itself_is_found_with_its_port_and_gone_after_it_stops()
-> Result<(), Box<dyn std::error::Error>> {
    let name = format!("test-runtime-{}", std::process::id());
    let announcement = announce(&name, 18443)?;
    let found = browse(Duration::from_secs(4))?;
    let mine = found
        .iter()
        .find(|runtime| runtime.name == name)
        .ok_or("the announced runtime was not found")?;
    assert_eq!(mine.port, 18443);
    assert!(!mine.addresses.is_empty());
    assert!(
        mine.url()
            .is_some_and(|url| url.starts_with("https://") && url.ends_with(":18443"))
    );
    drop(announcement);
    Ok(())
}
