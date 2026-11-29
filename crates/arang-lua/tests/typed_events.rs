//! P1D typed event + command descriptor bridge tests.
//!
//! Verifies: typed core events reach Lua subscribers un-faked, legacy
//! `arang.on`/`arang.off` keep working, `unsubscribe_all(owner)` cleans up
//! hooks + commands, and `CommandDescriptor` discovery/capability metadata.

use std::path::PathBuf;

use arang_core::Event;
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

// ----------------------------------------------------------- typed events

#[test]
fn typed_core_event_is_delivered_to_lua_subscriber() {
    let mut host = host();
    host.eval(
        r#"
        typed_seen = {}
        arang.on_typed("buffer:change", function(ev)
          typed_seen[#typed_seen + 1] = {
            name = ev.name, id = ev.id, version = ev.version, origin = ev.origin,
          }
        end)
        "#,
    )
    .expect("register typed hook");

    host.emit_event(&Event::BufferChanged { id: 5, version: 9 })
        .expect("emit typed");

    host.eval(
        r#"
        assert(#typed_seen == 1, "typed event delivered exactly once")
        local e = typed_seen[1]
        assert(e.name == "buffer:change", "canonical name")
        assert(e.id == 5, "id field")
        assert(e.version == 9, "version field")
        assert(e.origin == "core", "core origin, not faked")
        "#,
    )
    .expect("typed payload assertions");
}

#[test]
fn typed_event_does_not_double_deliver_to_string_hooks() {
    let mut host = host();
    host.eval(
        r#"
        string_seen = 0
        typed_seen = 0
        arang.on("buffer:change", function() string_seen = string_seen + 1 end)
        arang.on_typed("buffer:change", function() typed_seen = typed_seen + 1 end)
        "#,
    )
    .expect("register hooks");

    host.emit_event(&Event::BufferChanged { id: 1, version: 1 })
        .expect("emit typed");

    // string hooks are NOT triggered by the typed channel (no behaviour change)
    host.eval(
        "assert(string_seen == 0, 'string hook untouched by typed emit'); assert(typed_seen == 1)",
    )
    .expect("no cross-talk");
}

#[test]
fn typed_mode_changed_and_command_and_custom_events() {
    let mut host = host();
    host.eval(
        r#"
        seen = {}
        arang.on_typed("mode:change", function(ev) seen.mode = ev end)
        arang.on_typed("command", function(ev) seen.command = ev end)
        arang.on_typed("plugin.foo.ping", function(ev) seen.custom = ev end)
        "#,
    )
    .expect("register");

    host.emit_event(&Event::ModeChanged {
        from: Some("normal".into()),
        to: "insert".into(),
    })
    .expect("mode");
    host.emit_event(&Event::CommandExecuted {
        id: "arang.buffer.save".into(),
    })
    .expect("command");
    host.emit_event(&Event::custom("plugin.foo.ping", vec![arang_core::Value::Int(3)]).unwrap())
        .expect("custom");

    host.eval(
        r#"
        assert(seen.mode.name == "mode:change" and seen.mode.from == "normal" and seen.mode.to == "insert")
        assert(seen.command.name == "command" and seen.command.id == "arang.buffer.save")
        assert(seen.custom.name == "plugin.foo.ping" and seen.custom.payload[1] == 3 and seen.custom.origin == "custom")
        "#,
    )
    .expect("typed variants");
}

#[test]
fn custom_typed_event_rejects_core_names() {
    let mut host = host();
    // `arang.emit_custom` cannot forge a core event name on the typed channel.
    let result = host.eval(r#"arang.emit_custom("buffer:change", 1)"#);
    assert!(result.is_err(), "forging core event must be rejected");
    // nor the reserved arang namespace
    let result = host.eval(r#"arang.emit_custom("arang.buffer.save")"#);
    assert!(result.is_err(), "reserved namespace must be rejected");
    // nor un-namespaced names
    let result = host.eval(r#"arang.emit_custom("ping")"#);
    assert!(result.is_err(), "custom events must be namespaced");
}

// --------------------------------------------------------- legacy string API

#[test]
fn legacy_on_emit_off_still_work() {
    let mut host = host();
    host.eval(
        r#"
        hits = 0
        id = arang.on("my.event", function(a, b) hits = hits + (a or 0) + (b or 0) end)
        arang.emit("my.event", 1, 2)
        assert(hits == 3, "emit + on still work")
        arang.off(id)
        arang.emit("my.event", 10, 20)
        assert(hits == 3, "off removes subscription")
        "#,
    )
    .expect("legacy on/off/emit");
}

#[test]
fn legacy_emit_still_fakes_string_events_but_not_typed() {
    // Kept for compatibility: string `arang.emit` reaches string hooks.
    // It never reaches the typed channel.
    let mut host = host();
    host.eval(
        r#"
        string_seen = 0
        typed_seen = 0
        arang.on("x", function() string_seen = string_seen + 1 end)
        arang.on_typed("x", function() typed_seen = typed_seen + 1 end)
        arang.emit("x")
        assert(string_seen == 1)
        assert(typed_seen == 0)
        "#,
    )
    .expect("legacy emit unaffected");
}

// ------------------------------------------------------------ unsubscribe

#[test]
fn unsubscribe_all_cleans_owned_hooks_and_commands() {
    let mut host = host();
    host.eval(
        r#"
        owner = "plugin.demo"
        fired = { string_hook = 0, typed_hook = 0 }

        local sid = arang.on_owned("x.event", function() fired.string_hook = fired.string_hook + 1 end, owner)
        arang.on_typed("x.event", function() fired.typed_hook = fired.typed_hook + 1 end, { owner = owner })
        arang.on("x.event", function() fired.string_hook = fired.string_hook + 100 end)  -- global owner

        arang.cmd.register("plugin.demo.hello", function() end)
        -- note: cmd.register has no owner opt; owner is `current_owner`
        arang.cmd.register("plugin.demo.other", function() end)

        -- owned command registered under owner via __arang
        __arang.register_command("plugin.demo.owned", function() end, nil, owner)
        __arang.current_owner = owner
        arang.cmd.register("plugin.demo.via_current", function() end)
        __arang.current_owner = nil

        assert(arang.cmd.exists("plugin.demo.hello"))
        assert(arang.cmd.exists("plugin.demo.owned"))
        assert(arang.cmd.exists("plugin.demo.via_current"))

        local removed = arang.unsubscribe_all(owner)
        assert(removed >= 3, "hooks + owned commands removed, got " .. tostring(removed))

        arang.emit("x.event")
        -- string hook from owner removed; global string hook (+100) still fires
        assert(fired.string_hook == 100, "owner string hook cleaned, got " .. tostring(fired.string_hook))
        "#,
    )
    .expect("unsubscribe_all string hooks");

    // typed hook from owner removed
    host.emit_event(&Event::custom("x.event", Vec::new()).unwrap())
        .expect("emit");
    host.eval("assert(fired.typed_hook == 0, 'owner typed hook cleaned')")
        .expect("typed cleaned");

    // owned commands removed
    host.eval(
        r#"
        assert(not arang.cmd.exists("plugin.demo.owned"), "owned command removed")
        assert(not arang.cmd.exists("plugin.demo.via_current"), "current_owner command removed")
        assert(arang.cmd.exists("plugin.demo.hello"), "unowned command kept")
        "#,
    )
    .expect("owned commands cleaned");
}

#[test]
fn host_unsubscribe_all_bridge() {
    let mut host = host();
    host.eval(
        r#"
        arang.on_owned("x", function() end, "mod.a")
        arang.on_typed("x", function() end, { owner = "mod.a" })
        __arang.register_command("mod.a.cmd", function() end, nil, "mod.a")
        "#,
    )
    .expect("register");
    let removed = host.unsubscribe_all("mod.a").expect("unsubscribe_all");
    assert!(removed >= 3, "removed {removed}");
}

// --------------------------------------------------- command descriptor

#[test]
fn command_descriptor_discovery_and_capability_metadata() {
    let mut host = host();
    host.eval(
        r#"
        arang.cmd.register("plugin.foo.lint", function() end, {
          title = "Lint buffer",
          description = "Jalankan linter pada buffer aktif",
          category = "Plugin: foo",
          aliases = { "check" },
          keywords = { "lint", "format" },
          hidden = false,
          when = "buffer:active",
          args_schema = {
            { name = "path", type = "string", required = true, description = "target" },
            { name = "fix", type = "boolean", required = false, default = false },
          },
          capability = { mode = "all", capabilities = { "fs.read", "buffer.edit" } },
        })
        "#,
    )
    .expect("register with descriptor");

    host.eval(
        r#"
        local d = arang.cmd.describe("plugin.foo.lint")
        assert(d ~= nil, "describe returns descriptor")
        assert(d.id == "plugin.foo.lint")
        assert(d.title == "Lint buffer")
        assert(d.description == "Jalankan linter pada buffer aktif")
        assert(d.category == "Plugin: foo")
        assert(d.aliases[1] == "check")
        assert(d.keywords[1] == "lint" and d.keywords[2] == "format")
        assert(d.hidden == false)
        assert(d.when == "buffer:active")
        assert(d.source ~= nil and d.source ~= "", "source/owner recorded")

        -- args schema
        assert(#d.args_schema == 2)
        assert(d.args_schema[1].name == "path" and d.args_schema[1].type == "string" and d.args_schema[1].required == true)
        assert(d.args_schema[2].name == "fix" and d.args_schema[2].type == "bool" and d.args_schema[2].required == false)
        assert(d.args_schema[2].default == false)

        -- capability requirement metadata (A3 names; NOT enforced)
        assert(d.capability ~= nil)
        assert(d.capability.mode == "all", "capability mode")
        assert(#d.capability.capabilities == 2)
        assert(d.capability.capabilities[1] == "fs.read")
        assert(d.capability.capabilities[2] == "buffer.edit")

        -- discovery list includes it
        local found = false
        for _, item in ipairs(arang.cmd.list_descriptors()) do
          if item.id == "plugin.foo.lint" then found = true end
        end
        assert(found, "list_descriptors includes registered command")

        -- legacy `cmd.list` still returns names only
        local names = arang.cmd.list()
        assert(type(names) == "table")

        -- unknown command -> nil
        assert(arang.cmd.describe("nope.nope") == nil)
        "#,
    )
    .expect("descriptor metadata");
}

#[test]
fn command_descriptor_defaults_and_capability_shorthand() {
    let mut host = host();
    host.eval(
        r#"
        arang.cmd.register("plugin.foo.simple", function() end)   -- old 2-arg form
        local d = arang.cmd.describe("plugin.foo.simple")
        assert(d.id == "plugin.foo.simple")
        assert(d.title == "plugin.foo.simple", "title defaults to id")
        assert(#d.args_schema == 0)
        assert(d.capability.mode == "none" and #d.capability.capabilities == 0, "no capability")
        assert(d.hidden == false)
        assert(type(d.aliases) == "table" and type(d.keywords) == "table")

        arang.cmd.register("plugin.foo.writes", function() end, { capability = "fs.write" })
        local w = arang.cmd.describe("plugin.foo.writes")
        assert(w.capability.mode == "all" and w.capability.capabilities[1] == "fs.write", "string capability shorthand")

        arang.cmd.register("plugin.foo.any", function() end, { capability = { mode = "any", capabilities = { "fs.read", "shell.exec" } } })
        local a = arang.cmd.describe("plugin.foo.any")
        assert(a.capability.mode == "any" and #a.capability.capabilities == 2)
        "#,
    )
    .expect("descriptor defaults");
}

#[test]
fn legacy_cmd_register_run_exists_remove_unaffected() {
    let mut host = host();
    host.eval(
        r#"
        ran = false
        arang.cmd.register("plain.name", function() ran = true end)
        assert(arang.cmd.exists("plain.name"))
        arang.cmd.run("plain.name")
        assert(ran)
        arang.cmd.remove("plain.name")
        assert(not arang.cmd.exists("plain.name"))
        assert(arang.cmd.describe("plain.name") == nil)
        "#,
    )
    .expect("legacy cmd API");
}
