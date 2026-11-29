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
fn binary_runs_the_module_lifecycle_headlessly() {
    let dir = temp_dir();
    let marker = dir.join("module-ok.txt");
    let script = format!(
        r#"
        local manifest = {{
          schema = "arang/module-manifest/v0",
          module = {{ id = "com.example.smoke", name = "Smoke", version = "1.0.0",
                     kind = "plugin", entry = "init.lua", license = "MIT" }},
          api = {{ contract = "lua-api-v0", min_host = "0.1.0", max_host = "<0.2.0", lua = "5.4" }},
          capabilities = {{ requested = {{ "command.register" }} }},
          lifecycle = {{ on_activate = "M.on_activate", on_unload = "M.on_unload" }},
          provides = {{ commands = {{ ["smoke.ping"] = {{}} }} }},
        }}
        arang.module.load(manifest)
        local hooks = {{
          on_activate = function() arang.cmd.register("smoke.ping", function() end) end,
          on_unload = function() end,
        }}
        assert(arang.module.activate("com.example.smoke", hooks))
        assert(arang.cmd.exists("smoke.ping"))
        assert(arang.module.unload("com.example.smoke", hooks) > 0)
        assert(not arang.cmd.exists("smoke.ping"))
        arang.fs.write([==[{}]==], "ok")
        "#,
        marker.display()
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
        fs::read_to_string(&marker).expect("marker written after lifecycle asserts"),
        "ok"
    );

    fs::remove_dir_all(&dir).ok();
}

#[test]
fn binary_reports_the_selected_profile() {
    let dir = temp_dir();
    let output = Command::new(env!("CARGO_BIN_EXE_ar"))
        .args([
            "--check",
            "--no-config",
            "--no-plugins",
            "--no-log",
            "--profile",
            "lightweight",
        ])
        .current_dir(&dir)
        .env("HOME", &dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .output()
        .expect("run ar --check --profile");
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("profile lightweight"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );

    let output = Command::new(env!("CARGO_BIN_EXE_ar"))
        .args(["--check", "--no-config", "--no-plugins", "--no-log"])
        .current_dir(&dir)
        .env("HOME", &dir)
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("ARANG_PROFILE", "embedded")
        .output()
        .expect("run ar --check with ARANG_PROFILE");
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("profile embedded"),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );

    let output = Command::new(env!("CARGO_BIN_EXE_ar"))
        .args(["--check", "--profile", "unknown"])
        .current_dir(&dir)
        .output()
        .expect("run ar --check --profile unknown");
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("unknown build profile"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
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
