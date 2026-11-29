//! Phase 3 acceptance smoke test: the installed `ar` binary can open, edit,
//! and save a file in headless mode without user config or plugins.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir() -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("arang-cli-smoke-{}-{nanos}", std::process::id()));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn binary_edits_and_saves_a_file_headlessly() {
    let dir = temp_dir();
    let file = dir.join("note.txt");
    let script = format!(
        "arang.buffer.open([==[{}]==]); \
         arang.buffer.set_lines({{'first', 'second'}}); \
         arang.buffer.save()",
        file.display()
    );

    let output = Command::new(env!("CARGO_BIN_EXE_ar"))
        .args([
            "--headless",
            "--no-config",
            "--no-plugins",
            "--no-log",
            "-c",
        ])
        .arg(&script)
        .current_dir(&dir)
        .env("HOME", &dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .output()
        .expect("run ar");

    assert!(
        output.status.success(),
        "status: {:?}\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::read_to_string(&file).expect("read saved file"),
        "first\nsecond\n"
    );

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn binary_reports_version_and_help() {
    let output = Command::new(env!("CARGO_BIN_EXE_ar"))
        .arg("--version")
        .output()
        .expect("run ar --version");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("arang "));

    let output = Command::new(env!("CARGO_BIN_EXE_ar"))
        .arg("--help")
        .output()
        .expect("run ar --help");
    assert!(output.status.success());
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("--headless"));
    assert!(help.contains("--update"));
}
