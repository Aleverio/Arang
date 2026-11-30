//! Regression coverage for the Lua-driven editor shell: dashboard, file
//! explorer, shortcut menu, and their compact Ctrl-style bindings.

use std::path::PathBuf;

use arang_lua::render::DrawOp;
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

fn check(host: &mut Host, expression: &str) -> bool {
    host.eval(&format!(
        "arang.editor.option('tab_width', ({expression}) and 7 or 8)"
    ))
    .expect("eval condition");
    host.editor().borrow().option_int("tab_width", 4) == 7
}

fn frame(host: &mut Host) -> arang_lua::render::ViewData {
    host.prepare_view(96, 30)
}

fn status_text(host: &mut Host) -> String {
    frame(host)
        .statusline
        .iter()
        .map(|segment| segment.text.clone())
        .collect::<Vec<_>>()
        .join("|")
}

fn overlay(host: &mut Host) -> String {
    frame(host)
        .overlays
        .iter()
        .filter_map(|op| match op {
            DrawOp::Box {
                title: Some(title), ..
            } => Some(title.clone()),
            DrawOp::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("|")
}

#[test]
fn ui_shell_loads_without_errors() {
    let host = host();
    assert!(host.load_errors().is_empty(), "{:?}", host.load_errors());
    assert_eq!(host.keymaps().borrow().active(), "dashboard");
    assert_eq!(
        host.editor().borrow().option_string("mode").as_deref(),
        Some("normal")
    );
}

#[test]
fn dashboard_dismiss_restores_normal_input() {
    let mut host = host();
    host.handle_key("Esc").expect("dismiss dashboard");
    assert_eq!(host.keymaps().borrow().active(), "normal");
}

#[test]
fn ui_shell_registers_commands() {
    let mut host = host();
    for command in [
        "ui.shortcuts",
        "ui.explorer",
        "ui.explorer.toggle",
        "ui.goto_line",
        "ui.buffer.new",
        "ui.find",
        "ui.undo",
        "ui.redo",
    ] {
        assert!(
            check(&mut host, &format!("arang.cmd.exists(\"{command}\")")),
            "missing command: {command}"
        );
    }
}

#[test]
fn ui_shell_installs_compact_ctrl_bindings() {
    let mut host = host();
    for key in [
        "C-b", "C-f", "C-g", "C-k", "C-n", "C-o", "C-p", "C-q", "C-s", "C-w", "C-y", "C-z", "F1",
    ] {
        assert!(
            check(
                &mut host,
                &format!("arang.key.is_bound(\"normal\", \"{key}\")")
            ),
            "missing normal binding: {key}"
        );
    }
    for key in ["Up", "Down", "Enter", "Esc", "r", "."] {
        assert!(
            check(
                &mut host,
                &format!("arang.key.is_bound(\"explorer\", \"{key}\")")
            ),
            "missing explorer binding: {key}"
        );
    }
    assert!(check(
        &mut host,
        "arang.key.is_bound(\"shortcuts\", \"Enter\")"
    ));
    assert!(check(&mut host, "arang.key.is_bound(\"dashboard\", \"1\")"));
}

#[test]
fn shortcut_menu_opens_and_closes() {
    let mut host = host();
    host.handle_key("Esc").expect("dismiss dashboard");
    host.eval("arang.cmd.run(\"ui.shortcuts\")")
        .expect("open shortcut menu");
    assert_eq!(host.keymaps().borrow().active(), "shortcuts");
    host.handle_key("Esc").expect("close shortcut menu");
    assert_eq!(host.keymaps().borrow().active(), "normal");
}

#[test]
fn explorer_toggles_with_ctrl_b() {
    let mut host = host();
    host.handle_key("Esc").expect("dismiss dashboard");
    host.handle_key("C-b").expect("open explorer");
    assert_eq!(host.keymaps().borrow().active(), "explorer");
    host.handle_key("Esc").expect("close explorer");
    assert_eq!(host.keymaps().borrow().active(), "normal");
}

#[test]
fn dashboard_renders_as_a_lua_overlay() {
    let mut host = host();
    let frame = overlay(&mut host);
    assert!(frame.contains(" ARANG "), "{frame}");
    assert!(frame.contains("Open file"), "{frame}");
    assert!(status_text(&mut host).contains(" START "));
}

#[test]
fn shell_overlays_report_their_mode_in_the_statusline() {
    let mut host = host();
    host.handle_key("Esc").expect("dismiss dashboard");

    host.handle_key("C-b").expect("open explorer");
    let explorer = overlay(&mut host);
    assert!(explorer.contains(" EXPLORER "), "{explorer}");
    assert!(status_text(&mut host).contains(" TREE "));

    host.handle_key("Esc").expect("close explorer");
    host.eval("arang.cmd.run('ui.shortcuts')")
        .expect("open shortcut menu");
    let shortcuts = overlay(&mut host);
    assert!(shortcuts.contains(" SHORTCUTS "), "{shortcuts}");
    assert!(shortcuts.contains("Save the active buffer"), "{shortcuts}");
    assert!(status_text(&mut host).contains(" KEYS "));
}
