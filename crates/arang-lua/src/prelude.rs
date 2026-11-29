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
  -- typed-event bridge (additive; never touches `hooks`)
  typed_hooks = {},
  -- Lua id <-> core subscription id mapping. Core `EventBus` decides matching,
  -- state, and ownership; these tables only translate ids to Lua handlers.
  bridge_maps = { by_lua = {}, by_core = {} },
  -- command discovery metadata (additive; `commands` stays name -> function)
  command_meta = {},
  -- owner context: default owner recorded on subscriptions/commands; "global" fallback
  current_owner = nil,
  -- capability enforcement (additive): owner -> { [capability] = true }, owner metadata
  capability_grants = {},
  owner_meta = {},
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
  __arang.command_meta[name] = { id = name, title = name, source = "__keymap", hidden = true }
  return name
end

function __arang.dispatch(name, args)
  local fn = __arang.commands[name]
  if not fn then return false end
  __arang.safe(fn, table.unpack(args or {}))
  return true
end

function __arang.add_hook(event, fn, owner)
  local id = __arang.next()
  table.insert(__arang.hooks, { id = id, event = event, fn = fn, owner = __arang.owner_or_default(owner) })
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

function __arang.add_overlay(fn, owner)
  local id = __arang.next()
  table.insert(__arang.overlays, { id = id, fn = fn, owner = __arang.owner_or_default(owner) })
  return id
end

function __arang.remove_overlay(id)
  for i = #__arang.overlays, 1, -1 do
    if __arang.overlays[i].id == id then table.remove(__arang.overlays, i) end
  end
end

function __arang.remove_overlays_by_owner(owner)
  local removed = 0
  for i = #__arang.overlays, 1, -1 do
    if __arang.overlays[i].owner == owner then
      table.remove(__arang.overlays, i)
      removed = removed + 1
    end
  end
  return removed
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

-- ------------------------------------------------- owner + typed bridge (additive)

function __arang.owner_or_default(owner)
  return owner or __arang.current_owner or "global"
end

-- typed-event subscription registry. `typed_hooks` holds Lua callbacks; the
-- core EventBus (via `__arang_bridge`) holds matching, state, and ownership.
function __arang.add_typed_hook(event, fn, owner)
  local id = __arang.next()
  local resolved_owner = __arang.owner_or_default(owner)
  table.insert(__arang.typed_hooks, { id = id, event = event, fn = fn, owner = resolved_owner })
  local ok, err = pcall(__arang_bridge.subscribe, id, event, resolved_owner)
  if not ok then
    table.remove(__arang.typed_hooks)
    error(err, 0)
  end
  return id
end

function __arang.remove_typed_hook(id)
  pcall(__arang_bridge.unsubscribe, id)
  for i = #__arang.typed_hooks, 1, -1 do
    if __arang.typed_hooks[i].id == id then table.remove(__arang.typed_hooks, i) end
  end
end

function __arang.emit_typed(event, payload, origin)
  if __arang.emit_depth > 16 then
    __arang.report("event recursion limit reached while emitting " .. tostring(event))
    return
  end
  -- Matching is decided by the core bus, never by re-implementing it here.
  local wanted = {}
  for _, core_id in ipairs(__arang_bridge.matching(event)) do
    local lua_id = __arang.bridge_maps.by_core[tostring(core_id)]
    if lua_id ~= nil then wanted[lua_id] = true end
  end
  local snapshot = {}
  for _, hook in ipairs(__arang.typed_hooks) do
    if wanted[hook.id] then snapshot[#snapshot + 1] = hook.fn end
  end
  __arang.emit_depth = __arang.emit_depth + 1
  for _, fn in ipairs(snapshot) do
    __arang.safe(fn, payload, origin)
  end
  __arang.emit_depth = __arang.emit_depth - 1
end

-- command discovery metadata. The core CommandRegistry is authoritative for
-- descriptors, duplicates, args, and capabilities; Lua only holds callables.
function __arang.register_command(name, fn, meta, owner)
  local resolved_owner = __arang.owner_or_default(owner)
  local m = meta or {}
  m.source = resolved_owner
  if m.title == nil then m.title = name end
  if m.id == nil then m.id = name end
  local ok, source = pcall(__arang_cmd_bridge.register, name, m, resolved_owner)
  if not ok then error(source, 0) end
  m.source = source
  __arang.commands[name] = fn
  __arang.command_meta[name] = m
  return name
end

function __arang.remove_command(name)
  pcall(__arang_cmd_bridge.remove, name)
  __arang.commands[name] = nil
  __arang.command_meta[name] = nil
end

function __arang.remove_commands_by_owner(owner)
  local removed = 0
  for name, _ in pairs(__arang.commands) do
    local meta = __arang.command_meta[name]
    local source = meta and meta.source or nil
    if source == owner then
      pcall(__arang_cmd_bridge.remove, name)
      __arang.commands[name] = nil
      __arang.command_meta[name] = nil
      removed = removed + 1
    end
  end
  return removed
end

-- unload/suspend cleanup: remove string hooks + typed hooks + owned commands
function __arang.unsubscribe_all(owner)
  local removed = 0
  for i = #__arang.hooks, 1, -1 do
    if __arang.hooks[i].owner == owner then table.remove(__arang.hooks, i); removed = removed + 1 end
  end
  -- The core bus is authoritative for typed subscriptions: clear it first and
  -- count its removals, then drop the matching Lua handler entries without
  -- counting them a second time.
  local typed_removed = 0
  local ok, count = pcall(__arang_bridge.clear_owner, owner)
  if ok then typed_removed = count or 0 end
  for i = #__arang.typed_hooks, 1, -1 do
    if __arang.typed_hooks[i].owner == owner then table.remove(__arang.typed_hooks, i) end
  end
  removed = removed + typed_removed
  removed = removed + __arang.remove_commands_by_owner(owner)
  removed = removed + __arang.remove_overlays_by_owner(owner)
  return removed
end

-- runtime.load gate for `:lua` / `:source` (they call the native load/loadfile).
-- Builtin/global owner is trusted; community owners need an explicit grant.
__arang.native_load = load
__arang.native_loadfile = loadfile
__arang.native_dofile = dofile
load = function(...)
  arang.cap.require("runtime.load")
  return __arang.native_load(...)
end
loadfile = function(...)
  arang.cap.require("runtime.load")
  return __arang.native_loadfile(...)
end
dofile = function(...)
  arang.cap.require("runtime.load")
  return __arang.native_dofile(...)
end
"#;
