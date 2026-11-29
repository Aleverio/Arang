//! Phase 3: the Lua file workflow must be usable end to end without a TUI.

use std::fs;
use std::path::{Path, PathBuf};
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
    let dir = std::env::temp_dir().join(format!(
        "arang-file-workflow-{tag}-{}-{nanos}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn set_path(host: &Host, key: &str, path: &Path) {
    host.lua()
        .globals()
        .set(key, path.to_string_lossy().to_string())
        .expect("set path global");
}

#[test]
fn open_edit_reload_and_save_as() {
    let dir = temp_dir("roundtrip");
    let path = dir.join("note.txt");
    fs::write(&path, "disk text\n").expect("seed file");

    let mut lua_host = host();
    set_path(&lua_host, "note_path", &path);
    lua_host
        .eval(
            r#"
            arang.buffer.open(note_path)
            assert(arang.buffer.line(1) == "disk text")
            arang.buffer.set_lines({"local edit"})
            assert(arang.buffer.modified(), "edit marks buffer dirty")
            assert(arang.buffer.reload(nil, false) == false, "dirty reload is guarded")
            assert(arang.buffer.reload(nil, true) == true, "forced reload succeeds")
            assert(arang.buffer.line(1) == "disk text")
            assert(not arang.buffer.modified(), "reload marks buffer clean")
            "#,
        )
        .expect("reload workflow");

    fs::write(&path, "disk changed\n").expect("change file on disk");
    lua_host
        .eval(
            r#"
            assert(arang.buffer.reload() == true)
            assert(arang.buffer.line(1) == "disk changed")
            arang.buffer.set_lines({"disk changed", "extra"})
            "#,
        )
        .expect("reload after external change");

    let copy = dir.join("copy.txt");
    set_path(&lua_host, "copy_path", &copy);
    lua_host
        .eval(
            r#"
            local saved = arang.buffer.save(nil, copy_path)
            assert(saved == copy_path)
            assert(not arang.buffer.modified())
            "#,
        )
        .expect("save active buffer to a new path");

    assert_eq!(
        fs::read_to_string(&copy).expect("read copy"),
        "disk changed\nextra\n"
    );
    assert!(
        lua_host.load_errors().is_empty(),
        "{:?}",
        lua_host.load_errors()
    );
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn save_with_path_string_associates_the_buffer() {
    let dir = temp_dir("saveas");
    let target = dir.join("created.txt");
    let mut lua_host = host();
    set_path(&lua_host, "target_path", &target);

    lua_host
        .eval(
            r#"
            arang.buffer.set_lines({"created from Lua"})
            assert(arang.buffer.save(target_path) == target_path)
            assert(arang.buffer.path() == target_path)
            "#,
        )
        .expect("save to a new path");

    assert_eq!(
        fs::read_to_string(&target).expect("read created file"),
        "created from Lua\n"
    );
    fs::remove_dir_all(&dir).ok();
}

#[test]
fn default_runtime_commands_are_registered() {
    let mut lua_host = host();
    lua_host
        .eval(
            r#"
            for _, name in ipairs({
                "editor.save",
                "editor.save_as",
                "editor.reload",
                "editor.buffers",
                "editor.quit",
            }) do
                assert(arang.cmd.exists(name), "missing command " .. name)
            end
            "#,
        )
        .expect("commands registered");
    assert!(
        lua_host.load_errors().is_empty(),
        "{:?}",
        lua_host.load_errors()
    );
}
