//! P1E capability enforcement tests.
//!
//! Community owners start with zero capabilities; builtin/global owners keep
//! the legacy API. Grants come from the host bridge, cleanup from P1D's
//! `unsubscribe_all(owner)`.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use arang_lua::{Host, HostOptions};

fn runtime_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runtime")
}

fn host() -> Host {
    let mut options = HostOptions::new(runtime_dir());
    options.load_user_config = false;
    options.plugin_dir = None;
    options.log_path = None;
    Host::new(options).expect("runtime loads")
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    std::env::temp_dir().join(format!("arang-cap-{tag}-{}-{nanos}", std::process::id()))
}

#[test]
fn community_owner_without_grant_denies_fs_write_and_command_register() {
    let mut host = host();

    let error = host
        .eval_as(
            "plugin.community",
            r#"arang.fs.write("/tmp/arang-cap-denied.txt", "x")"#,
        )
        .expect_err("fs.write must be denied");
    assert!(
        error.to_string().contains("capability denied: fs.write"),
        "{error}"
    );

    let error = host
        .eval_as(
            "plugin.community",
            r#"arang.command.register("plugin.community.nope", function() end)"#,
        )
        .expect_err("command.register must be denied");
    assert!(
        error
            .to_string()
            .contains("capability denied: command.register"),
        "{error}"
    );

    host.eval(r#"assert(not arang.cmd.exists("plugin.community.nope"))"#)
        .expect("denied command was not registered");
    assert!(!host.has_capability("plugin.community", "fs.write").unwrap());
    assert!(host.has_capability("global", "fs.write").unwrap());
}

#[test]
fn community_owner_with_grants_can_use_the_api() {
    let mut host = host();
    let directory = temp_dir("grant");
    fs::create_dir_all(&directory).expect("create temp dir");
    let path = directory.join("out.txt");
    let _ = fs::remove_file(&path);
    host.lua()
        .globals()
        .set("target_path", path.to_string_lossy().to_string())
        .expect("set target path");

    for capability in [
        "fs.write",
        "buffer.edit",
        "command.register",
        "ui.overlay",
        "runtime.load",
        "event.emit:plugin.community.ping",
        "event.subscribe:plugin.community.ping",
    ] {
        assert_eq!(
            host.grant_capability("plugin.community", capability)
                .expect("grant"),
            1
        );
        assert!(host.has_capability("plugin.community", capability).unwrap());
    }

    host.eval_as(
        "plugin.community",
        r#"
        arang.fs.write(target_path, "allowed")
        arang.buffer.set_lines({"dari plugin"})
        arang.command.register("plugin.community.ping", function() called = true end, { title = "Ping" })
        assert(arang.cmd.exists("plugin.community.ping"))
        arang.cmd.run("plugin.community.ping")
        assert(called == true, "granted command runs")
        arang.emit_custom("plugin.community.ping", 7)
        local id = arang.ui.overlay(function() end)
        assert(id > 0, "granted overlay")
        arang.ui.remove_overlay(id)
        local chunk = load("return 40 + 2")
        assert(chunk() == 42, "granted runtime.load")
        "#,
    )
    .expect("granted owner can use the API");

    assert_eq!(fs::read_to_string(&path).unwrap(), "allowed");
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir(&directory);
}

#[test]
fn builtin_owner_keeps_legacy_behaviour() {
    let mut host = host();
    let directory = temp_dir("builtin");
    fs::create_dir_all(&directory).expect("create temp dir");
    let path = directory.join("builtin.txt");
    host.lua()
        .globals()
        .set("target_path", path.to_string_lossy().to_string())
        .expect("set target path");

    host.eval(
        r#"
        assert(arang.cap.current() == "global", "legacy owner is trusted")
        arang.fs.write(target_path, "builtin")
        arang.cmd.register("arang.test.ping", function() end)
        assert(arang.cmd.exists("arang.test.ping"))
        arang.emit_custom("plugin.builtin.ping", 1)
        local id = arang.ui.overlay(function() end)
        arang.ui.remove_overlay(id)
        assert(load("return 9")() == 9, "builtin runtime.load")
        arang.buffer.set_lines({"builtin"})
        "#,
    )
    .expect("builtin owner keeps all capabilities");
    assert_eq!(fs::read_to_string(&path).unwrap(), "builtin");

    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir(&directory);
}

#[test]
fn community_owner_cannot_self_grant_capabilities() {
    let mut host = host();
    let error = host
        .eval_as(
            "plugin.evil",
            r#"arang.cap.grant("plugin.evil", "fs.write")"#,
        )
        .expect_err("self-grant must be denied");
    assert!(
        error.to_string().contains("capability management denied"),
        "{error}"
    );
    assert!(!host.has_capability("plugin.evil", "fs.write").unwrap());
}

#[test]
fn unload_cleans_owned_hook_command_and_overlay() {
    let mut host = host();
    for capability in [
        "command.register",
        "ui.overlay",
        "event.subscribe:plugin.cleanup.tick",
    ] {
        host.grant_capability("plugin.cleanup", capability)
            .expect("grant");
    }

    host.eval(
        r#"
        baseline_hooks = #__arang.hooks
        baseline_overlays = #__arang.overlays
        baseline_typed = #__arang.typed_hooks
        "#,
    )
    .expect("record baseline");
    host.eval_as(
        "plugin.cleanup",
        r#"
        arang.on("plugin.cleanup.tick", function() end)
        arang.on_typed("plugin.cleanup.tick", function() end)
        arang.command.register("plugin.cleanup.cmd", function() end)
        arang.ui.overlay(function() end)
        "#,
    )
    .expect("register owned resources");

    host.eval(
        r#"
        assert(#__arang.hooks == baseline_hooks + 1, "string hook registered")
        assert(#__arang.overlays == baseline_overlays + 1, "overlay registered")
        assert(arang.cmd.exists("plugin.cleanup.cmd"))
        "#,
    )
    .expect("resources registered");
    let removed = host
        .unsubscribe_all("plugin.cleanup")
        .expect("unsubscribe_all");
    assert!(removed >= 4, "removed {removed}");

    host.eval(
        r#"
        assert(#__arang.hooks == baseline_hooks, "owned hook removed")
        assert(#__arang.typed_hooks == baseline_typed, "owned typed hook removed")
        assert(#__arang.overlays == baseline_overlays, "owned overlay removed")
        assert(not arang.cmd.exists("plugin.cleanup.cmd"), "owned command removed")
        "#,
    )
    .expect("resources cleaned");
}
