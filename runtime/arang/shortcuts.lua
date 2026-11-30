-- One discoverable shortcut surface for the editor.
--
-- Ctrl-style bindings stay close to common editor muscle memory, while the
-- shortcut menu keeps the full set visible. Existing Vim-style bindings remain
-- available; this layer only adds a smaller, memorable frontend on top.

local util = require("arang.util")
local theme = require("arang.theme")

local M = { active = false, overlay = nil, index = 1, offset = 0, visible = 12 }

local groups = {
  {
    title = "FILE",
    items = {
      { key = "C-s", desc = "Save the active buffer", command = "editor.save" },
      { key = "C-o", desc = "Open a file by name", command = "picker.find" },
      { key = "C-p", desc = "Quick open and fuzzy filter", command = "picker.find" },
      { key = "C-n", desc = "Create a new buffer", command = "ui.buffer.new" },
      { key = "C-w", desc = "Close the active buffer", command = "ui.buffer.close" },
      { key = "C-q", desc = "Quit Arang", command = "editor.quit" },
    },
  },
  {
    title = "NAVIGATE",
    items = {
      { key = "C-f", desc = "Find text in the buffer", command = "ui.find" },
      { key = "C-g", desc = "Go to a line number", command = "ui.goto_line" },
      { key = "C-d", desc = "Move half a page down", command = "editor.page_down" },
      { key = "C-u", desc = "Move half a page up", command = "editor.page_up" },
      { key = "h j k l", desc = "Move the cursor", command = nil },
      { key = "gg / G", desc = "First / last line", command = nil },
    },
  },
  {
    title = "VIEW",
    items = {
      { key = "C-b", desc = "Toggle the file explorer", command = "ui.explorer.toggle" },
      { key = "C-k / F1", desc = "Open this shortcut menu", command = "ui.shortcuts" },
      { key = "Esc", desc = "Dismiss a menu or overlay", command = nil },
    },
  },
  {
    title = "EDIT",
    items = {
      { key = "i / a / o", desc = "Insert / append / open line", command = nil },
      { key = "v / V", desc = "Visual / line visual mode", command = nil },
      { key = "C-z", desc = "Undo the last change", command = "ui.undo" },
      { key = "C-y", desc = "Redo the last change", command = "ui.redo" },
      { key = ": / /", desc = "Command prompt / search", command = nil },
    },
  },
}

local rows = {}

local function rebuild_rows()
  rows = {}
  for _, group in ipairs(groups) do
    rows[#rows + 1] = { header = group.title }
    for _, item in ipairs(group.items) do
      rows[#rows + 1] = item
    end
  end
end

local function pad(text, width)
  local length = util.char_len(text)
  if length >= width then
    return util.sub(text, 1, width)
  end
  return text .. string.rep(" ", width - length)
end

local function clamp(value, low, high)
  if high < low then
    return low
  end
  if value < low then
    return low
  elseif value > high then
    return high
  end
  return value
end

local function draw(ctx, d)
  if not M.active then
    return
  end
  local width = math.min(88, math.max(46, ctx.width - 8))
  local height = math.min(24, math.max(12, ctx.height - 4))
  local x = math.floor((ctx.width - width) / 2)
  local y = math.floor((ctx.height - height) / 2)
  if x < 0 then x = 0 end
  if y < 0 then y = 0 end

  d.box(x, y, width, height, {
    title = " SHORTCUTS ",
    style = theme.panel,
    border = theme.border_focus,
  })

  local visible = math.max(1, height - 3)
  M.visible = visible
  M.offset = clamp(M.offset, 0, math.max(0, #rows - visible))
  if M.index < M.offset + 1 then
    M.index = M.offset + 1
  elseif M.index > M.offset + visible then
    M.index = M.offset + visible
  end

  for position = M.offset + 1, math.min(#rows, M.offset + visible) do
    local row = rows[position]
    local line = y + (position - M.offset)
    local selected = position == M.index
    if row.header then
      local text = " " .. row.header .. " "
      d.text(x + 1, line, pad(text, width - 2), selected and theme.selected or theme.header)
    else
      local key_text = "  " .. row.key
      local desc = "  " .. row.desc
      local text = pad(key_text, 17) .. desc
      d.text(x + 1, line, pad(text, width - 2), selected and theme.selected or theme.value)
      if selected then
        d.text(x + 3, line, row.key, theme.bright)
      end
    end
  end

  local footer = string.format(
    " Up/Down move   Enter run   Esc close   %d/%d ",
    M.index,
    #rows
  )
  d.text(x + 1, y + height - 2, util.sub(footer, 1, width - 2), theme.panel_muted)
end

function M.open()
  if M.active then
    return
  end
  require("arang.welcome").hide()
  M.active = true
  M.index = 1
  M.offset = 0
  arang.key.reset()
  arang.key.use("shortcuts")
  arang.editor.option("mode", "shortcuts")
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

local function move(delta)
  M.index = clamp(M.index + delta, 1, #rows)
  local visible = math.max(1, M.visible)
  if M.index < M.offset + 1 then
    M.offset = M.index - 1
  elseif M.index > M.offset + visible then
    M.offset = M.index - visible
  end
  arang.ui.redraw()
end

local function run_selected()
  local row = rows[M.index]
  M.close()
  if row and row.command and arang.cmd.exists(row.command) then
    arang.cmd.run(row.command)
  end
end

local function goto_line()
  arang.ui.prompt({
    label = "go to line: ",
    on_submit = function(text)
      local number = tonumber(util.trim(text))
      if not number then
        arang.editor.message("line number required", "warn")
        return
      end
      require("arang.mode").goto_line(math.floor(number))
    end,
  })
end

local function new_buffer()
  arang.buffer.new()
  arang.cmd.run("mode.normal")
end

local function close_buffer()
  local ok, err = pcall(arang.buffer.close)
  if not ok then
    arang.editor.message(tostring(err), "warn")
  end
end

local function undo()
  arang.buffer.undo()
end

local function redo()
  arang.buffer.redo()
end

local function find_text()
  require("arang.mode").search_prompt(1)
end

function M.setup()
  rebuild_rows()
  arang.cmd.register("ui.shortcuts", M.open)
  arang.cmd.register("ui.shortcuts.close", M.close)
  arang.cmd.register("ui.goto_line", goto_line)
  arang.cmd.register("ui.buffer.new", new_buffer)
  arang.cmd.register("ui.buffer.close", close_buffer)
  arang.cmd.register("ui.find", find_text)
  arang.cmd.register("ui.undo", undo)
  arang.cmd.register("ui.redo", redo)
  arang.cmd.register("editor.page_down", function() require("arang.mode").half_page_down(1) end)
  arang.cmd.register("editor.page_up", function() require("arang.mode").half_page_up(1) end)

  local key = arang.key
  key.bind("normal", "C-o", "picker.find")
  key.bind("normal", "C-f", "ui.find")
  key.bind("normal", "C-g", "ui.goto_line")
  key.bind("normal", "C-n", "ui.buffer.new")
  key.bind("normal", "C-w", "ui.buffer.close")
  key.bind("normal", "C-q", "editor.quit")
  key.bind("normal", "C-z", "ui.undo")
  key.bind("normal", "C-y", "ui.redo")
  key.bind("normal", "C-k", "ui.shortcuts")
  key.bind("normal", "F1", "ui.shortcuts")

  key.bind("insert", "C-k", "ui.shortcuts")
  key.bind("insert", "F1", "ui.shortcuts")
  key.bind("insert", "C-z", "ui.undo")
  key.bind("insert", "C-y", "ui.redo")
  key.bind("visual", "C-k", "ui.shortcuts")
  key.bind("visual", "F1", "ui.shortcuts")

  key.bind("shortcuts", "Up", function() move(-1) end)
  key.bind("shortcuts", "Down", function() move(1) end)
  key.bind("shortcuts", "k", function() move(-1) end)
  key.bind("shortcuts", "j", function() move(1) end)
  key.bind("shortcuts", "C-p", function() move(-1) end)
  key.bind("shortcuts", "C-n", function() move(1) end)
  key.bind("shortcuts", "PageUp", function() move(-8) end)
  key.bind("shortcuts", "PageDown", function() move(8) end)
  key.bind("shortcuts", "Enter", run_selected)
  key.bind("shortcuts", "Esc", M.close)
  key.bind("shortcuts", "C-k", M.close)
  key.bind("shortcuts", "F1", M.close)
end

return M
