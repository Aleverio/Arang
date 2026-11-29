//! P2D: scoped filesystem capabilities confine `arang.fs` to granted roots.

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

fn temp_scope(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let parent = std::env::temp_dir().join(format!(
        "arang-fs-scope-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let root = parent.join("allowed");
    fs::create_dir_all(&root).expect("create scope root");
    fs::write(root.join("inside.txt"), "inside").expect("write inside file");
    fs::write(parent.join("outside.txt"), "outside").expect("write outside file");
    root
}

fn set_path(host: &Host, key: &str, path: &Path) {
    host.lua()
        .globals()
        .set(key, path.to_string_lossy().to_string())
        .expect("set path global");
}

fn escape_path(root: &Path) -> PathBuf {
    root.join("..").join("outside.txt")
}

#[test]
fn scoped_read_allows_inside_and_denies_parent_escape() {
    let root = temp_scope("read");
    let mut host = host();
    set_path(&host, "inside_path", &root.join("inside.txt"));
    set_path(&host, "escape_path", &escape_path(&root));
    host.grant_capability("plugin.scoped", &format!("fs.read:{}", root.display()))
        .expect("grant scoped read");

    host.eval_as(
        "plugin.scoped",
        r#"assert(arang.fs.read(inside_path) == "inside", "inside read allowed")"#,
    )
    .expect("scoped inside read");

    let error = host
        .eval_as("plugin.scoped", r#"arang.fs.read(escape_path)"#)
        .expect_err("parent escape must be denied");
    assert!(
        error.to_string().contains("capability denied: fs.read"),
        "{error}"
    );

    fs::remove_dir_all(root.parent().expect("parent")).ok();
}

#[test]
fn scoped_read_denies_symlink_escape() {
    #[cfg(not(unix))]
    return;

    let root = temp_scope("symlink");
    let outside = root.parent().expect("parent").join("outside.txt");
    let link = root.join("link.txt");
    std::os::unix::fs::symlink(&outside, &link).expect("create symlink");

    let mut host = host();
    set_path(&host, "link_path", &link);
    host.grant_capability("plugin.scoped", &format!("fs.read:{}", root.display()))
        .expect("grant scoped read");

    let error = host
        .eval_as("plugin.scoped", r#"arang.fs.read(link_path)"#)
        .expect_err("symlink escape must be denied");
    assert!(
        error.to_string().contains("capability denied: fs.read"),
        "{error}"
    );

    fs::remove_dir_all(root.parent().expect("parent")).ok();
}

#[test]
fn scoped_write_and_legacy_unscoped_read() {
    let root = temp_scope("write");
    let mut host = host();
    set_path(&host, "inside_path", &root.join("new.txt"));
    set_path(&host, "escape_path", &escape_path(&root));
    set_path(
        &host,
        "outside_path",
        &root.parent().expect("parent").join("outside.txt"),
    );
    host.grant_capability("plugin.writer", &format!("fs.write:{}", root.display()))
        .expect("grant scoped write");
    host.grant_capability("plugin.legacy", "fs.read")
        .expect("grant legacy unscoped read");

    host.eval_as(
        "plugin.writer",
        r#"assert(arang.fs.write(inside_path, "bar") == true)"#,
    )
    .expect("scoped inside write");
    assert_eq!(
        fs::read_to_string(root.join("new.txt")).expect("read written file"),
        "bar"
    );

    let error = host
        .eval_as("plugin.writer", r#"arang.fs.write(escape_path, "bad")"#)
        .expect_err("parent escape must be denied");
    assert!(
        error.to_string().contains("capability denied: fs.write"),
        "{error}"
    );

    host.eval_as(
        "plugin.legacy",
        r#"assert(arang.fs.read(outside_path) == "outside", "legacy capability unchanged")"#,
    )
    .expect("unscoped read still works");

    fs::remove_dir_all(root.parent().expect("parent")).ok();
}
