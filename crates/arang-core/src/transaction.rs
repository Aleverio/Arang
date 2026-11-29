//! Transaction and history primitives for atomic buffer edits.
//!
//! History stores inverse operations (not full rope snapshots) for normal edits.
//! Snapshots are kept only for explicit baseline/reset/checkpoint cases.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::buffer::Cursor;
use crate::pal::Clock;
use crate::Result;

pub type Offset = usize;
pub type Tick = u64;
pub type CommitId = u64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    Insert {
        at: Offset,
        text: Arc<str>,
    },
    Delete {
        at: Offset,
        len: Offset,
    },
    Replace {
        at: Offset,
        len: Offset,
        text: Arc<str>,
    },
    SetText {
        text: Arc<str>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedOperation {
    pub forward: Operation,
    pub inverse: Operation,
    pub cursor_before: Cursor,
    pub cursor_after: Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommitKind {
    Typing,
    Command,
    Programmatic,
    Checkpoint,
}

#[derive(Clone, Debug)]
pub struct Commit {
    pub id: CommitId,
    pub kind: CommitKind,
    pub ops: Vec<AppliedOperation>,
    pub cursor_before: Cursor,
    pub cursor_after: Cursor,
    pub modified_before: bool,
    pub modified_after: bool,
    pub tick: Tick,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub text: Arc<str>,
    pub cursor: Cursor,
    pub modified: bool,
    pub version: u64,
}

pub struct History {
    undo: VecDeque<Commit>,
    redo: VecDeque<Commit>,
    limit: usize,
    next_id: CommitId,
    last_kind: Option<CommitKind>,
    last_tick: Option<Tick>,
    coalesce_ticks: Tick,
}

impl History {
    pub fn new(limit: usize, coalesce_ticks: Tick) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: VecDeque::new(),
            limit: limit.max(1),
            next_id: 1,
            last_kind: None,
            last_tick: None,
            coalesce_ticks,
        }
    }

    pub fn with_clock_limit(_clock: &dyn Clock, limit: usize, coalesce_ticks: Tick) -> Self {
        Self::new(limit, coalesce_ticks)
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.last_kind = None;
        self.last_tick = None;
    }

    /// Change the retained undo-entry limit, trimming old entries immediately.
    /// Used by build profiles to bound memory on constrained targets.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit.max(1);
        while self.undo.len() > self.limit {
            self.undo.pop_front();
        }
        while self.redo.len() > self.limit {
            self.redo.pop_front();
        }
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn last_commit_id(&self) -> Option<CommitId> {
        self.undo.back().map(|c| c.id)
    }

    fn should_coalesce(&self, kind: CommitKind, tick: Tick) -> bool {
        kind == CommitKind::Typing
            && self.last_kind == Some(CommitKind::Typing)
            && self
                .last_tick
                .is_some_and(|last| tick.saturating_sub(last) <= self.coalesce_ticks)
    }

    pub fn push_commit(&mut self, mut commit: Commit) {
        let coalesce = self.should_coalesce(commit.kind, commit.tick)
            && commit.ops.len() == 1
            && self
                .undo
                .back()
                .is_some_and(|last| last.kind == CommitKind::Typing && last.ops.len() == 1);
        if coalesce {
            if let Some(last) = self.undo.back_mut() {
                // Merge: keep last's inverse/cursor_before/modified_before, take new forward/cursor_after.
                if let (Some(last_op), Some(new_op)) = (last.ops.first_mut(), commit.ops.pop()) {
                    last_op.forward = merge_typing_forward(&last_op.forward, &new_op.forward);
                    last_op.inverse = merge_typing_inverse(&last_op.inverse, &new_op.inverse);
                    last_op.cursor_after = new_op.cursor_after;
                    last.cursor_after = commit.cursor_after;
                    last.modified_after = commit.modified_after;
                    last.tick = commit.tick;
                    self.redo.clear();
                    self.last_kind = Some(CommitKind::Typing);
                    self.last_tick = Some(commit.tick);
                    return;
                }
            }
        }

        commit.id = self.next_id;
        self.next_id += 1;
        self.last_kind = Some(commit.kind);
        self.last_tick = Some(commit.tick);
        self.undo.push_back(commit);
        while self.undo.len() > self.limit {
            self.undo.pop_front();
        }
        self.redo.clear();
    }

    pub fn push_undo(&mut self, commit: Commit) {
        self.undo.push_back(commit);
        while self.undo.len() > self.limit {
            self.undo.pop_front();
        }
    }

    pub fn pop_undo(&mut self) -> Option<Commit> {
        let commit = self.undo.pop_back()?;
        self.last_kind = None;
        self.last_tick = None;
        Some(commit)
    }

    pub fn pop_redo(&mut self) -> Option<Commit> {
        let commit = self.redo.pop_back()?;
        self.last_kind = None;
        self.last_tick = None;
        Some(commit)
    }

    pub fn push_redo(&mut self, commit: Commit) {
        self.redo.push_back(commit);
        while self.redo.len() > self.limit {
            self.redo.pop_front();
        }
    }

    pub fn break_coalescing(&mut self) {
        self.last_kind = None;
        self.last_tick = None;
    }
}

fn merge_typing_inverse(old_inverse: &Operation, new_inverse: &Operation) -> Operation {
    match (old_inverse, new_inverse) {
        // Forward typing: inserts at growing offsets -> inverse deletes merge at start.
        (Operation::Delete { at: a1, len: l1 }, Operation::Delete { at: a2, len: l2 })
            if *a1 == *a2 =>
        {
            Operation::Delete {
                at: *a1,
                len: *l1 + *l2,
            }
        }
        (Operation::Delete { at: a1, len: l1 }, Operation::Delete { at: a2, len: l2 })
            if a1.saturating_add(*l1) == *a2 =>
        {
            Operation::Delete {
                at: *a1,
                len: l1.saturating_add(*l2),
            }
        }
        // Backspace: deletes move left, inverses are inserts at decreasing offsets.
        (Operation::Insert { at: a1, text: t1 }, Operation::Insert { at: a2, text: t2 })
            if a2.saturating_add(t2.chars().count()) == *a1 =>
        {
            let mut s = String::with_capacity(t2.len() + t1.len());
            s.push_str(t2);
            s.push_str(t1);
            Operation::Insert {
                at: *a2,
                text: Arc::from(s),
            }
        }
        // Forward delete at same position: inverses insert at same offset.
        (Operation::Insert { at: a1, text: t1 }, Operation::Insert { at: a2, text: t2 })
            if *a1 == *a2 =>
        {
            let mut s = String::with_capacity(t1.len() + t2.len());
            s.push_str(t1);
            s.push_str(t2);
            Operation::Insert {
                at: *a1,
                text: Arc::from(s),
            }
        }
        _ => new_inverse.clone(),
    }
}

fn merge_typing_forward(old_forward: &Operation, new_forward: &Operation) -> Operation {
    match (old_forward, new_forward) {
        // Insert grow (forward)
        (Operation::Insert { at: a1, text: t1 }, Operation::Insert { at: a2, text: t2 })
            if a1.saturating_add(t1.chars().count()) == *a2 =>
        {
            let mut s = String::with_capacity(t1.len() + t2.len());
            s.push_str(t1);
            s.push_str(t2);
            Operation::Insert {
                at: *a1,
                text: Arc::from(s),
            }
        }
        // Delete same-offset
        (Operation::Delete { at: a1, len: l1 }, Operation::Delete { at: a2, len: l2 })
            if *a1 == *a2 =>
        {
            Operation::Delete {
                at: *a1,
                len: *l1 + *l2,
            }
        }
        // Delete forward
        (Operation::Delete { at: a1, len: l1 }, Operation::Delete { at: a2, len: l2 })
            if a1.saturating_add(*l1) == *a2 =>
        {
            Operation::Delete {
                at: *a1,
                len: l1.saturating_add(*l2),
            }
        }
        // Delete backward/backspace
        (Operation::Delete { at: a1, len: l1 }, Operation::Delete { at: a2, len: l2 })
            if a2.saturating_add(*l2) == *a1 =>
        {
            Operation::Delete {
                at: *a2,
                len: l1.saturating_add(*l2),
            }
        }
        _ => new_forward.clone(),
    }
}

/// A grouped edit on a buffer. All operations committed together become one undo step.
pub struct Transaction<'a> {
    buffer: &'a mut crate::buffer::Buffer,
    kind: CommitKind,
    tick: Tick,
    ops: Vec<AppliedOperation>,
    cursor_before: Cursor,
    modified_before: bool,
    committed: bool,
}

impl<'a> Transaction<'a> {
    pub fn new(buffer: &'a mut crate::buffer::Buffer, kind: CommitKind, tick: Tick) -> Self {
        let cursor_before = buffer.cursor;
        let modified_before = buffer.modified;
        Self {
            buffer,
            kind,
            tick,
            ops: Vec::new(),
            cursor_before,
            modified_before,
            committed: false,
        }
    }

    pub fn kind(&self) -> CommitKind {
        self.kind
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    pub fn insert(&mut self, at: Offset, text: &str) -> Result<()> {
        let op = self.buffer.apply_insert_op(at, text)?;
        self.ops.push(op);
        Ok(())
    }

    pub fn delete(&mut self, at: Offset, len: Offset) -> Result<String> {
        let (op, removed) = self.buffer.apply_delete_op(at, len)?;
        self.ops.push(op);
        Ok(removed)
    }

    pub fn replace(&mut self, at: Offset, len: Offset, text: &str) -> Result<String> {
        let (op, removed) = self.buffer.apply_replace_op(at, len, text)?;
        self.ops.push(op);
        Ok(removed)
    }

    pub fn commit(mut self) -> Result<Option<CommitId>> {
        self.committed = true;
        if self.ops.is_empty() {
            return Ok(None);
        }
        let cursor_after = self.buffer.cursor;
        let modified_after = self.buffer.modified;
        let commit = Commit {
            id: 0,
            kind: self.kind,
            ops: std::mem::take(&mut self.ops),
            cursor_before: self.cursor_before,
            cursor_after,
            modified_before: self.modified_before,
            modified_after,
            tick: self.tick,
        };
        let id = self.buffer.push_commit(commit);
        Ok(Some(id))
    }

    pub fn abort(mut self) {
        self.rollback();
        self.committed = true;
    }

    fn rollback(&mut self) {
        for op in self.ops.iter().rev() {
            let _ = self.buffer.apply_inverse(&op.inverse);
        }
        self.buffer.cursor = self.buffer.clamp_cursor(self.cursor_before);
        self.buffer.modified = self.modified_before;
        self.ops.clear();
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if !self.committed {
            self.rollback();
        }
    }
}
