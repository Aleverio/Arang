//! Small Lua prelude injected before the runtime. It provides the registry
//! tables and the protected call helpers that the Rust API relies on. It is
//! deliberately tiny: all editor behaviour lives in `runtime/`.

pub const PRELUDE: &str = r#"
__arang = {
  commands = {},
  hooks = {},
  overlays = {},
  prompts = {},
  ui = {},
  next_id = 0,
  emit_depth = 0,
}

function __arang.next()
  __arang.next_id = __arang.next_id + 1
  return __arang.next_id
end

function __arang.report(err)
  local msg = tostring(err)
  if arang and arang.log and arang.log.error then
    pcall(arang.log.error, msg)
  end
  if arang and arang.editor and arang.editor.message then
    pcall(arang.editor.message, "error: " .. msg, "error")
  end
  return msg
end

function __arang.safe(fn, ...)
  local ok, err = xpcall(fn, function(e)
    return debug.traceback(tostring(e), 2)
  end, ...)
  if not ok then __arang.report(err) end
  return ok, err
end

function __arang.add_command(fn)
  local name = "__fn_" .. __arang.next()
  __arang.commands[name] = fn
  return name
end

function __arang.dispatch(name, args)
  local fn = __arang.commands[name]
  if not fn then return false end
  __arang.safe(fn, table.unpack(args or {}))
  return true
end

function __arang.add_hook(event, fn)
  local id = __arang.next()
  table.insert(__arang.hooks, { id = id, event = event, fn = fn })
  return id
end

function __arang.remove_hook(id)
  for i = #__arang.hooks, 1, -1 do
    if __arang.hooks[i].id == id then table.remove(__arang.hooks, i) end
  end
end

function __arang.emit(event, ...)
  if __arang.emit_depth > 16 then
    __arang.report("event recursion limit reached while emitting " .. tostring(event))
    return
  end
  local snapshot = {}
  for _, hook in ipairs(__arang.hooks) do
    if hook.event == event then snapshot[#snapshot + 1] = hook.fn end
  end
  __arang.emit_depth = __arang.emit_depth + 1
  for _, fn in ipairs(snapshot) do
    __arang.safe(fn, ...)
  end
  __arang.emit_depth = __arang.emit_depth - 1
end

function __arang.emit_args(event, args)
  __arang.emit(event, table.unpack(args or {}))
end

function __arang.add_overlay(fn)
  local id = __arang.next()
  table.insert(__arang.overlays, { id = id, fn = fn })
  return id
end

function __arang.remove_overlay(id)
  for i = #__arang.overlays, 1, -1 do
    if __arang.overlays[i].id == id then table.remove(__arang.overlays, i) end
  end
end

function __arang.prompt_event(kind, tag, text)
  local prompt = __arang.prompts[tag]
  if not prompt then return end
  if kind == "change" then
    if prompt.on_change then __arang.safe(prompt.on_change, text) end
    return
  end
  __arang.prompts[tag] = nil
  if kind == "submit" and prompt.on_submit then
    __arang.safe(prompt.on_submit, text)
  elseif kind == "cancel" and prompt.on_cancel then
    __arang.safe(prompt.on_cancel)
  end
end
"#;
