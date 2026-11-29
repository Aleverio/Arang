//! The `arang` Lua API. This is the contract plugins are written against.

use std::path::PathBuf;
use std::rc::Rc;

use arang_core::{Action, Cursor, MessageLevel, Value as CoreValue};
use mlua::{Function, Lua, Result, Table, Value, Variadic};

use crate::convert::{
    buffer_info, core_value, cursor_from_value, cursor_table, expect_string, runtime_error,
    segments, spans, style, to_lua,
};
use crate::shared::Shared;

pub fn install(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<()> {
    let arang = lua.create_table()?;
    arang.set("version", env!("CARGO_PKG_VERSION"))?;
    arang.set("api_version", 1)?;
    arang.set("editor", editor_api(lua, shared)?)?;
    arang.set("buffer", buffer_api(lua, shared)?)?;
    arang.set("fs", fs_api(lua)?)?;
    arang.set("key", key_api(lua, shared)?)?;
    arang.set("cmd", cmd_api(lua)?)?;
    arang.set("ui", ui_api(lua, shared)?)?;
    arang.set("log", log_api(lua, shared)?)?;

    arang.set(
        "on",
        lua.create_function(|lua, (event, f): (String, Function)| {
            let arang: Table = lua.globals().get("__arang")?;
            let add: Function = arang.get("add_hook")?;
            add.call::<i64>((event, f))
        })?,
    )?;
    arang.set(
        "off",
        lua.create_function(|lua, id: i64| {
            let arang: Table = lua.globals().get("__arang")?;
            let remove: Function = arang.get("remove_hook")?;
            remove.call::<()>(id)
        })?,
    )?;
    arang.set(
        "emit",
        lua.create_function(|lua, (event, args): (String, Variadic<Value>)| {
            emit(lua, &event, args.into_iter().collect())
        })?,
    )?;

    let config = lua.create_table()?;
    config.set(
        "dir",
        shared
            .config_dir
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
    )?;
    config.set(
        "file",
        shared
            .config_file
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
    )?;
    config.set("runtime", shared.runtime_dir.to_string_lossy().to_string())?;
    arang.set("config", config)?;

    lua.globals().set("arang", arang)?;
    Ok(())
}

// --------------------------------------------------------------------- utils

fn emit(lua: &Lua, event: &str, args: Vec<Value>) -> Result<()> {
    let arang: Table = lua.globals().get("__arang")?;
    let helper: Function = arang.get("emit_args")?;
    let table = lua.create_table()?;
    for (index, value) in args.into_iter().enumerate() {
        table.set(index + 1, value)?;
    }
    helper.call::<()>((event, table))
}

fn core_err(error: arang_core::Error) -> mlua::Error {
    runtime_error(error.to_string())
}

fn active_id(shared: &Shared) -> u64 {
    shared.editor.borrow().active_id()
}

fn id_or_active(shared: &Shared, id: Option<u64>) -> u64 {
    id.unwrap_or_else(|| active_id(shared))
}

fn value_to_text(value: Value) -> Result<String> {
    match value {
        Value::String(s) => Ok(s.to_string_lossy().to_string()),
        Value::Table(table) => {
            let mut lines = Vec::new();
            for item in table.sequence_values::<Value>() {
                lines.push(expect_string(item?, "line")?);
            }
            Ok(lines.join("\n"))
        }
        other => Err(runtime_error(format!(
            "expected text or a list of lines, got {}",
            other.type_name()
        ))),
    }
}

fn add_command(lua: &Lua, function: Function) -> Result<String> {
    let arang: Table = lua.globals().get("__arang")?;
    let helper: Function = arang.get("add_command")?;
    helper.call::<String>(function)
}

fn level_from(value: Option<String>) -> MessageLevel {
    match value.unwrap_or_default().to_ascii_lowercase().as_str() {
        "error" | "err" => MessageLevel::Error,
        "warn" | "warning" => MessageLevel::Warn,
        _ => MessageLevel::Info,
    }
}

// -------------------------------------------------------------------- editor

fn editor_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    let s = shared.clone();
    table.set(
        "quit",
        lua.create_function(move |_, code: Option<i32>| {
            s.editor.borrow_mut().quit(code.unwrap_or(0));
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "message",
        lua.create_function(move |_, (text, level): (Value, Option<String>)| {
            let text = expect_string(text, "message")?;
            s.editor.borrow_mut().set_message(text, level_from(level));
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "clear_message",
        lua.create_function(move |_, ()| {
            s.editor.borrow_mut().clear_message();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "redraw",
        lua.create_function(move |_, ()| {
            s.editor.borrow_mut().touch();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "buffer_count",
        lua.create_function(move |_, ()| Ok(s.editor.borrow().buffer_count() as i64))?,
    )?;

    let s = shared.clone();
    table.set(
        "option",
        lua.create_function(move |lua, (name, value): (String, Option<Value>)| {
            if let Some(value) = value {
                let value = core_value(value)?;
                s.editor.borrow_mut().set_option(name.clone(), value);
            }
            match s.editor.borrow().option(&name) {
                Some(value) => to_lua(lua, value),
                None => Ok(Value::Nil),
            }
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "options",
        lua.create_function(move |lua, ()| {
            let table = lua.create_table()?;
            for (name, value) in s.editor.borrow().options() {
                table.set(name.clone(), to_lua(lua, value)?)?;
            }
            Ok(table)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "pending",
        lua.create_function(move |_, ()| Ok(s.keymaps.borrow().pending()))?,
    )?;

    let s = shared.clone();
    table.set(
        "selection",
        lua.create_function(move |lua, ()| {
            let editor = s.editor.borrow();
            match editor.selection_range() {
                Some((start, end)) => {
                    let table = lua.create_table()?;
                    table.set("anchor", cursor_table(lua, start)?)?;
                    table.set("cursor", cursor_table(lua, end)?)?;
                    Ok(Value::Table(table))
                }
                None => Ok(Value::Nil),
            }
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "set_selection",
        lua.create_function(move |_, value: Value| {
            let anchor = cursor_from_value(value)?;
            s.editor.borrow_mut().set_selection(anchor);
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "clear_selection",
        lua.create_function(move |_, ()| {
            s.editor.borrow_mut().clear_selection();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "clipboard",
        lua.create_function(move |_, value: Option<String>| {
            if let Some(text) = value {
                s.editor.borrow_mut().set_clipboard(text);
            }
            Ok(s.editor.borrow().clipboard().to_string())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "cwd",
        lua.create_function(move |_, ()| Ok(s.editor.borrow().cwd.to_string_lossy().to_string()))?,
    )?;

    Ok(table)
}

// -------------------------------------------------------------------- buffer

fn buffer_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    let s = shared.clone();
    table.set(
        "new",
        lua.create_function(move |lua, opts: Option<Table>| {
            let (name, lines) = match &opts {
                Some(opts) => (
                    opts.get::<Option<String>>("name")?,
                    opts.get::<Option<Value>>("lines")?,
                ),
                None => (None, None),
            };
            let id = s.editor.borrow_mut().new_buffer(name);
            if let Some(lines) = lines {
                let text = value_to_text(lines)?;
                let mut editor = s.editor.borrow_mut();
                editor.replace_text(Some(id), &text).map_err(core_err)?;
                if let Some(buffer) = editor.buffer_mut(id) {
                    buffer.cursor = Cursor::default();
                    buffer.mark_clean();
                }
            }
            drop(opts);
            emit(lua, "buffer:open", vec![Value::Integer(id as i64)])?;
            Ok(id as i64)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "open",
        lua.create_function(move |lua, path: String| {
            let id = s
                .editor
                .borrow_mut()
                .open_or_create_path(&path)
                .map_err(core_err)?;
            emit(lua, "buffer:open", vec![Value::Integer(id as i64)])?;
            Ok(id as i64)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "save",
        lua.create_function(move |lua, (first, second): (Value, Option<String>)| {
            let (id, path) = match first {
                Value::Nil => (None, None),
                Value::Integer(id) => (Some(id as u64), second.map(PathBuf::from)),
                Value::String(path) => (
                    None,
                    Some(PathBuf::from(path.to_string_lossy().to_string())),
                ),
                other => {
                    return Err(runtime_error(format!(
                        "buffer.save expects an id or path, got {}",
                        other.type_name()
                    )))
                }
            };
            let saved = s.editor.borrow_mut().save(id, path).map_err(core_err)?;
            let buffer_id = id_or_active(&s, id);
            emit(
                lua,
                "buffer:save",
                vec![
                    Value::Integer(buffer_id as i64),
                    Value::String(lua.create_string(saved.to_string_lossy().as_bytes())?),
                ],
            )?;
            Ok(saved.to_string_lossy().to_string())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "close",
        lua.create_function(move |lua, (id, force): (Option<u64>, Option<bool>)| {
            let id = id_or_active(&s, id);
            let closed = s
                .editor
                .borrow_mut()
                .close_buffer(id, force.unwrap_or(false));
            if closed {
                emit(lua, "buffer:close", vec![Value::Integer(id as i64)])?;
            }
            Ok(closed)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "list",
        lua.create_function(move |lua, ()| {
            let editor = s.editor.borrow();
            let list = lua.create_table()?;
            for (index, buffer) in editor.buffers().iter().enumerate() {
                list.set(index + 1, buffer_info(lua, buffer)?)?;
            }
            Ok(list)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "info",
        lua.create_function(move |lua, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            match editor.buffer(id) {
                Some(buffer) => Ok(Value::Table(buffer_info(lua, buffer)?)),
                None => Ok(Value::Nil),
            }
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "current",
        lua.create_function(move |_, ()| Ok(active_id(&s) as i64))?,
    )?;

    let s = shared.clone();
    table.set(
        "focus",
        lua.create_function(move |_, id: u64| Ok(s.editor.borrow_mut().focus(id)))?,
    )?;

    let s = shared.clone();
    table.set(
        "next",
        lua.create_function(move |_, ()| Ok(s.editor.borrow_mut().cycle(1) as i64))?,
    )?;

    let s = shared.clone();
    table.set(
        "prev",
        lua.create_function(move |_, ()| Ok(s.editor.borrow_mut().cycle(-1) as i64))?,
    )?;

    let s = shared.clone();
    table.set(
        "lines",
        lua.create_function(move |lua, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let lines = s.editor.borrow().lines(Some(id)).map_err(core_err)?;
            let table = lua.create_table()?;
            for (index, line) in lines.into_iter().enumerate() {
                table.set(index + 1, line)?;
            }
            Ok(table)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "set_lines",
        lua.create_function(move |_, (first, second): (Value, Option<Value>)| {
            let (id, value) = match first {
                Value::Integer(id) => (Some(id as u64), second),
                Value::String(_) | Value::Table(_) => (None, Some(first)),
                other => {
                    return Err(runtime_error(format!(
                        "buffer.set_lines expects an id, string or table, got {}",
                        other.type_name()
                    )))
                }
            };
            let text = value_to_text(value.unwrap_or(Value::Nil))?;
            s.editor
                .borrow_mut()
                .replace_text(id, &text)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "line",
        lua.create_function(move |_, (number, id): (i64, Option<u64>)| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            let index = number.max(1) as usize - 1;
            Ok(buffer.line(index))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "set_line",
        lua.create_function(move |_, (number, text, id): (i64, String, Option<u64>)| {
            s.editor
                .borrow_mut()
                .set_line(id, number.max(1) as usize - 1, &text)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "line_count",
        lua.create_function(move |_, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            Ok(buffer.line_count() as i64)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "text",
        lua.create_function(move |_, id: Option<u64>| {
            s.editor.borrow().text(id).map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "insert",
        lua.create_function(move |_, (text, id): (String, Option<u64>)| {
            s.editor
                .borrow_mut()
                .insert_text(id, &text)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "insert_at",
        lua.create_function(
            move |_, (line, col, text, id): (i64, i64, String, Option<u64>)| {
                let at = Cursor::new(line.max(1) as usize - 1, col.max(1) as usize - 1);
                s.editor
                    .borrow_mut()
                    .insert_at(id, at, &text)
                    .map_err(core_err)
            },
        )?,
    )?;

    let s = shared.clone();
    table.set(
        "delete",
        lua.create_function(
            move |_,
                  (start_line, start_col, end_line, end_col, id): (
                i64,
                i64,
                i64,
                i64,
                Option<u64>,
            )| {
                let start = Cursor::new(
                    start_line.max(1) as usize - 1,
                    start_col.max(1) as usize - 1,
                );
                let end = Cursor::new(end_line.max(1) as usize - 1, end_col.max(1) as usize - 1);
                s.editor
                    .borrow_mut()
                    .delete_range(id, start, end)
                    .map_err(core_err)
            },
        )?,
    )?;

    let s = shared.clone();
    table.set(
        "cursor",
        lua.create_function(move |lua, id: Option<u64>| {
            let cursor = s.editor.borrow().cursor(id).map_err(core_err)?;
            Ok(Value::Table(cursor_table(lua, cursor)?))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "set_cursor",
        lua.create_function(move |lua, (line, col, id): (i64, i64, Option<u64>)| {
            let cursor = s
                .editor
                .borrow_mut()
                .set_cursor_line_col(id, line.max(1) as usize - 1, col.max(1) as usize - 1)
                .map_err(core_err)?;
            Ok(Value::Table(cursor_table(lua, cursor)?))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "move",
        lua.create_function(move |_, (dline, dcol, id): (i64, i64, Option<u64>)| {
            let mut editor = s.editor.borrow_mut();
            let current = editor.cursor(id).map_err(core_err)?;
            let line = (current.line as i64 + dline).max(0) as usize;
            let col = (current.col as i64 + dcol).max(0) as usize;
            editor
                .set_cursor_line_col(id, line, col)
                .map_err(core_err)?;
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "delete_char",
        lua.create_function(move |_, (count, id): (Option<i64>, Option<u64>)| {
            s.editor
                .borrow_mut()
                .delete_forward(id, count.unwrap_or(1).max(1) as usize)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "delete_back",
        lua.create_function(move |_, (count, id): (Option<i64>, Option<u64>)| {
            s.editor
                .borrow_mut()
                .delete_backward(id, count.unwrap_or(1).max(1) as usize)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "delete_line",
        lua.create_function(move |_, (line, id): (i64, Option<u64>)| {
            s.editor
                .borrow_mut()
                .delete_line(id, line.max(1) as usize - 1)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "undo",
        lua.create_function(move |_, id: Option<u64>| {
            s.editor.borrow_mut().undo(id).map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "redo",
        lua.create_function(move |_, id: Option<u64>| {
            s.editor.borrow_mut().redo(id).map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "name",
        lua.create_function(move |_, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            Ok(buffer.name.clone())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "path",
        lua.create_function(move |_, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            Ok(buffer
                .path
                .as_ref()
                .map(|path| path.to_string_lossy().to_string()))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "modified",
        lua.create_function(move |_, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            Ok(buffer.modified)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "filetype",
        lua.create_function(move |_, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            Ok(buffer.filetype.clone())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "set_filetype",
        lua.create_function(move |_, (filetype, id): (Option<String>, Option<u64>)| {
            let id = id_or_active(&s, id);
            let mut editor = s.editor.borrow_mut();
            let buffer = editor
                .buffer_mut(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            buffer.filetype = filetype;
            editor.touch();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "transaction",
        lua.create_function(move |_, (func, opts): (Function, Option<Table>)| {
            let kind = if let Some(opts) = opts {
                match opts.get::<Option<String>>("kind")?.as_deref() {
                    Some("typing") => arang_core::transaction::CommitKind::Typing,
                    Some("command") | None => arang_core::transaction::CommitKind::Command,
                    Some("programmatic") => arang_core::transaction::CommitKind::Programmatic,
                    Some("checkpoint") => arang_core::transaction::CommitKind::Checkpoint,
                    Some(other) => {
                        return Err(runtime_error(format!("unknown transaction kind: {other}")))
                    }
                }
            } else {
                arang_core::transaction::CommitKind::Command
            };

            let active = {
                let editor = s.editor.borrow();
                let id = editor.active_id();
                editor
                    .buffer(id)
                    .map(|b| b.has_active_group())
                    .unwrap_or(false)
            };
            if active {
                func.call::<()>(())?;
                return Ok(Value::Nil);
            }

            s.editor
                .borrow_mut()
                .begin_buffer_transaction(None, kind)
                .map_err(core_err)?;
            let call_result: mlua::Result<()> = func.call(());
            match call_result {
                Ok(()) => {
                    let id = s
                        .editor
                        .borrow_mut()
                        .commit_buffer_transaction(None)
                        .map_err(core_err)?;
                    Ok(id.map(|id| Value::Integer(id as i64)).unwrap_or(Value::Nil))
                }
                Err(err) => {
                    let _ = s.editor.borrow_mut().abort_buffer_transaction(None);
                    Err(err)
                }
            }
        })?,
    )?;

    Ok(table)
}

// ------------------------------------------------------------------------ fs

fn fs_api(lua: &Lua) -> Result<Table> {
    let table = lua.create_table()?;

    table.set(
        "read",
        lua.create_function(|_, path: String| {
            std::fs::read_to_string(&path)
                .map_err(|error| runtime_error(format!("{path}: {error}")))
        })?,
    )?;

    table.set(
        "write",
        lua.create_function(|_, (path, text): (String, String)| {
            std::fs::write(&path, text)
                .map(|_| true)
                .map_err(|error| runtime_error(format!("{path}: {error}")))
        })?,
    )?;

    table.set(
        "exists",
        lua.create_function(|_, path: String| Ok(std::path::Path::new(&path).exists()))?,
    )?;

    table.set(
        "is_dir",
        lua.create_function(|_, path: String| Ok(std::path::Path::new(&path).is_dir()))?,
    )?;

    table.set(
        "list",
        lua.create_function(|lua, path: String| {
            let mut entries: Vec<_> = std::fs::read_dir(&path)
                .map_err(|error| runtime_error(format!("{path}: {error}")))?
                .filter_map(|entry| entry.ok())
                .collect();
            entries.sort_by_key(|entry| entry.file_name());
            let list = lua.create_table()?;
            for (index, entry) in entries.into_iter().enumerate() {
                let item = lua.create_table()?;
                item.set("name", entry.file_name().to_string_lossy().to_string())?;
                item.set("path", entry.path().to_string_lossy().to_string())?;
                item.set("is_dir", entry.path().is_dir())?;
                list.set(index + 1, item)?;
            }
            Ok(list)
        })?,
    )?;

    table.set(
        "walk",
        lua.create_function(|lua, (root, opts): (Option<String>, Option<Table>)| {
            let root = root.unwrap_or_else(|| ".".to_string());
            let root_path = PathBuf::from(&root);
            let mut limit = 5000usize;
            let mut hidden = false;
            let mut dirs = false;
            let mut all = false;
            if let Some(opts) = opts {
                limit = opts.get::<Option<i64>>("limit")?.unwrap_or(5000).max(1) as usize;
                hidden = opts.get::<Option<bool>>("hidden")?.unwrap_or(false);
                dirs = opts.get::<Option<bool>>("dirs")?.unwrap_or(false);
                all = opts.get::<Option<bool>>("all")?.unwrap_or(false);
            }
            let mut found = Vec::new();
            let mut stack = vec![root_path.clone()];
            while let Some(directory) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&directory) else {
                    continue;
                };
                for entry in entries.filter_map(|entry| entry.ok()) {
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !hidden && name.starts_with('.') {
                        continue;
                    }
                    let is_dir = path.is_dir();
                    if is_dir {
                        if !all
                            && matches!(
                                name.as_str(),
                                "node_modules" | "target" | "__pycache__" | ".git" | ".hg"
                            )
                        {
                            continue;
                        }
                        if dirs {
                            if let Ok(relative) = path.strip_prefix(&root_path) {
                                found.push(format!(
                                    "{}/",
                                    relative.to_string_lossy().replace('\\', "/")
                                ));
                            }
                        }
                        stack.push(path);
                    } else if let Ok(relative) = path.strip_prefix(&root_path) {
                        found.push(relative.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            found.sort();
            found.truncate(limit);
            let list = lua.create_table()?;
            for (index, path) in found.into_iter().enumerate() {
                list.set(index + 1, path)?;
            }
            Ok(list)
        })?,
    )?;

    table.set(
        "cwd",
        lua.create_function(|_, ()| {
            Ok(std::env::current_dir()
                .map(|path| path.to_string_lossy().to_string())
                .unwrap_or_default())
        })?,
    )?;

    table.set(
        "chdir",
        lua.create_function(|_, path: String| {
            std::env::set_current_dir(&path)
                .map(|_| true)
                .map_err(|error| runtime_error(format!("{path}: {error}")))
        })?,
    )?;

    table.set(
        "mkdir",
        lua.create_function(|_, path: String| {
            std::fs::create_dir_all(&path)
                .map(|_| true)
                .map_err(|error| runtime_error(format!("{path}: {error}")))
        })?,
    )?;

    table.set(
        "abs",
        lua.create_function(|_, path: String| {
            let path = PathBuf::from(path);
            let absolute = if path.is_absolute() {
                path
            } else {
                std::env::current_dir()
                    .unwrap_or_else(|_| PathBuf::from("."))
                    .join(path)
            };
            Ok(absolute.to_string_lossy().to_string())
        })?,
    )?;

    Ok(table)
}

// ----------------------------------------------------------------------- key

fn key_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    let s = shared.clone();
    table.set(
        "bind",
        lua.create_function(
            move |lua, (map, lhs, rhs, args): (String, String, Value, Option<Table>)| {
                let args = match args {
                    Some(args) => {
                        let mut values = Vec::new();
                        for item in args.sequence_values::<Value>() {
                            values.push(expect_string(item?, "argument")?);
                        }
                        values
                    }
                    None => Vec::new(),
                };
                let action = match rhs {
                    Value::String(name) => {
                        Action::with_args(name.to_string_lossy().to_string(), args)
                    }
                    Value::Function(function) => {
                        Action::with_args(add_command(lua, function)?, args)
                    }
                    other => {
                        return Err(runtime_error(format!(
                            "binding target must be a command name or function, got {}",
                            other.type_name()
                        )))
                    }
                };
                Ok(s.keymaps.borrow_mut().bind(&map, &lhs, action))
            },
        )?,
    )?;

    let s = shared.clone();
    table.set(
        "unbind",
        lua.create_function(move |_, (map, lhs): (String, String)| {
            Ok(s.keymaps.borrow_mut().unbind(&map, &lhs))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "use",
        lua.create_function(move |_, map: String| {
            s.keymaps.borrow_mut().use_map(&map);
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "current",
        lua.create_function(move |_, ()| Ok(s.keymaps.borrow().active().to_string()))?,
    )?;

    let s = shared.clone();
    table.set(
        "pending",
        lua.create_function(move |_, ()| Ok(s.keymaps.borrow().pending()))?,
    )?;

    let s = shared.clone();
    table.set(
        "reset",
        lua.create_function(move |_, ()| {
            s.keymaps.borrow_mut().clear_pending();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "clear",
        lua.create_function(move |_, map: Option<String>| {
            let mut keymaps = s.keymaps.borrow_mut();
            match map {
                Some(map) => keymaps.clear_map(&map),
                None => keymaps.clear_all(),
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "is_bound",
        lua.create_function(move |_, (map, lhs): (String, String)| {
            Ok(s.keymaps.borrow().is_bound(&map, &lhs))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "maps",
        lua.create_function(move |lua, ()| {
            let keymaps = s.keymaps.borrow();
            let result = lua.create_table()?;
            for (map, bindings) in keymaps.maps() {
                let entries = lua.create_table()?;
                for (lhs, action) in bindings {
                    entries.set(lhs, action.name)?;
                }
                result.set(map, entries)?;
            }
            Ok(result)
        })?,
    )?;

    Ok(table)
}

// ----------------------------------------------------------------------- cmd

fn cmd_api(lua: &Lua) -> Result<Table> {
    let table = lua.create_table()?;

    table.set(
        "register",
        lua.create_function(|lua, (name, function): (String, Function)| {
            let arang: Table = lua.globals().get("__arang")?;
            let commands: Table = arang.get("commands")?;
            commands.set(name, function)?;
            Ok(true)
        })?,
    )?;

    table.set(
        "run",
        lua.create_function(|lua, (name, args): (String, Variadic<Value>)| {
            let arang: Table = lua.globals().get("__arang")?;
            let dispatch: Function = arang.get("dispatch")?;
            let table = lua.create_table()?;
            for (index, value) in args.into_iter().enumerate() {
                table.set(index + 1, value)?;
            }
            dispatch.call::<bool>((name, table))
        })?,
    )?;

    table.set(
        "exists",
        lua.create_function(|lua, name: String| {
            let arang: Table = lua.globals().get("__arang")?;
            let commands: Table = arang.get("commands")?;
            Ok(matches!(commands.get::<Value>(name)?, Value::Function(_)))
        })?,
    )?;

    table.set(
        "remove",
        lua.create_function(|lua, name: String| {
            let arang: Table = lua.globals().get("__arang")?;
            let commands: Table = arang.get("commands")?;
            commands.set(name, Value::Nil)?;
            Ok(())
        })?,
    )?;

    table.set(
        "list",
        lua.create_function(|lua, ()| {
            let arang: Table = lua.globals().get("__arang")?;
            let commands: Table = arang.get("commands")?;
            let list = lua.create_table()?;
            let mut names = Vec::new();
            for pair in commands.pairs::<String, Value>() {
                let (name, value) = pair?;
                if matches!(value, Value::Function(_)) {
                    names.push(name);
                }
            }
            names.sort();
            for (index, name) in names.into_iter().enumerate() {
                list.set(index + 1, name)?;
            }
            Ok(list)
        })?,
    )?;

    Ok(table)
}

// ------------------------------------------------------------------------ ui

fn ui_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    macro_rules! hook_setter {
        ($name:literal) => {{
            let function = lua.create_function(move |lua, value: Value| {
                let arang: Table = lua.globals().get("__arang")?;
                let ui: Table = arang.get("ui")?;
                match value {
                    Value::Function(function) => ui.set($name, function),
                    Value::Nil => ui.set($name, Value::Nil),
                    other => Err(runtime_error(format!(
                        "{} hook must be a function or nil, got {}",
                        $name,
                        other.type_name()
                    ))),
                }
            })?;
            table.set($name, function)?;
        }};
    }

    hook_setter!("statusline");
    hook_setter!("gutter");
    hook_setter!("cmdline");
    hook_setter!("highlight");

    table.set(
        "overlay",
        lua.create_function(|lua, function: Function| {
            let arang: Table = lua.globals().get("__arang")?;
            let add: Function = arang.get("add_overlay")?;
            add.call::<i64>(function)
        })?,
    )?;

    table.set(
        "remove_overlay",
        lua.create_function(|lua, id: i64| {
            let arang: Table = lua.globals().get("__arang")?;
            let remove: Function = arang.get("remove_overlay")?;
            remove.call::<()>(id)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "prompt",
        lua.create_function(move |lua, opts: Option<Table>| {
            let opts = match opts {
                Some(opts) => opts,
                None => lua.create_table()?,
            };
            let arang: Table = lua.globals().get("__arang")?;
            let next: Function = arang.get("next")?;
            let number: i64 = next.call(())?;
            let tag = format!("prompt_{number}");
            let prompts: Table = arang.get("prompts")?;
            let callbacks = lua.create_table()?;
            for key in ["on_submit", "on_cancel", "on_change"] {
                if let Value::Function(function) = opts.get::<Value>(key)? {
                    callbacks.set(key, function)?;
                }
            }
            prompts.set(tag.clone(), callbacks)?;
            let label = opts
                .get::<Option<String>>("label")?
                .unwrap_or_else(|| "> ".to_string());
            let initial = opts.get::<Option<String>>("initial")?.unwrap_or_default();
            s.editor
                .borrow_mut()
                .start_prompt(tag.clone(), label, initial);
            Ok(tag)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "prompt_info",
        lua.create_function(move |lua, ()| {
            let editor = s.editor.borrow();
            match editor.prompt() {
                Some(prompt) => {
                    let table = lua.create_table()?;
                    table.set("tag", prompt.tag.clone())?;
                    table.set("label", prompt.label.clone())?;
                    table.set("input", prompt.input.clone())?;
                    table.set("cursor", prompt.cursor as i64 + 1)?;
                    Ok(Value::Table(table))
                }
                None => Ok(Value::Nil),
            }
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "cancel_prompt",
        lua.create_function(move |_, ()| {
            s.editor.borrow_mut().cancel_prompt();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "size",
        lua.create_function(move |lua, ()| {
            let (width, height) = s.size.get();
            let table = lua.create_table()?;
            table.set("width", width)?;
            table.set("height", height)?;
            Ok(table)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "redraw",
        lua.create_function(move |_, ()| {
            s.editor.borrow_mut().touch();
            Ok(())
        })?,
    )?;

    Ok(table)
}

// ----------------------------------------------------------------------- log

fn log_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    macro_rules! log_fn {
        ($name:literal) => {{
            let s = shared.clone();
            let function = lua.create_function(move |_, args: Variadic<Value>| {
                let mut parts = Vec::new();
                for value in args {
                    match value {
                        Value::String(text) => parts.push(text.to_string_lossy().to_string()),
                        Value::Integer(number) => parts.push(number.to_string()),
                        Value::Number(number) => parts.push(number.to_string()),
                        Value::Boolean(boolean) => parts.push(boolean.to_string()),
                        Value::Nil => parts.push("nil".to_string()),
                        other => parts.push(format!("<{}>", other.type_name())),
                    }
                }
                s.log($name, &parts.join(" "));
                Ok(())
            })?;
            table.set($name, function)?;
        }};
    }

    log_fn!("info");
    log_fn!("warn");
    log_fn!("error");
    log_fn!("debug");

    let s = shared.clone();
    table.set(
        "file",
        lua.create_function(move |_, ()| {
            Ok(s.log_path
                .borrow()
                .as_ref()
                .map(|path| path.to_string_lossy().to_string()))
        })?,
    )?;

    Ok(table)
}

// Keep these imports used even when the Lua API is compiled without the
// renderer (headless builds still parse styles through other modules).
#[allow(dead_code)]
fn _unused(value: Value) -> Result<()> {
    let _ = style(value);
    let _ = segments(Value::Nil);
    let _ = spans(Value::Nil);
    let _: Option<CoreValue> = None;
    Ok(())
}
