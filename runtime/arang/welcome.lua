-- A startup screen drawn as an overlay. It disappears as soon as you do
-- anything, and never appears when you open Arang with a file.

local util = require("arang.util")

local M = { active = false, overlay = nil }

local logo = {
  "  █████╗ ██████╗  █████╗ ███╗   ██╗ ██████╗ ",
  " ██╔══██╗██╔══██╗██╔══██╗████╗  ██║██╔════╝ ",
  " ███████║██████╔╝███████║██╔██╗ ██║██║  ███╗",
  " ██╔══██║██╔══██╗██╔══██║██║╚██╗██║██║   ██║",
  " ██║  ██║██║  ██║██║  ██║██║ ╚████║╚██████╔╝",
  " ╚═╝  ╚═╝╚═╝  ╚═╝╚═╝  ╚═╝╚═╝  ╚═══╝ ╚═════╝ ",
}

local tagline = "a terminal editor with a Lua heart"
local hints = "i insert   : command   / search   C-p files   C-s save   :q quit"

local function draw(ctx, d)
  local width = math.min(62, math.max(24, ctx.width - 4))
  local height = math.min(#logo + 6, math.max(8, ctx.height - 2))
  local x = math.floor((ctx.width - width) / 2)
  local y = math.floor((ctx.height - height) / 2)
  if x < 0 then x = 0 end
  if y < 0 then y = 0 end

  d.fill(0, 0, ctx.width, ctx.main_height, { bg = "#1d2021" })
  d.box(x, y, width, height, {
    style = { fg = "#ebdbb2", bg = "#1d2021" },
    border = { fg = "#504945", bg = "#1d2021" },
  })

  local logo_y = y + 1
  for index, line in ipairs(logo) do
    if logo_y + index - 1 >= y + height - 3 then
      break
    end
    local offset = math.max(0, math.floor((width - util.char_len(line)) / 2))
    d.text(x + offset, logo_y + index - 1, line, { fg = "#fabd2f", bold = true })
  end

  local tag_y = logo_y + #logo
  if tag_y < y + height - 2 then
    local offset = math.max(0, math.floor((width - util.char_len(tagline)) / 2))
    d.text(x + offset, tag_y, tagline, { fg = "#928374", italic = true })
  end

  local hint_y = y + height - 2
  if hint_y > tag_y and hint_y < y + height then
    local shown = hints
    if util.char_len(shown) > width - 2 then
      shown = util.sub(shown, 1, width - 3)
    end
    local offset = math.max(0, math.floor((width - util.char_len(shown)) / 2))
    d.text(x + offset, hint_y, shown, { fg = "#83a598", bg = "#1d2021" })
  end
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

function M.show()
  if M.active or not is_empty_scratch() then
    return
  end
  M.active = true
  M.overlay = arang.ui.overlay(draw)
end

function M.setup()
  arang.on("startup", M.show)
  arang.on("mode:change", M.hide)
  arang.on("buffer:open", M.hide)
  arang.on("buffer:change", M.hide)
  arang.on("command", M.hide)
  arang.on("key", M.hide)
  arang.on("paste", M.hide)
end

return M
