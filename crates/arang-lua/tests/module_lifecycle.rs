//! Phase 4: manifest-backed module lifecycle through the Lua API.
//!
//! The core registry owns validation and state; this test proves that the Lua
//! host calls hooks under the module owner, grants requested capabilities, and
//! removes owner-tagged resources on suspend/unload.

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

const MANIFEST: &str = r#"
function __test_manifest(id)
  return {
    schema = "arang/module-manifest/v0",
    module = {
      id = id, name = "Notes", version = "1.0.0", kind = "plugin",
      entry = "init.lua", license = "MIT",
    },
    api = { contract = "lua-api-v0", min_host = "0.1.0", max_host = "<0.2.0", lua = "5.4" },
    capabilities = { requested = {
      "command.register", "event.subscribe:*", "ui.overlay",
    } },
    compatibility = { profiles = { "full" }, platforms = { "linux" } },
    lifecycle = {
      on_load = "M.on_load", on_activate = "M.on_activate",
      on_suspend = "M.on_suspend", on_resume = "M.on_resume",
      on_unload = "M.on_unload",
    },
    provides = {
      commands = { ["notes.toggle"] = { args = {}, capability = "command.register" } },
      events = { ["notes:tick"] = { args = {} } },
    },
  }
end
"#;

fn owned_count(lua_host: &mut Host, owner: &str) -> usize {
    lua_host
        .eval(&format!(
            r#"
            __owned = 0
            for _, entry in ipairs(__arang.hooks) do
              if entry.owner == "{owner}" then __owned = __owned + 1 end
            end
            for _, entry in ipairs(__arang.typed_hooks) do
              if entry.owner == "{owner}" then __owned = __owned + 1 end
            end
            for _, entry in ipairs(__arang.overlays) do
              if entry.owner == "{owner}" then __owned = __owned + 1 end
            end
            for name, meta in pairs(__arang.command_meta) do
              if meta.source == "{owner}" then __owned = __owned + 1 end
            end
            "#
        ))
        .expect("count owned resources");
    lua_host
        .lua()
        .globals()
        .get::<i64>("__owned")
        .expect("integer count") as usize
}

#[test]
fn load_validates_manifest_and_rejects_community_callers() {
    let mut lua_host = host();
    lua_host.eval(MANIFEST).expect("manifest helper");

    lua_host
        .eval(
            r#"
            __manifest = __test_manifest("com.example.notes")
            assert(arang.module.load(__manifest) == "module.com.example.notes")
            assert(arang.module.state("com.example.notes") == "loaded")
            assert(arang.module.owner("com.example.notes") == "module.com.example.notes")
            local listed = arang.module.list()
            assert(#listed == 1 and listed[1].id == "com.example.notes")
            "#,
        )
        .expect("load manifest");

    let error = lua_host
        .eval(r#"__manifest.schema = "wrong"; arang.module.load(__manifest)"#)
        .expect_err("schema is validated");
    assert!(error.to_string().contains("schema"), "{error}");

    let error = lua_host
        .eval(r#"arang.module.load(__test_manifest("arang.syntax"))"#)
        .expect_err("official prefix is reserved");
    assert!(error.to_string().contains("reserved"), "{error}");

    let error = lua_host
        .eval(
            r#"
            local bad = __test_manifest("com.example.notes")
            bad.extra = true
            arang.module.load(bad)
            "#,
        )
        .expect_err("unknown fields are rejected");
    assert!(error.to_string().contains("unknown field"), "{error}");

    let error = lua_host
        .eval_as(
            "plugin.community",
            r#"arang.module.load(__test_manifest("com.example.community"))"#,
        )
        .expect_err("community owners cannot load modules");
    assert!(
        error.to_string().contains("capability management denied"),
        "{error}"
    );
}

#[test]
fn lifecycle_installs_and_removes_owner_resources() {
    let mut lua_host = host();
    lua_host.eval(MANIFEST).expect("manifest helper");
    lua_host
        .eval(
            r#"
            arang.module.load(__test_manifest("com.example.notes"))
            __hooks = {
              on_load = function() end,
              on_activate = function()
                arang.cmd.register("notes.toggle", function() end)
                arang.on("notes:tick", function() end)
                arang.ui.overlay(function() end)
              end,
              on_suspend = function() end,
              on_resume = function()
                arang.cmd.register("notes.toggle", function() end)
              end,
              on_unload = function() end,
            }
            assert(arang.module.activate("com.example.notes", __hooks) == true)
            assert(arang.module.state("com.example.notes") == "active")
            assert(arang.cmd.exists("notes.toggle"), "command installed by hook")
            "#,
        )
        .expect("activate module");
    assert_eq!(owned_count(&mut lua_host, "module.com.example.notes"), 3);

    lua_host
        .eval(
            r#"
            local removed = arang.module.suspend("com.example.notes", __hooks)
            assert(removed > 0, "cleanup reports removed resources")
            assert(arang.module.state("com.example.notes") == "suspended")
            assert(not arang.cmd.exists("notes.toggle"), "cleanup removed command")
            "#,
        )
        .expect("suspend module");
    assert_eq!(owned_count(&mut lua_host, "module.com.example.notes"), 0);

    lua_host
        .eval(
            r#"
            assert(arang.module.resume("com.example.notes", __hooks) == true)
            assert(arang.module.state("com.example.notes") == "active")
            assert(arang.cmd.exists("notes.toggle"), "on_resume reinstalls command")
            local removed = arang.module.unload("com.example.notes", __hooks)
            assert(removed > 0)
            assert(arang.module.state("com.example.notes") == "unloaded")
            assert(not arang.cmd.exists("notes.toggle"))
            "#,
        )
        .expect("resume and unload module");
    assert_eq!(owned_count(&mut lua_host, "module.com.example.notes"), 0);
    assert!(
        lua_host.load_errors().is_empty(),
        "{:?}",
        lua_host.load_errors()
    );
}

#[test]
fn failed_activation_rolls_back_and_releases_resources() {
    let mut lua_host = host();
    lua_host.eval(MANIFEST).expect("manifest helper");
    let error = lua_host
        .eval(
            r#"
            arang.module.load(__test_manifest("com.example.broken"))
            local hooks = {
              on_load = function() end,
              on_activate = function()
                arang.cmd.register("broken.command", function() end)
                error("boom")
              end,
              on_suspend = function() end,
              on_resume = function() end,
              on_unload = function() end,
            }
            arang.module.activate("com.example.broken", hooks)
            "#,
        )
        .expect_err("activation failure is reported");
    assert!(error.to_string().contains("boom"), "{error}");

    lua_host
        .eval(
            r#"
            assert(arang.module.state("com.example.broken") == "unloaded")
            assert(not arang.cmd.exists("broken.command"))
            "#,
        )
        .expect("rollback state");
    assert_eq!(owned_count(&mut lua_host, "module.com.example.broken"), 0);
}

#[test]
fn requested_event_grant_matches_namespaced_event() {
    let mut lua_host = host();
    lua_host.eval(MANIFEST).expect("manifest helper");
    lua_host
        .eval(
            r#"
            arang.module.load(__test_manifest("com.example.events"))
            local hooks = {
              on_load = function() end,
              on_activate = function()
                arang.on("com.example.events:tick", function() ticks = (ticks or 0) + 1 end)
              end,
              on_suspend = function() end,
              on_resume = function() end,
              on_unload = function() end,
            }
            arang.module.activate("com.example.events", hooks)
            "#,
        )
        .expect("activate event module");

    lua_host
        .eval(r#"arang.emit("com.example.events:tick")"#)
        .expect("emit namespaced event");
    lua_host
        .eval(r#"assert(ticks == 1, "namespaced event delivered")"#)
        .expect("event counter");
}
