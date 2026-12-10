//! A panic in the studio writes a crash report. This file has one test because a panic hook is
//! global to the process.

#[test]
fn a_panic_writes_a_report_with_the_message_and_the_place() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = std::env::temp_dir().join(format!("studio-crash-hook-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    studio::install_crash_hook(dir.clone());
    let caught = std::panic::catch_unwind(|| {
        let numbers: Vec<u32> = Vec::new();
        assert!(!numbers.is_empty(), "the list of numbers is empty");
    });
    assert!(caught.is_err());
    let report = std::fs::read_dir(dir.join("crashes"))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .next()
        .ok_or("no crash report")?;
    let text = std::fs::read_to_string(report)?;
    assert!(text.starts_with("VisionCraft studio "), "{text}");
    assert!(text.contains("the list of numbers is empty"), "{text}");
    assert!(text.contains("crash.rs:"), "the place of the panic: {text}");
    assert!(text.contains("backtrace:"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}
