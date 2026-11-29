//! Phase 3: buffer reload must go through the injected PAL filesystem and
//! preserve unsaved edits unless the caller explicitly forces it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use arang_core::{Clock, Editor, Fs};

struct MemoryFs {
    files: RefCell<HashMap<PathBuf, Vec<u8>>>,
}

impl MemoryFs {
    fn new(files: HashMap<PathBuf, Vec<u8>>) -> Self {
        Self {
            files: RefCell::new(files),
        }
    }
}

impl Fs for MemoryFs {
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.files.borrow().get(path).cloned().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, path.display().to_string())
        })
    }

    fn write(&self, path: &Path, contents: &[u8]) -> std::io::Result<()> {
        self.files
            .borrow_mut()
            .insert(path.to_path_buf(), contents.to_vec());
        Ok(())
    }

    fn exists(&self, path: &Path) -> bool {
        self.files.borrow().contains_key(path)
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now_ms(&self) -> u64 {
        0
    }
}

fn editor_with(path: &Path, contents: &str) -> Editor {
    let mut files = HashMap::new();
    files.insert(path.to_path_buf(), contents.as_bytes().to_vec());
    let mut editor = Editor::with(
        path.parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf(),
        Box::new(MemoryFs::new(files)),
        Box::new(FixedClock),
    );
    editor.open_path(path).expect("open seeded file");
    editor
}

#[test]
fn reload_uses_injected_fs_and_guards_unsaved_edits() {
    let path = PathBuf::from("/work/note.txt");
    let mut editor = editor_with(&path, "disk text");

    assert_eq!(editor.text(None).expect("text"), "disk text");
    editor
        .replace_text(None, "local edit")
        .expect("replace text");
    assert!(editor.active_buffer().modified);

    assert!(!editor
        .reload_buffer(editor.active_id(), false)
        .expect("guarded reload"));
    assert_eq!(editor.text(None).expect("text"), "local edit");
    assert!(editor.active_buffer().modified);

    assert!(editor
        .reload_buffer(editor.active_id(), true)
        .expect("forced reload"));
    assert_eq!(editor.text(None).expect("text"), "disk text");
    assert!(!editor.active_buffer().modified);
}

#[test]
fn reload_requires_an_associated_path() {
    let mut editor = Editor::new();
    let id = editor.new_buffer(None);
    let error = editor.reload_buffer(id, false).expect_err("no path");
    assert!(error.to_string().contains("no file path"), "{error}");
}
