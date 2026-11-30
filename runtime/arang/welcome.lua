-- A startup dashboard drawn as a Lua overlay.
--
-- It only appears for an empty scratch buffer and gives the most common first
-- actions a single key each. The module keeps the `show/hide/setup` shape used
-- by the rest of the runtime, so other components can dismiss it safely.

local util = require("arang.util")
local theme = require("arang.theme")

local M = { active = false, overlay = nil, index = 1 }

local logo = {
  "  █████╗ ██████╗  █████╗ ███╗   ██╗ ██████╗ ",
  " ██╔══██╗██╔══██╗██╔══██║████╗  ██║██╔════╝ ",
  " ███████║██████╔╝███████║██╔██╗ ██║██║  ███╗",
  " ██╔══██║██╔══██╗██╔══██║██║╚██╗██║██║   ██║",
  " ██║  ██║██║  ██║██║  ██║██║ ╚████║╚██████╔╝",
  " ╚═╝  ╚═╝╚═╝  ╚═╝╚═╝  ╚═╝╚═╝  ╚═══╝ ╚═════╝ ",
}

local actions = {
  { key = "1", label = "Open file", hint = "quick open by name", command = "picker.find" },
  { key = "2", label = "New buffer", hint = "start an empty document", command = "ui.buffer.new" },
  { key = "3", label = "File explorer", hint = "browse the working directory", command = "ui.explorer" },
  { key = "?", label = "Shortcuts", hint = "see every key in one place", command = "ui.shortcuts" },
  { key = "q", label = "Quit", hint = "close Arang", command = "editor.quit" },
}

local tagline = "a terminal editor with a Lua heart"

local function draw(ctx, d)
  if not M.active then
    return
  end
  d.fill(0, 0, ctx.width, ctx.main_height, { bg = theme.palette.bg })

  local width = math.min(74, math.max(36, ctx.width - 8))
  local height = math.min(#logo + #actions + 8, math.max(14, ctx.height - 3))
  if ctx.height < 16 then
    height = math.max(8, ctx.height - 2)
  end
  local x = math.floor((ctx.width - width) / 2)
  local y = math.floor((ctx.height - height) / 2)
  if x < 0 then x = 0 end
  if y < 0 then y = 0 end

  d.box(x, y, width, height, {
    title = " ARANG ",
    style = theme.panel,
    border = theme.border_focus,
  })

  local logo_y = y + 1
  for index, line in ipairs(logo) do
    if logo_y + index - 1 >= y + height - #actions - 4 then
      break
    end
    local offset = math.max(0, math.floor((width - util.char_len(line)) / 2))
    d.text(x + offset, logo_y + index - 1, line, { fg = theme.palette.accent, bold = true })
  end

  local tag_y = logo_y + #logo
  if tag_y < y + height - #actions - 3 then
    local offset = math.max(0, math.floor((width - util.char_len(tagline)) / 2))
    d.text(x + offset, tag_y, tagline, { fg = theme.palette.muted, italic = true })
  end

  local list_y = math.max(tag_y + 2, y + height - #actions - 3)
  for index, action in ipairs(actions) do
    if list_y + index - 1 < y + height - 2 then
      local selected = index == M.index
      local prefix = "  [" .. action.key .. "]  "
      local text = prefix .. action.label
      local hint = "  -  " .. action.hint
      local line = text .. hint
      if util.char_len(line) > width - 2 then
        line = util.sub(line, 1, width - 2)
      end
      if selected then
        d.text(x + 1, list_y + index - 1, util.sub(util.sub(line, 1, width - 2), 1, width - 2), theme.selected)
        d.text(x + 3, list_y + index - 1, "[" .. action.key .. "]", theme.bright)
      else
        d.text(x + 1, list_y + index - 1, line, theme.panel)
        d.text(x + 3, list_y + index - 1, "[" .. action.key .. "]", theme.key)
      end
    end
  end

  local footer = " Up/Down choose   Enter run   any other key to dismiss "
  d.text(x + 1, y + height - 2, util.sub(footer, 1, width - 2), theme.panel_muted)
end

function M.hide()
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
  arang.ui.redraw()
end

local function is_empty_scratch()
  local list = arang.buffer.list()
  if #list ~= 1 then
    return false
  end
  local info = list[1]
  if info.path then
    return false
  end
  return arang.buffer.line_count() == 1 and arang.buffer.line(1) == ""
end

local function choose(index)
  local action = actions[index or M.index]
  M.hide()
  if action and arang.cmd.exists(action.command) then
    arang.cmd.run(action.command)
  end
end

local function move(delta)
  M.index = ((M.index - 1 + delta) % #actions) + 1
  arang.ui.redraw()
end

function M.show()
  if M.active or not is_empty_scratch() then
    return
  end
  M.active = true
  M.index = 1
  arang.key.reset()
  arang.key.use("dashboard")
  if not M.overlay then
    M.overlay = arang.ui.overlay(draw)
  end
  arang.ui.redraw()
end

function M.setup()
  local key = arang.key
  key.bind("dashboard", "Up", function() move(-1) end)
  key.bind("dashboard", "Down", function() move(1) end)
  key.bind("dashboard", "k", function() move(-1) end)
  key.bind("dashboard", "j", function() move(1) end)
  key.bind("dashboard", "Enter", function() choose() end)
  key.bind("dashboard", "1", function() choose(1) end)
  key.bind("dashboard", "2", function() choose(2) end)
  key.bind("dashboard", "3", function() choose(3) end)
  key.bind("dashboard", "?", function() choose(4) end)
  key.bind("dashboard", "q", function() choose(5) end)
  key.bind("dashboard", "F1", function() choose(4) end)
  key.bind("dashboard", "Esc", M.hide)

  arang.on("startup", M.show)
  arang.on("mode:change", M.hide)
  arang.on("buffer:open", M.hide)
  arang.on("buffer:change", M.hide)
  arang.on("command", M.hide)
  arang.on("paste", M.hide)
  arang.on("key", function()
    if M.active then
      M.hide()
    end
  end)
end

return M
