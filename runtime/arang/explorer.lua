-- A compact file explorer rendered as a Lua overlay.
--
-- It keeps its own cached tree so the draw hook stays cheap. Input is handled
-- in a dedicated keymap, which means sidebar navigation never leaks into the
-- editor buffer.

local util = require("arang.util")
local theme = require("arang.theme")

local M = {
  active = false,
  overlay = nil,
  root = nil,
  nodes = {},
  expanded = {},
  hidden = false,
  index = 1,
}

local max_nodes = 400
local max_depth = 8

local function root_path()
  return M.root or arang.fs.cwd()
end

local function hidden_name(name)
  return name:sub(1, 1) == "."
end

local function visit(path, depth)
  if #M.nodes >= max_nodes or depth > max_depth then
    return
  end
  local ok, entries = pcall(arang.fs.list, path)
  if not ok or type(entries) ~= "table" then
    return
  end
  table.sort(entries, function(a, b)
    if a.is_dir ~= b.is_dir then
      return a.is_dir
    end
    return a.name < b.name
  end)
  for _, entry in ipairs(entries) do
    if #M.nodes >= max_nodes then
      break
    end
    if M.hidden or not hidden_name(entry.name) then
      local node = {
        name = entry.name,
        path = entry.path,
        is_dir = entry.is_dir,
        depth = depth,
      }
      if node.is_dir then
        node.expanded = M.expanded[node.path] == true
      end
      M.nodes[#M.nodes + 1] = node
      if node.is_dir and node.expanded then
        visit(node.path, depth + 1)
      end
    end
  end
end

function M.refresh()
  M.root = root_path()
  M.nodes = {}
  visit(M.root, 0)
  if M.index > #M.nodes then
    M.index = math.max(1, #M.nodes)
  end
  arang.ui.redraw()
end

local function current_node()
  return M.nodes[M.index]
end

local function scroll_offset(visible_rows)
  if visible_rows < 1 or M.index <= visible_rows then
    return 0
  end
  return M.index - visible_rows
end

local function draw(ctx, d)
  if not M.active then
    return
  end
  local width = math.min(34, math.max(18, math.floor(ctx.width * 0.26)))
  if ctx.width < 54 then
    width = math.min(22, math.max(12, ctx.width - 10))
  end
  local height = math.max(6, ctx.main_height)
  if width < 10 or height < 6 then
    return
  end

  d.box(0, 0, width, height, {
    title = " EXPLORER ",
    style = theme.panel,
    border = theme.border_focus,
  })

  local inner = width - 2
  local root_name = util.basename(root_path())
  if root_name == "" then
    root_name = root_path()
  end
  d.text(1, 1, util.sub(root_name .. "/", 1, inner), theme.panel_muted)

  local footer = M.hidden and " . hidden  r reload  C-b close" or " . show dotfiles  C-b close"
  d.text(1, height - 2, util.sub(footer, 1, inner), theme.panel_muted)

  local visible_rows = math.max(1, height - 4)
  local offset = scroll_offset(visible_rows)
  local row = 0
  for position = offset + 1, #M.nodes do
    if row >= visible_rows then
      break
    end
    local node = M.nodes[position]
    local indent = node.depth * 2
    local marker = node.is_dir and (node.expanded and "[-]" or "[+]") or "   "
    local label = marker .. " " .. node.name
    local available = inner - indent
    if available > 0 then
      local style = position == M.index and theme.selected
        or (node.is_dir and theme.key or theme.value)
      d.text(1 + indent, 2 + row, util.sub(label, 1, available), style)
      row = row + 1
    end
  end

  if #M.nodes == 0 then
    d.text(1, 2, util.sub("empty directory", 1, inner), theme.panel_muted)
  end
end

function M.open()
  if M.active then
    return
  end
  require("arang.welcome").hide()
  M.active = true
  M.root = arang.fs.cwd()
  M.refresh()
  arang.key.reset()
  arang.key.use("explorer")
  arang.editor.option("mode", "explorer")
  if not M.overlay then
    M.overlay = arang.ui.overlay(draw)
  end
  arang.ui.redraw()
end

function M.close()
  if not M.active then
    return
  end
  M.active = false
  if M.overlay then
    arang.ui.remove_overlay(M.overlay)
    M.overlay = nil
  end
  arang.key.reset()
  arang.key.use("normal")
  arang.editor.option("mode", "normal")
  arang.ui.redraw()
end

function M.toggle()
  if M.active then
    M.close()
  else
    M.open()
  end
end

local function move(delta)
  if #M.nodes == 0 then
    return
  end
  M.index = ((M.index - 1 + delta) % #M.nodes) + 1
  arang.ui.redraw()
end

local function toggle_node(node)
  if not node or not node.is_dir then
    return
  end
  M.expanded[node.path] = not M.expanded[node.path]
  M.refresh()
end

local function activate()
  local node = current_node()
  if not node then
    return
  end
  if node.is_dir then
    toggle_node(node)
    return
  end
  M.close()
  local ok, err = pcall(arang.buffer.open, node.path)
  if not ok then
    arang.editor.message(tostring(err), "error")
  end
end

local function parent()
  local root = root_path()
  local parent_path = util.dirname(root)
  if parent_path == root or parent_path == "." then
    return
  end
  M.root = parent_path
  M.refresh()
end

function M.toggle_hidden()
  M.hidden = not M.hidden
  M.refresh()
end

function M.setup()
  arang.cmd.register("ui.explorer", M.open)
  arang.cmd.register("ui.explorer.close", M.close)
  arang.cmd.register("ui.explorer.toggle", M.toggle)
  arang.cmd.register("ui.explorer.refresh", M.refresh)

  local key = arang.key
  key.bind("normal", "C-b", "ui.explorer.toggle")
  key.bind("insert", "C-b", "ui.explorer.toggle")
  key.bind("visual", "C-b", "ui.explorer.toggle")

  key.bind("explorer", "Up", function() move(-1) end)
  key.bind("explorer", "Down", function() move(1) end)
  key.bind("explorer", "k", function() move(-1) end)
  key.bind("explorer", "j", function() move(1) end)
  key.bind("explorer", "C-p", function() move(-1) end)
  key.bind("explorer", "C-n", function() move(1) end)
  key.bind("explorer", "PageUp", function() move(-10) end)
  key.bind("explorer", "PageDown", function() move(10) end)
  key.bind("explorer", "Left", parent)
  key.bind("explorer", "h", parent)
  key.bind("explorer", "Right", function() toggle_node(current_node()) end)
  key.bind("explorer", "l", function() toggle_node(current_node()) end)
  key.bind("explorer", "Enter", activate)
  key.bind("explorer", "r", M.refresh)
  key.bind("explorer", ".", M.toggle_hidden)
  key.bind("explorer", "Esc", M.close)
  key.bind("explorer", "C-b", M.close)
end

return M
