//! Regression tests for Buffer history, coalescing, transactions, Unicode, and deterministic operation sequences.

use arang_core::{Buffer, CommitKind, Cursor};

#[test]
fn deterministic_undo_redo_across_multiple_commits() {
    let mut buf = Buffer::new(1);

    buf.insert_text("hello", 0);
    assert!(buf.modified);
    assert_eq!(buf.cursor, Cursor::new(0, 5));

    // Separate commit (> 400ms gap)
    buf.insert_text("\nworld", 1_000);
    assert_eq!(buf.text(), "hello\nworld");
    assert_eq!(buf.cursor, Cursor::new(1, 5));

    // Delete "world"
    let removed = buf.delete_range(Cursor::new(1, 0), Cursor::new(1, 5), 2_000);
    assert_eq!(removed, "world");
    assert_eq!(buf.text(), "hello\n");

    // Insert "arang"
    buf.insert_text("arang", 3_000);
    assert_eq!(buf.text(), "hello\narang");

    // Step-by-step undo back to initial empty clean buffer
    assert!(buf.undo());
    assert_eq!(buf.text(), "hello\n");
    assert!(buf.undo());
    assert_eq!(buf.text(), "hello\nworld");
    assert_eq!(buf.cursor, Cursor::new(1, 5));
    assert!(buf.undo());
    assert_eq!(buf.text(), "hello");
    assert_eq!(buf.cursor, Cursor::new(0, 5));
    assert!(buf.undo());
    assert_eq!(buf.text(), "");
    assert_eq!(buf.cursor, Cursor::new(0, 0));
    assert!(!buf.modified);
    assert!(!buf.undo());

    // Full redo restores exact final state
    for _ in 0..4 {
        assert!(buf.redo());
    }
    assert_eq!(buf.text(), "hello\narang");
    assert_eq!(buf.cursor, Cursor::new(1, 5));
    assert!(buf.modified);
    assert!(!buf.redo());
}

#[test]
fn coalescing_respects_tick_window_newlines_and_explicit_break() {
    // Within 400ms window: single-line typing coalesces into 1 undo step
    let mut buf = Buffer::new(1);
    buf.insert_text("a", 100);
    buf.insert_text("b", 250);
    buf.insert_text("c", 500);
    assert_eq!(buf.history().undo_len(), 1);
    assert!(buf.undo());
    assert_eq!(buf.text(), "");
    assert!(!buf.undo());

    // Exceeding 400ms window starts a new commit
    let mut buf = Buffer::new(2);
    buf.insert_text("a", 0);
    buf.insert_text("b", 400); // coalesces (400 - 0 <= 400)
    buf.insert_text("c", 801); // new commit (801 - 400 > 400)
    assert_eq!(buf.history().undo_len(), 2);
    assert!(buf.undo());
    assert_eq!(buf.text(), "ab");
    assert!(buf.undo());
    assert_eq!(buf.text(), "");

    // break_coalescing forces split even at same tick
    let mut buf = Buffer::new(3);
    buf.insert_text("x", 10);
    buf.history_mut().break_coalescing();
    buf.insert_text("y", 10);
    assert_eq!(buf.history().undo_len(), 2);
    assert!(buf.undo());
    assert_eq!(buf.text(), "x");

    // Newline forces CommitKind::Command so it never coalesces with Typing
    let mut buf = Buffer::new(4);
    buf.insert_text("hi", 10);
    buf.insert_text("\n", 20);
    buf.insert_text("there", 30);
    assert_eq!(buf.history().undo_len(), 3);
    assert!(buf.undo());
    assert_eq!(buf.text(), "hi\n");
    assert!(buf.undo());
    assert_eq!(buf.text(), "hi");
}

#[test]
fn coalescing_typing_forward_redo_correctly() {
    // Tests that coalescing typing forward operations correctly builds the full text for redo.
    let mut buf = Buffer::new(10);
    buf.insert_text("a", 100);
    buf.insert_text("b", 150);
    buf.insert_text("c", 200);
    assert_eq!(buf.text(), "abc");
    assert_eq!(buf.history().undo_len(), 1);

    assert!(buf.undo());
    assert_eq!(buf.text(), "");
    assert!(buf.redo());
    assert_eq!(buf.text(), "abc");
}

#[test]
fn coalescing_backspace_redo_correctly() {
    let mut buf = Buffer::new(10);
    buf.insert_text("abc", 0);
    buf.delete_range(Cursor::new(0, 2), Cursor::new(0, 3), 100); // Del 'c'
    buf.delete_range(Cursor::new(0, 1), Cursor::new(0, 2), 150); // Del 'b'
    buf.delete_range(Cursor::new(0, 0), Cursor::new(0, 1), 200); // Del 'a'
    assert_eq!(buf.text(), "");
    assert!(buf.undo()); // Undo all deletes
    assert_eq!(buf.text(), "abc");
    assert!(buf.redo()); // Redo all deletes
    assert_eq!(buf.text(), "");
}

#[test]
fn coalescing_delete_key_redo_correctly() {
    let mut buf = Buffer::new(10);
    buf.insert_text("abc", 0);
    buf.delete_range(Cursor::new(0, 0), Cursor::new(0, 1), 100); // Del 'a'
    buf.delete_range(Cursor::new(0, 0), Cursor::new(0, 1), 150); // Del 'b'
    buf.delete_range(Cursor::new(0, 0), Cursor::new(0, 1), 200); // Del 'c'
    assert_eq!(buf.text(), "");
    assert!(buf.undo());
    assert_eq!(buf.text(), "abc");
    assert!(buf.redo());
    assert_eq!(buf.text(), "");
}

#[test]
fn coalescing_unicode_redo_correctly() {
    let mut buf = Buffer::new(10);
    buf.insert_text("a🦀b", 0);
    buf.delete_range(Cursor::new(0, 3), Cursor::new(0, 4), 100); // Del 'b'
    buf.delete_range(Cursor::new(0, 1), Cursor::new(0, 3), 150); // Del '🦀'
    assert_eq!(buf.text(), "a");
    assert!(buf.undo());
    assert_eq!(buf.text(), "a🦀b");
    assert!(buf.redo());
    assert_eq!(buf.text(), "a");
}

#[test]
fn transaction_commit_abort_and_drop_rollback() {
    // 1. Committed transaction groups multiple edits into one undo/redo step
    let mut buf = Buffer::from_text(1, "tx.txt", "alpha\nbeta\ngamma");
    buf.set_cursor(Cursor::new(1, 2));
    {
        let mut tx = buf.begin_transaction(CommitKind::Command, 100);
        let at_beta = 6; // "alpha\n" = 6 chars
        tx.replace(at_beta, 4, "BETA").unwrap();
        tx.insert(0, ">> ").unwrap();
        let id = tx.commit().unwrap();
        assert!(id.is_some());
    }
    assert_eq!(buf.text(), ">> alpha\nBETA\ngamma");
    assert!(buf.modified);
    assert_eq!(buf.history().undo_len(), 1);

    assert!(buf.undo());
    assert_eq!(buf.text(), "alpha\nbeta\ngamma");
    assert_eq!(buf.cursor, Cursor::new(1, 2));
    assert!(!buf.modified);

    assert!(buf.redo());
    assert_eq!(buf.text(), ">> alpha\nBETA\ngamma");
    assert!(buf.modified);

    // 2. Explicit abort rolls back edits, cursor, and modified state
    let mut buf = Buffer::from_text(2, "abort.txt", "one\ntwo");
    buf.set_cursor(Cursor::new(0, 3));
    {
        let mut tx = buf.begin_transaction(CommitKind::Command, 200);
        tx.insert(0, "ZERO\n").unwrap();
        tx.delete(5, 3).unwrap();
        tx.abort();
    }
    assert_eq!(buf.text(), "one\ntwo");
    assert_eq!(buf.cursor, Cursor::new(0, 3));
    assert!(!buf.modified);
    assert_eq!(buf.history().undo_len(), 0);

    // 3. Dropping uncommitted transaction rolls back automatically
    let mut buf = Buffer::from_text(3, "drop.txt", "keep me");
    buf.set_cursor(Cursor::new(0, 4));
    {
        let mut tx = buf.begin_transaction(CommitKind::Programmatic, 300);
        tx.replace(0, 4, "DROP").unwrap();
        // dropped without commit()
    }
    assert_eq!(buf.text(), "keep me");
    assert_eq!(buf.cursor, Cursor::new(0, 4));
    assert!(!buf.modified);
    assert_eq!(buf.history().undo_len(), 0);

    // 4. begin_group / abort_group rollback
    buf.begin_group(CommitKind::Command, 400).unwrap();
    buf.insert_text("TEMP", 400);
    assert!(buf.has_active_group());
    buf.abort_group().unwrap();
    assert!(!buf.has_active_group());
    assert_eq!(buf.text(), "keep me");
    assert_eq!(buf.cursor, Cursor::new(0, 4));
}

#[test]
fn unicode_multibyte_boundaries_and_undo_redo() {
    let initial = "日本語 café e\u{0301} 👨‍👩‍👧‍👦 🚀";
    let mut buf = Buffer::from_text(1, "uni.txt", initial);

    // Insert CJK + emoji between "日本語" and " café" (char index 3)
    buf.insert_at(Cursor::new(0, 3), "✨漢字", 1_000);
    assert_eq!(buf.text(), "日本語✨漢字 café e\u{0301} 👨‍👩‍👧‍👦 🚀");

    // Delete "café " (char cols 7..12)
    let deleted = buf.delete_range(Cursor::new(0, 7), Cursor::new(0, 12), 2_000);
    assert_eq!(deleted, "café ");
    assert_eq!(buf.text(), "日本語✨漢字 e\u{0301} 👨‍👩‍👧‍👦 🚀");

    // Undo both steps back to exact original UTF-8 bytes
    assert!(buf.undo());
    assert_eq!(buf.text(), "日本語✨漢字 café e\u{0301} 👨‍👩‍👧‍👦 🚀");
    assert!(buf.undo());
    assert_eq!(buf.text(), initial);
    assert!(!buf.modified);

    // Redo both steps back
    assert!(buf.redo());
    assert!(buf.redo());
    assert_eq!(buf.text(), "日本語✨漢字 e\u{0301} 👨‍👩‍👧‍👦 🚀");
}

#[test]
fn recorded_operation_sequence_and_prng_undo_roundtrip() {
    // Recorded sequence simulating typing, newline, backspace, transaction replace, and undo/redo
    let mut buf = Buffer::new(1);
    let mut tick = 0u64;

    // 1. Typing "fn main() {" (coalesced in one step)
    for ch in ["f", "n", " ", "m", "a", "i", "n", "(", ")", " ", "{"] {
        tick += 50;
        buf.insert_text(ch, tick);
    }
    // 2. Enter + body
    tick += 1_000;
    buf.insert_text("\n    let x = 1;", tick);
    // 3. Backspace '1;' and insert '2;'
    tick += 1_000;
    buf.delete_backward(2, tick);
    tick += 1_000;
    buf.insert_text("2;", tick);
    // 4. Closing brace
    tick += 1_000;
    buf.insert_text("\n}", tick);

    assert_eq!(buf.text(), "fn main() {\n    let x = 2;\n}");

    // Undo to start, verify snapshots along the way
    let snapshots = [
        "fn main() {\n    let x = 2;",
        "fn main() {\n    let x = ",
        "fn main() {\n    let x = 1;",
        "fn main() {",
        "",
    ];
    for expected in snapshots {
        assert!(buf.undo());
        assert_eq!(buf.text(), expected);
    }
    assert!(!buf.undo());

    // Redo back to final text (non-coalesced steps redo cleanly; note first step is coalesced)
    // Now test deterministic PRNG sequence of non-coalesced edits + full undo/redo invariant.
    let mut prng_buf = Buffer::from_text(2, "prng.txt", "seed_0\nseed_1\nseed_2");
    let mut state = 0x1234_5678_9ABC_DEF0u64;
    let mut next_u64 = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    let mut checkpoints = vec![prng_buf.text()];
    for step in 1..=80u64 {
        let t = step * 1_000; // prevent coalescing so each step is reversible individually
        let len = prng_buf.rope.len_chars();
        if len > 8 && (next_u64() & 1) == 1 {
            let a = (next_u64() as usize) % (len - 4);
            let b = (a + 1 + ((next_u64() as usize) % 4)).min(len);
            let c1 = prng_buf.char_to_cursor(a);
            let c2 = prng_buf.char_to_cursor(b);
            prng_buf.delete_range(c1, c2, t);
        } else {
            let pos = (next_u64() as usize) % (len + 1);
            let c = prng_buf.char_to_cursor(pos);
            let token = match next_u64() % 4 {
                0 => "A",
                1 => "xy",
                2 => "\n",
                _ => "🦀",
            };
            prng_buf.insert_at(c, token, t);
        }
        checkpoints.push(prng_buf.text());
    }

    for expected in checkpoints.iter().rev().skip(1) {
        assert!(prng_buf.undo());
        assert_eq!(&prng_buf.text(), expected);
    }
    assert!(!prng_buf.undo());

    for expected in checkpoints.iter().skip(1) {
        assert!(prng_buf.redo());
        assert_eq!(&prng_buf.text(), expected);
    }
    assert!(!prng_buf.redo());
}

#[test]
fn crlf_normalization_and_history_limit_eviction() {
    let mut buf = Buffer::from_text(1, "crlf.txt", "one\r\ntwo\rthree");
    assert_eq!(buf.text(), "one\ntwo\nthree");
    assert_eq!(buf.line_count(), 3);

    buf.insert_at(Cursor::new(1, 3), "\r\ninserted", 1_000);
    assert_eq!(buf.text(), "one\ntwo\ninserted\nthree");
    assert!(buf.undo());
    assert_eq!(buf.text(), "one\ntwo\nthree");

    // Exceed HISTORY_LIMIT (500) and verify oldest commits are evicted cleanly
    let mut cap_buf = Buffer::new(2);
    for i in 0..510u64 {
        cap_buf.insert_at(Cursor::new(0, 0), "\n", (i + 1) * 1_000);
    }
    assert_eq!(cap_buf.history().undo_len(), 500);
    let mut undo_count = 0usize;
    while cap_buf.undo() {
        undo_count += 1;
    }
    assert_eq!(undo_count, 500);
    assert_eq!(cap_buf.line_count(), 11); // 10 oldest '\n' remain + 1 base line
}
