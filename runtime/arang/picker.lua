-- A tiny fuzzy-ish file picker built only from public API pieces.
--
-- It demonstrates a complete interactive component: an overlay for drawing, a
-- keymap for input, and a prompt-free text field so it can bind Up/Down.

local util = require("arang.util")

local M = {
  active = false,
  query = "",
  index = 1,
  items = {},
  filtered = {},
  overlay = nil,
}

local rows = 10

local function gather()
  local ok, files = pcall(arang.fs.walk, arang.fs.cwd(), { limit = 8000 })
  if not ok or type(files) ~= "table" then
    return {}
  end
  return files
end

local function refresh()
  local query = M.query:lower()
  local filtered = {}
  if query == "" then
    for _, item in ipairs(M.items) do
      filtered[#filtered + 1] = item
    end
  else
    for _, item in ipairs(M.items) do
      if item:lower():find(query, 1, true) then
        filtered[#filtered + 1] = item
      end
    end
  end
  M.filtered = filtered
  if M.index > #filtered then
    M.index = math.max(1, #filtered)
  end
end

local function scroll_offset()
  if M.index <= rows then
    return 0
  end
  return M.index - rows
end

local function draw(ctx, d)
  local width = math.min(70, math.max(20, ctx.width - 4))
  local height = math.min(rows + 4, math.max(6, ctx.height - 4))
  local x = math.floor((ctx.width - width) / 2)
  local y = math.floor((ctx.height - height) / 2)
  if x < 0 then x = 0 end
  if y < 0 then y = 0 end

  local frame_style = { fg = "#ebdbb2", bg = "#1d2021" }
  local border = { fg = "#83a598", bg = "#1d2021" }
  d.box(x, y, width, height, { title = " Files ", style = frame_style, border = border })

  local visible = height - 3
  local offset = scroll_offset()
  local count = 0
  for position = offset + 1, #M.filtered do
    if count >= visible then
      break
    end
    local item = M.filtered[position]
    local selected = position == M.index
    local text = " " .. util.basename(item)
    local directory = util.dirname(item)
    if directory ~= "." then
      text = text .. "  " .. directory
    end
    if #text > width - 2 then
      text = util.sub(text, 1, width - 3)
    end
    local style = selected
      and { fg = "#1d2021", bg = "#fabd2f", bold = true }
      or frame_style
    d.text(x + 1, y + 1 + count, string.format("%-" .. (width - 2) .. "s", text), style)
    count = count + 1
  end

  if #M.filtered == 0 then
    d.text(x + 2, y + 1, " no matches", { fg = "#928374", bg = "#1d2021", italic = true })
  end

  local line = "> " .. M.query
  d.text(x + 1, y + height - 2, line, { fg = "#b8bb26", bg = "#1d2021" })
  local cursor = x + 3 + util.char_len(M.query)
  if cursor >= x + width - 1 then
    cursor = x + width - 2
  end
  d.cursor(cursor, y + height - 2)
end

function M.is_active()
  return M.active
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
  arang.key.use("normal")
  arang.editor.option("mode", "normal")
end

local function choose()
  local item = M.filtered[M.index]
  M.close()
  if item then
    local ok, err = pcall(arang.buffer.open, item)
    if not ok then
      arang.editor.message(tostring(err), "error")
    end
  end
end

function M.open()
  require("arang.welcome").hide()
  M.items = gather()
  M.query = ""
  M.index = 1
  refresh()
  M.active = true
  arang.key.use("picker")
  arang.editor.option("mode", "picker")
  if not M.overlay then
    M.overlay = arang.ui.overlay(draw)
  end
end

local function move(delta)
  if #M.filtered == 0 then
    return
  end
  M.index = M.index + delta
  if M.index < 1 then
    M.index = #M.filtered
  elseif M.index > #M.filtered then
    M.index = 1
  end
end

local function backspace()
  local length = util.char_len(M.query)
  if length > 0 then
    M.query = util.sub(M.query, 1, length - 1)
    M.index = 1
    refresh()
  end
end

local function insert(text)
  if text == "" then
    return
  end
  M.query = M.query .. text
  M.index = 1
  refresh()
end

function M.setup()
  arang.cmd.register("picker.find", M.open)
  arang.cmd.register("picker.close", M.close)

  local key = arang.key
  key.bind("picker", "Esc", M.close)
  key.bind("picker", "C-c", M.close)
  key.bind("picker", "Enter", choose)
  key.bind("picker", "Up", function() move(-1) end)
  key.bind("picker", "C-p", function() move(-1) end)
  key.bind("picker", "Down", function() move(1) end)
  key.bind("picker", "C-n", function() move(1) end)
  key.bind("picker", "PageUp", function() move(-rows) end)
  key.bind("picker", "PageDown", function() move(rows) end)
  key.bind("picker", "BSpace", backspace)
  key.bind("picker", "C-u", function()
    M.query = ""
    M.index = 1
    refresh()
  end)

  arang.on("key", function(name)
    if not M.active then
      return
    end
    if name == "Space" then
      insert(" ")
    elseif util.char_len(name) == 1 and not name:match("%c") then
      insert(name)
    end
  end)

  arang.on("paste", function(text)
    if M.active then
      insert((text:gsub("[\r\n]", " ")))
    end
  end)
end

return M
