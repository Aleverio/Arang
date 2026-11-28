//! Embed `runtime/` into the binary.
//!
//! The generated file contains `FILES: &[(&str, &[u8])]` with every runtime
//! file. At startup the binary materialises them into a content-addressed cache
//! directory so Lua's `require` and `loadfile` work normally.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let runtime = manifest.join("../../runtime");
    println!("cargo:rerun-if-changed={}", runtime.display());

    let mut files = Vec::new();
    collect(&runtime, &runtime, &mut files);
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut code = String::from("pub static FILES: &[(&str, &[u8])] = &[\n");
    for (relative, absolute) in files {
        code.push_str(&format!(
            "    ({:?}, include_bytes!({:?})),\n",
            relative,
            absolute.to_string_lossy()
        ));
    }
    code.push_str("];\n");

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::write(out.join("runtime_files.rs"), code).expect("write runtime_files.rs");
}

fn collect(root: &Path, directory: &Path, files: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.filter_map(|entry| entry.ok()) {
        let path = entry.path();
        if path.is_dir() {
            collect(root, &path, files);
        } else if path.is_file() {
            if let Ok(relative) = path.strip_prefix(root) {
                files.push((relative.to_string_lossy().replace('\\', "/"), path.clone()));
            }
        }
    }
}
