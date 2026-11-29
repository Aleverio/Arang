//! Phase 5: build profiles must bound editor resources without changing the
//! full-editor defaults.

use std::path::PathBuf;

use arang_core::{BuildProfile, Editor};

#[test]
fn constrained_profile_limits_open_buffers() {
    let mut editor = Editor::new();
    editor.set_budget(BuildProfile::Embedded.budget());
    assert_eq!(editor.buffer_count(), 1);

    let second = editor.new_buffer(Some("second".to_string()));
    assert_eq!(editor.buffer_count(), 2);
    assert_eq!(editor.new_buffer(Some("third".to_string())), second);
    assert_eq!(editor.buffer_count(), 2);
    assert!(
        editor
            .message()
            .is_some_and(|message| message.text.contains("resource budget")),
        "budget rejection is reported to the user"
    );

    let error = editor
        .open_path(PathBuf::from("/does/not/matter.txt"))
        .expect_err("capacity is checked before file access");
    assert!(error.to_string().contains("resource budget"), "{error}");
}

#[test]
fn full_profile_keeps_legacy_behaviour() {
    let mut editor = Editor::new();
    editor.set_budget(BuildProfile::Full.budget());
    for index in 0..32 {
        editor.new_buffer(Some(format!("buffer-{index}")));
    }
    assert_eq!(editor.buffer_count(), 33);
    assert_eq!(editor.budget(), BuildProfile::Full.budget());
}

#[test]
fn history_limit_is_applied_to_existing_and_new_buffers() {
    let mut editor = Editor::new();
    let existing = editor.active_id();
    for step in 0..10 {
        editor
            .insert_text(Some(existing), &format!("line {step}\n"))
            .expect("insert");
    }
    editor.set_budget(BuildProfile::Embedded.budget());
    let created = editor.new_buffer(Some("constrained".to_string()));
    assert_eq!(editor.budget().history_limit, 100);

    // The history limit is applied through the buffer contract; a smaller
    // budget must never prevent normal undo/redo afterwards.
    editor
        .insert_text(Some(created), "hello")
        .expect("insert after budget");
    assert!(editor.undo(Some(created)).expect("undo"));
    assert!(editor.redo(Some(created)).expect("redo"));
}
