//! Conversions between Lua values and kernel types.

use arang_core::{Buffer, ColorSpec, Cursor, StyleSpec, Value as CoreValue};
use mlua::{Lua, Result, Table, Value};

use crate::render::{Align, ByteSpan, Segment};

pub fn runtime_error(message: impl Into<String>) -> mlua::Error {
    mlua::Error::RuntimeError(message.into())
}

pub fn opt_string(value: Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.to_string_lossy().to_string()),
        _ => None,
    }
}

pub fn expect_string(value: Value, what: &str) -> Result<String> {
    match value {
        Value::String(s) => Ok(s.to_string_lossy().to_string()),
        Value::Nil => Err(runtime_error(format!("{what} is required"))),
        other => Err(runtime_error(format!(
            "{what} must be a string, got {}",
            other.type_name()
        ))),
    }
}

pub fn core_value(value: Value) -> Result<CoreValue> {
    match value {
        Value::Boolean(b) => Ok(CoreValue::Bool(b)),
        Value::Integer(i) => Ok(CoreValue::Int(i)),
        Value::Number(n) => Ok(CoreValue::Float(n)),
        Value::String(s) => Ok(CoreValue::Str(s.to_string_lossy().to_string())),
        other => Err(runtime_error(format!(
            "option values must be bool, number or string, got {}",
            other.type_name()
        ))),
    }
}

pub fn to_lua(lua: &Lua, value: &CoreValue) -> Result<Value> {
    Ok(match value {
        CoreValue::Bool(b) => Value::Boolean(*b),
        CoreValue::Int(i) => Value::Integer(*i),
        CoreValue::Float(f) => Value::Number(*f),
        CoreValue::Str(s) => Value::String(lua.create_string(s)?),
    })
}

fn opt_value(table: &Table, key: &str) -> Result<Option<Value>> {
    match table.get::<Value>(key)? {
        Value::Nil => Ok(None),
        value => Ok(Some(value)),
    }
}

pub fn style(value: Value) -> Result<StyleSpec> {
    match value {
        Value::Nil => Ok(StyleSpec::default()),
        Value::Table(table) => style_table(&table),
        other => Err(runtime_error(format!(
            "style must be a table, got {}",
            other.type_name()
        ))),
    }
}

pub fn style_table(table: &Table) -> Result<StyleSpec> {
    let mut style = StyleSpec::default();
    if let Some(value) = opt_value(table, "fg")? {
        style.fg = color(value)?;
    }
    if let Some(value) = opt_value(table, "bg")? {
        style.bg = color(value)?;
    }
    style.bold = table.get::<Option<bool>>("bold")?.unwrap_or(false);
    style.italic = table.get::<Option<bool>>("italic")?.unwrap_or(false);
    style.underline = table.get::<Option<bool>>("underline")?.unwrap_or(false);
    style.dim = table.get::<Option<bool>>("dim")?.unwrap_or(false);
    style.reversed = table
        .get::<Option<bool>>("reverse")?
        .or(table.get::<Option<bool>>("reversed")?)
        .unwrap_or(false);
    style.strikethrough = table
        .get::<Option<bool>>("strike")?
        .or(table.get::<Option<bool>>("strikethrough")?)
        .unwrap_or(false);
    Ok(style)
}

pub fn color(value: Value) -> Result<ColorSpec> {
    match value {
        Value::String(s) => {
            let raw = s.to_string_lossy();
            arang_core::style::parse_color(&raw)
                .ok_or_else(|| runtime_error(format!("unknown colour `{raw}`")))
        }
        Value::Integer(i) if (0..=255).contains(&i) => Ok(ColorSpec::Indexed(i as u8)),
        Value::Number(n) if (0.0..=255.0).contains(&n) => Ok(ColorSpec::Indexed(n as u8)),
        other => Err(runtime_error(format!(
            "colour must be a name, #rrggbb or 0..255, got {}",
            other.type_name()
        ))),
    }
}

fn segment_from_table(table: &Table) -> Result<Segment> {
    let text = table.get::<Option<String>>("text")?.unwrap_or_default();
    let style = style(opt_value(table, "style")?.unwrap_or(Value::Nil))?;
    let align = match opt_string(opt_value(table, "align")?.unwrap_or(Value::Nil))
        .unwrap_or_default()
        .as_str()
    {
        "right" => Align::Right,
        _ => Align::Left,
    };
    Ok(Segment { text, style, align })
}

/// Parse a statusline/cmdline return value: a string or an array of segments.
pub fn segments(value: Value) -> Result<Vec<Segment>> {
    match value {
        Value::Nil => Ok(Vec::new()),
        Value::String(s) => Ok(vec![Segment::plain(s.to_string_lossy().to_string())]),
        Value::Table(table) => {
            if opt_value(&table, "text")?.is_some() {
                return Ok(vec![segment_from_table(&table)?]);
            }
            let mut out = Vec::new();
            for item in table.sequence_values::<Value>() {
                match item? {
                    Value::String(s) => out.push(Segment::plain(s.to_string_lossy().to_string())),
                    Value::Table(t) => out.push(segment_from_table(&t)?),
                    Value::Nil => {}
                    other => {
                        return Err(runtime_error(format!(
                            "segment must be a string or table, got {}",
                            other.type_name()
                        )))
                    }
                }
            }
            Ok(out)
        }
        other => Err(runtime_error(format!(
            "expected a string or segment list, got {}",
            other.type_name()
        ))),
    }
}

pub fn spans(value: Value) -> Result<Vec<ByteSpan>> {
    let Value::Table(table) = value else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for item in table.sequence_values::<Value>() {
        let Value::Table(span) = item? else {
            continue;
        };
        let start = span.get::<Option<i64>>("start")?.unwrap_or(1).max(1) as usize;
        let stop = span
            .get::<Option<i64>>("stop")?
            .or(span.get::<Option<i64>>("end")?)
            .unwrap_or(start as i64)
            .max(1) as usize;
        if stop < start {
            continue;
        }
        let style = style(opt_value(&span, "style")?.unwrap_or(Value::Nil))?;
        out.push(ByteSpan {
            start: start - 1,
            end: stop,
            style,
        });
    }
    Ok(out)
}

pub fn cursor_table(lua: &Lua, cursor: Cursor) -> Result<Table> {
    let table = lua.create_table()?;
    table.set("line", cursor.line as i64 + 1)?;
    table.set("col", cursor.col as i64 + 1)?;
    Ok(table)
}

pub fn cursor_from_value(value: Value) -> Result<Cursor> {
    let Value::Table(table) = value else {
        return Err(runtime_error("cursor must be a {line=, col=} table"));
    };
    let line = table.get::<Option<i64>>("line")?.unwrap_or(1).max(1);
    let col = table.get::<Option<i64>>("col")?.unwrap_or(1).max(1);
    Ok(Cursor::new(line as usize - 1, col as usize - 1))
}

pub fn buffer_info(lua: &Lua, buffer: &Buffer) -> Result<Table> {
    let table = lua.create_table()?;
    table.set("id", buffer.id as i64)?;
    table.set("name", buffer.name.clone())?;
    table.set(
        "path",
        match &buffer.path {
            Some(path) => Value::String(lua.create_string(path.to_string_lossy().as_bytes())?),
            None => Value::Nil,
        },
    )?;
    table.set("modified", buffer.modified)?;
    table.set("filetype", buffer.filetype.clone())?;
    table.set("line", buffer.cursor.line as i64 + 1)?;
    table.set("col", buffer.cursor.col as i64 + 1)?;
    table.set("lines", buffer.line_count() as i64)?;
    Ok(table)
}
