//! P2C2: Lua command bridge tests.
//!
//! `arang.cmd.register` must record descriptors in the core `CommandRegistry`;
//! discovery, duplicate detection, argument validation, and capability checks
//! must come from that registry while Lua keeps the callable functions.

use std::path::PathBuf;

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

#[test]
fn registration_populates_core_registry_and_rejects_duplicates() {
    let mut host = host();
    let baseline = host.command_descriptor_count();
    host.eval(
        r#"
        ran = false
        arang.cmd.register("plugin.bridge.hello", function() ran = true end, {
          title = "Halo", description = "Perintah uji",
        })
        local d = arang.cmd.describe("plugin.bridge.hello")
        assert(d ~= nil, "describe from core registry")
        assert(d.id == "plugin.bridge.hello")
        assert(d.title == "Halo")
        assert(d.source == "global", "trusted global source recorded")
        local found = false
        for _, item in ipairs(arang.cmd.list_descriptors()) do
          if item.id == "plugin.bridge.hello" then found = true end
        end
        assert(found, "core list_descriptors includes command")
        "#,
    )
    .expect("register and discover");
    assert_eq!(host.command_descriptor_count(), baseline + 1);

    let error = host
        .eval(r#"arang.cmd.register("plugin.bridge.hello", function() end)"#)
        .expect_err("duplicate registration must be rejected");
    assert!(error.to_string().contains("already registered"), "{error}");
    assert_eq!(host.command_descriptor_count(), baseline + 1);
}

#[test]
fn core_registry_validates_args_and_authorizes_run() {
    let mut host = host();
    host.eval(
        r#"
        seen = nil
        arang.cmd.register("plugin.bridge.args", function(value) seen = value end, {
          args_schema = { { name = "value", type = "string", required = true } },
        })
        arang.cmd.register("plugin.bridge.loose", function(a, b) seen = tostring(a) .. tostring(b) end)
        "#,
    )
    .expect("register commands");

    let error = host
        .eval(r#"arang.cmd.run("plugin.bridge.args", 1)"#)
        .expect_err("wrong arg type must be rejected");
    assert!(error.to_string().contains("expects string"), "{error}");

    host.eval(
        r#"
        arang.cmd.run("plugin.bridge.args", "benar")
        assert(seen == "benar")
        -- empty schema keeps legacy behaviour: extra args are not rejected
        arang.cmd.run("plugin.bridge.loose", 1, 2, 3)
        assert(seen == "12", "only declared function params receive values")
        "#,
    )
    .expect("valid args and legacy extra args");

    host.eval(
        r#"arang.cmd.register("plugin.bridge.gated", function() end, { capability = "fs.read" })"#,
    )
    .expect("register gated command");
    let error = host
        .eval_as(
            "plugin.no_grants",
            r#"arang.cmd.run("plugin.bridge.gated")"#,
        )
        .expect_err("core authorization must reject missing capability");
    assert!(error.to_string().contains("lacks capability"), "{error}");
}

#[test]
fn unsubscribe_all_removes_core_descriptors_for_owner() {
    let mut host = host();
    host.eval(
        r#"
        __arang.register_command("plugin.bridge.owned", function() end, nil, "plugin.bridge")
        arang.cmd.register("plugin.bridge.global", function() end)
        "#,
    )
    .expect("register owned and global commands");
    let baseline = host.command_descriptor_count();
    assert!(baseline >= 2);

    let removed = host
        .unsubscribe_all("plugin.bridge")
        .expect("unsubscribe owner");
    assert!(removed >= 1, "owned command removed, got {removed}");
    assert_eq!(host.command_descriptor_count(), baseline - 1);

    host.eval(
        r#"
        assert(arang.cmd.describe("plugin.bridge.owned") == nil, "core descriptor removed")
        assert(arang.cmd.describe("plugin.bridge.global") ~= nil, "global command kept")
        "#,
    )
    .expect("owner cleanup assertions");
}
