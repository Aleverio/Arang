//! Phase 6: the public Lua surface is an explicit stability contract.
//!
//! Removing or renaming any entry below is a breaking API change and must be
//! accompanied by an `arang.api_version` bump and a migration note. Additions
//! are allowed without a version bump; this test only checks presence.

use std::path::PathBuf;

use arang_lua::{api::API_VERSION, Host, HostOptions};
use mlua::{Table, Value};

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

fn arang_table(host: &Host) -> Table {
    host.lua()
        .globals()
        .get("arang")
        .expect("arang global exists")
}

fn assert_value_type(host: &Host, namespace: Option<&str>, name: &str, expected: &str) {
    let arang = arang_table(host);
    let target = match namespace {
        Some(namespace) => arang
            .get::<Table>(namespace)
            .unwrap_or_else(|_| panic!("arang.{namespace} table is missing")),
        None => arang,
    };
    let value: Value = target
        .get(name)
        .unwrap_or_else(|_| panic!("{} is missing", qualified(namespace, name)));
    assert_eq!(
        value.type_name(),
        expected,
        "{} must be a {expected}",
        qualified(namespace, name)
    );
}

fn qualified(namespace: Option<&str>, name: &str) -> String {
    match namespace {
        Some(namespace) => format!("arang.{namespace}.{name}"),
        None => format!("arang.{name}"),
    }
}

fn assert_functions(host: &Host, namespace: Option<&str>, names: &[&str]) {
    for name in names {
        assert_value_type(host, namespace, name, "function");
    }
}

fn assert_tables(host: &Host, names: &[&str]) {
    for name in names {
        assert_value_type(host, None, name, "table");
    }
}

#[test]
fn api_version_and_runtime_version_are_stable_values() {
    let mut host = host();
    let arang = arang_table(&host);
    assert_eq!(
        arang.get::<i64>("api_version").expect("api_version"),
        API_VERSION as i64
    );
    assert_eq!(
        arang.get::<String>("version").expect("version"),
        env!("CARGO_PKG_VERSION")
    );
    host.eval("assert(arang.api_version == 1, \"stable API contract\")")
        .expect("api_version remains 1");
}

#[test]
fn root_surface_keeps_all_published_bindings() {
    let host = host();
    assert_tables(
        &host,
        &[
            "editor", "buffer", "fs", "key", "cmd", "command", "module", "ui", "log", "cap", "bus",
            "config",
        ],
    );
    assert_functions(
        &host,
        None,
        &[
            "on",
            "off",
            "emit",
            "on_owned",
            "on_typed",
            "off_typed",
            "emit_custom",
            "unsubscribe",
            "unsubscribe_all",
        ],
    );
}

#[test]
fn namespace_surfaces_keep_all_published_functions() {
    let host = host();
    assert_functions(
        &host,
        Some("editor"),
        &[
            "quit",
            "message",
            "clear_message",
            "redraw",
            "buffer_count",
            "profile",
            "budget",
            "option",
            "options",
            "pending",
            "selection",
            "set_selection",
            "clear_selection",
            "clipboard",
            "cwd",
        ],
    );
    assert_functions(
        &host,
        Some("buffer"),
        &[
            "new",
            "list",
            "current",
            "next",
            "prev",
            "focus",
            "close",
            "open",
            "reload",
            "save",
            "info",
            "name",
            "path",
            "filetype",
            "set_filetype",
            "modified",
            "line_count",
            "line",
            "lines",
            "set_lines",
            "set_line",
            "text",
            "cursor",
            "set_cursor",
            "move",
            "insert",
            "insert_at",
            "delete",
            "delete_back",
            "delete_char",
            "delete_line",
            "undo",
            "redo",
            "transaction",
        ],
    );
    assert_functions(
        &host,
        Some("fs"),
        &[
            "read", "write", "exists", "is_dir", "list", "walk", "mkdir", "cwd", "abs", "chdir",
        ],
    );
    assert_functions(
        &host,
        Some("key"),
        &[
            "bind", "unbind", "is_bound", "maps", "clear", "reset", "use", "current", "pending",
        ],
    );
    assert_functions(
        &host,
        Some("cmd"),
        &[
            "register",
            "run",
            "exists",
            "remove",
            "list",
            "describe",
            "list_descriptors",
        ],
    );
    assert_value_type(&host, Some("module"), "schema", "string");
    assert_functions(
        &host,
        Some("module"),
        &[
            "load", "activate", "suspend", "resume", "unload", "cleanup", "owner", "state", "list",
            "profile",
        ],
    );
    assert_functions(
        &host,
        Some("ui"),
        &[
            "statusline",
            "gutter",
            "cmdline",
            "highlight",
            "overlay",
            "remove_overlay",
            "prompt",
            "prompt_info",
            "cancel_prompt",
            "size",
            "redraw",
        ],
    );
    assert_functions(
        &host,
        Some("log"),
        &["info", "warn", "error", "debug", "file"],
    );
    assert_functions(
        &host,
        Some("cap"),
        &[
            "current",
            "has",
            "require",
            "grant",
            "revoke",
            "declare",
            "with_owner",
        ],
    );
    assert_functions(
        &host,
        Some("bus"),
        &["list", "matching", "suspend", "resume"],
    );
}

#[test]
fn additive_aliases_keep_the_legacy_names() {
    let mut host = host();
    host.eval(
        r#"
        assert(arang.cmd.register ~= nil and arang.command.register ~= nil)
        assert(arang.cmd.run ~= nil and arang.command.run ~= nil)
        assert(arang.off ~= nil and arang.unsubscribe ~= nil)
        assert(arang.config.runtime ~= nil)
        "#,
    )
    .expect("legacy names remain available");
    assert!(host.load_errors().is_empty(), "{:?}", host.load_errors());
}
