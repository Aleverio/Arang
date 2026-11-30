//! End-to-end tests for the default Lua runtime: load it, feed keys, assert on
//! the buffer. These exercise the same code path the TUI uses.

use std::fs;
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
    let mut host = Host::new(options).expect("runtime loads");
    host.handle_key("Esc").expect("dismiss startup dashboard");
    host
}

fn keys(host: &mut Host, sequence: &[&str]) {
    for key in sequence {
        host.handle_key(key)
            .unwrap_or_else(|error| panic!("key {key}: {error}"));
    }
}

fn lines(host: &Host) -> Vec<String> {
    let editor = host.editor();
    let editor = editor.borrow();
    let buffer = editor.active_buffer();
    (0..buffer.line_count()).map(|i| buffer.line(i)).collect()
}

fn set_lines(host: &mut Host, lines: &[&str]) {
    let text = lines.join("\n");
    host.editor()
        .borrow_mut()
        .replace_text(None, &text)
        .expect("set_lines");
    host.editor()
        .borrow_mut()
        .set_cursor_line_col(None, 0, 0)
        .unwrap();
}

#[test]
fn runtime_loads_cleanly() {
    let host = host();
    assert!(host.load_errors().is_empty(), "{:?}", host.load_errors());
    assert_eq!(host.keymaps().borrow().active(), "normal");
    assert_eq!(
        host.editor().borrow().option_string("mode").as_deref(),
        Some("normal")
    );
}

#[test]
fn insert_mode_edits_text() {
    let mut host = host();
    set_lines(&mut host, &[""]);
    keys(&mut host, &["i", "h", "e", "l", "l", "o", "Esc"]);
    assert_eq!(lines(&host), vec!["hello".to_string()]);
    assert_eq!(
        host.editor().borrow().option_string("mode").as_deref(),
        Some("normal")
    );
}

#[test]
fn insert_enter_and_backspace() {
    let mut host = host();
    set_lines(&mut host, &[""]);
    keys(
        &mut host,
        &["i", "a", "b", "Enter", "c", "BSpace", "d", "Esc"],
    );
    assert_eq!(lines(&host), vec!["ab".to_string(), "d".to_string()]);
}

#[test]
fn delete_line_then_paste() {
    let mut host = host();
    set_lines(&mut host, &["one", "two", "three"]);
    keys(&mut host, &["d", "d", "p"]);
    assert_eq!(
        lines(&host),
        vec!["two".to_string(), "one".to_string(), "three".to_string()]
    );
}

#[test]
fn operator_motion_deletes_word() {
    let mut host = host();
    set_lines(&mut host, &["one two three"]);
    keys(&mut host, &["d", "w"]);
    assert_eq!(lines(&host), vec!["two three".to_string()]);
}

#[test]
fn counts_repeat_motions() {
    let mut host = host();
    set_lines(&mut host, &["1", "2", "3", "4", "5"]);
    keys(&mut host, &["3", "j"]);
    let cursor = host.editor().borrow().cursor(None).unwrap();
    assert_eq!(cursor.line, 3);
}

#[test]
fn visual_mode_deletes_selection() {
    let mut host = host();
    set_lines(&mut host, &["abcdef"]);
    keys(&mut host, &["v", "l", "l", "d"]);
    assert_eq!(lines(&host), vec!["def".to_string()]);
}

#[test]
fn undo_restores_text() {
    let mut host = host();
    set_lines(&mut host, &["abc"]);
    keys(&mut host, &["x", "u"]);
    assert_eq!(lines(&host), vec!["abc".to_string()]);
}

#[test]
fn search_prompt_moves_cursor() {
    let mut host = host();
    set_lines(&mut host, &["alpha", "beta", "gamma"]);
    keys(&mut host, &["/", "b", "e", "t", "a", "Enter"]);
    let cursor = host.editor().borrow().cursor(None).unwrap();
    assert_eq!(cursor.line, 1);
    assert_eq!(cursor.col, 0);
}

#[test]
fn command_prompt_writes_file() {
    let mut host = host();
    let directory = std::env::temp_dir().join(format!("arang-write-{}", std::process::id()));
    let _ = fs::create_dir_all(&directory);
    let path = directory.join("out.txt");
    let _ = fs::remove_file(&path);

    set_lines(&mut host, &["hello"]);
    let mut sequence: Vec<String> = vec![":".into(), "w".into(), "Space".into()];
    for ch in path.to_string_lossy().chars() {
        sequence.push(ch.to_string());
    }
    sequence.push("Enter".into());
    let refs: Vec<&str> = sequence.iter().map(String::as_str).collect();
    keys(&mut host, &refs);

    assert_eq!(fs::read_to_string(&path).unwrap(), "hello\n");
    let _ = fs::remove_file(&path);
    let _ = fs::remove_dir(&directory);
}

#[test]
fn config_file_is_loaded() {
    let directory = std::env::temp_dir().join(format!("arang-config-{}", std::process::id()));
    let _ = fs::create_dir_all(&directory);
    let config = directory.join("init.lua");
    fs::write(&config, "arang.editor.option(\"tab_width\", 2)").unwrap();

    let mut options = HostOptions::new(runtime_dir());
    options.config_file = Some(config);
    options.plugin_dir = None;
    options.log_path = None;
    let host = Host::new(options).expect("runtime and config load");

    assert!(host.load_errors().is_empty(), "{:?}", host.load_errors());
    assert_eq!(host.editor().borrow().option_int("tab_width", 4), 2);
    let _ = fs::remove_file(directory.join("init.lua"));
    let _ = fs::remove_dir(&directory);
}

#[test]
fn buffer_transaction_groups_edits() {
    let mut host = host();
    set_lines(&mut host, &["abc"]);
    host.eval(
        r#"
        arang.buffer.transaction(function()
            arang.buffer.set_line(1, "xyz")
            arang.buffer.insert_at(1, 4, "!")
        end)
    "#,
    )
    .expect("transaction");
    assert_eq!(lines(&host), vec!["xyz!".to_string()]);
    keys(&mut host, &["u"]);
    assert_eq!(lines(&host), vec!["abc".to_string()]);
}

#[test]
fn buffer_transaction_error_rolls_back() {
    let mut host = host();
    set_lines(&mut host, &["abc"]);
    let err = host.eval(
        r#"
        arang.buffer.transaction(function()
            arang.buffer.set_line(1, "xyz")
            error("boom")
        end)
    "#,
    );
    assert!(err.is_err());
    assert_eq!(lines(&host), vec!["abc".to_string()]);
}

#[test]
fn recorded_key_sequence_edit_undo_redo() {
    let mut host = host();
    set_lines(&mut host, &["alpha beta", "gamma", "delta"]);
    keys(&mut host, &["d", "d"]);
    assert_eq!(lines(&host), vec!["gamma".to_string(), "delta".to_string()]);
    keys(&mut host, &["u"]);
    assert_eq!(
        lines(&host),
        vec![
            "alpha beta".to_string(),
            "gamma".to_string(),
            "delta".to_string(),
        ]
    );
    keys(&mut host, &["C-r"]);
    assert_eq!(lines(&host), vec!["gamma".to_string(), "delta".to_string()]);
    keys(&mut host, &["u", "i", "!", "Esc"]);
    assert_eq!(
        lines(&host),
        vec![
            "!alpha beta".to_string(),
            "gamma".to_string(),
            "delta".to_string(),
        ]
    );
    keys(&mut host, &["u"]);
    assert_eq!(
        lines(&host),
        vec![
            "alpha beta".to_string(),
            "gamma".to_string(),
            "delta".to_string(),
        ]
    );
}
