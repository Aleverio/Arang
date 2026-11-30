-- Default editing behaviour, implemented entirely in Lua.
--
-- The kernel has no modes. This file builds a small modal editor on top of the
-- API. Delete it, replace it, or write your own input model: bindings are just
-- commands in named maps.

local util = require("arang.util")
local buf = arang.buffer
local ed = arang.editor
local keys = arang.key

local M = {
  current = "normal",
  count = "",
  op = nil,
  op_count = 1,
  preferred_col = nil,
  search = nil,
  search_dir = 1,
  visual_line = false,
}

-- ---------------------------------------------------------------- utilities

local function line_count()
  return buf.line_count()
end

local function current()
  return buf.cursor()
end

local function text_at(line)
  return buf.line(line)
end

local function char_len(line)
  return util.char_len(text_at(line))
end

local function clamp_line(line)
  return util.clamp(line, 1, line_count())
end

local function set(line, col)
  M.preferred_col = nil
  buf.set_cursor(clamp_line(line), col)
end

local function take_count()
  if M.count == "" then
    return 1
  end
  local number = tonumber(M.count) or 1
  M.count = ""
  if number < 1 then
    number = 1
  end
  return number
end

local function with_count(fn)
  return function()
    fn(take_count())
  end
end

local function class(ch)
  if ch == "" or ch:match("%s") then
    return "space"
  elseif ch:match("[%w_]") then
    return "word"
  end
  return "punct"
end

local function first_nonblank(line)
  local text = text_at(line)
  local _, stop = string.find(text, "^%s*")
  return util.byte_to_char(text, (stop or 0) + 1)
end

local function lines(first, last)
  local result = {}
  for line = first, last do
    result[#result + 1] = text_at(line)
  end
  return result
end

-- Range text; `end_col` is exclusive.
local function range_text(first_line, first_col, last_line, end_col)
  if first_line == last_line then
    if end_col <= first_col then
      return ""
    end
    return util.sub(text_at(first_line), first_col, end_col - 1)
  end
  local parts = { util.sub(text_at(first_line), first_col) }
  for line = first_line + 1, last_line - 1 do
    parts[#parts + 1] = text_at(line)
  end
  parts[#parts + 1] = util.sub(text_at(last_line), 1, end_col - 1)
  return table.concat(parts, "\n")
end

local function restore_normal()
  M.op = nil
  M.op_count = 1
  M.count = ""
  M.visual_line = false
  keys.use("normal")
  ed.clear_selection()
  ed.option("mode", "normal")
end

function M.set_mode(name)
  M.current = name
  M.count = ""
  M.op = nil
  M.op_count = 1
  M.preferred_col = nil
  keys.use(name)
  ed.option("mode", name)
  if name ~= "visual" then
    ed.clear_selection()
    M.visual_line = false
  end
  arang.emit("mode:change", name)
end

-- ------------------------------------------------------------------ motions

function M.left(count)
  for _ = 1, count do
    local pos = current()
    if pos.col > 1 then
      set(pos.line, pos.col - 1)
    elseif pos.line > 1 then
      local previous = pos.line - 1
      local length = char_len(previous)
      if M.current == "insert" then
        set(previous, length + 1)
      else
        set(previous, math.max(1, length))
      end
    end
  end
end

function M.right(count)
  for _ = 1, count do
    local pos = current()
    local length = char_len(pos.line)
    if pos.col < length then
      set(pos.line, pos.col + 1)
    elseif M.current == "insert" then
      if pos.col == length then
        set(pos.line, length + 1)
      elseif pos.line < line_count() then
        set(pos.line + 1, 1)
      end
    end
  end
end

local function vertical(delta, count)
  local pos = current()
  if M.preferred_col == nil then
    M.preferred_col = pos.col
  end
  local target = clamp_line(pos.line + delta * count)
  local length = char_len(target)
  local maximum = M.current == "insert" and (length + 1) or math.max(1, length)
  buf.set_cursor(target, math.min(M.preferred_col, maximum))
end

function M.down(count)
  vertical(1, count)
end

function M.up(count)
  vertical(-1, count)
end

function M.line_start()
  set(current().line, 1)
end

function M.first_nonblank()
  local line = current().line
  set(line, first_nonblank(line))
end

function M.line_end()
  local line = current().line
  set(line, math.max(1, char_len(line)))
end

function M.insert_line_end()
  local line = current().line
  set(line, char_len(line) + 1)
end

function M.goto_line(number)
  local line = clamp_line(number)
  set(line, first_nonblank(line))
end

function M.goto_first()
  local number = M.count ~= "" and take_count() or 1
  M.goto_line(number)
end

function M.goto_last()
  local number = M.count ~= "" and take_count() or line_count()
  M.goto_line(number)
end

function M.word_forward(count)
  for _ = 1, count do
    local pos = current()
    local line, col = pos.line, pos.col
    local text = text_at(line)
    local length = util.char_len(text)
    local kind = col <= length and class(util.char_at(text, col)) or "space"
    if kind ~= "space" then
      while col <= length and class(util.char_at(text, col)) == kind do
        col = col + 1
      end
    end
    while true do
      if col > length then
        if line >= line_count() then
          break
        end
        line = line + 1
        text = text_at(line)
        length = util.char_len(text)
        col = 1
      end
      if col <= length and class(util.char_at(text, col)) ~= "space" then
        break
      end
      col = col + 1
    end
    buf.set_cursor(line, math.min(col, length + 1))
    M.preferred_col = nil
  end
end

function M.word_backward(count)
  for _ = 1, count do
    local pos = current()
    local line, col = pos.line, pos.col - 1
    while true do
      if col < 1 then
        if line <= 1 then
          col = 1
          break
        end
        line = line - 1
        col = util.char_len(text_at(line))
        if col < 1 then
          col = 1
        end
      end
      local text = text_at(line)
      if col <= util.char_len(text) and class(util.char_at(text, col)) ~= "space" then
        break
      end
      col = col - 1
    end
    local text = text_at(line)
    local kind = class(util.char_at(text, col))
    while col > 1 and class(util.char_at(text, col - 1)) == kind do
      col = col - 1
    end
    buf.set_cursor(line, math.max(1, col))
    M.preferred_col = nil
  end
end

function M.word_end(count)
  for _ = 1, count do
    local pos = current()
    local line, col = pos.line, pos.col + 1
    while true do
      local text = text_at(line)
      local length = util.char_len(text)
      if col > length then
        if line >= line_count() then
          col = math.max(1, length)
          break
        end
        line = line + 1
        col = 1
      else
        if class(util.char_at(text, col)) ~= "space" then
          break
        end
        col = col + 1
      end
    end
    local text = text_at(line)
    local kind = class(util.char_at(text, col))
    local length = util.char_len(text)
    while col < length and class(util.char_at(text, col + 1)) == kind do
      col = col + 1
    end
    buf.set_cursor(line, col)
    M.preferred_col = nil
  end
end

function M.half_page_down(count)
  local rows = math.max(1, math.floor((arang.ui.size().height - 2) / 2))
  M.down(rows * count)
end

function M.half_page_up(count)
  local rows = math.max(1, math.floor((arang.ui.size().height - 2) / 2))
  M.up(rows * count)
end

-- ----------------------------------------------------------------- editing

local function delete_lines(first, last)
  if last < line_count() then
    buf.delete(first, 1, last + 1, 1)
  else
    buf.delete(first, 1, last, char_len(last) + 1)
  end
end

local function apply_linewise(op, first, last)
  local body = table.concat(lines(first, last), "\n")
  ed.clipboard(body .. "\n")
  if op == "y" then
    buf.set_cursor(first, 1)
    restore_normal()
  elseif op == "d" then
    delete_lines(first, last)
    buf.set_cursor(first, 1)
    restore_normal()
  elseif op == "c" then
    delete_lines(first, last)
    buf.set_cursor(first, 1)
    restore_normal()
    M.set_mode("insert")
  end
end

local function apply_charwise(op, start_pos, end_pos, inclusive)
  local first, last = start_pos, end_pos
  if last.line < first.line or (last.line == first.line and last.col < first.col) then
    first, last = last, first
  end
  local end_col = last.col
  if inclusive then
    end_col = math.min(end_col + 1, char_len(last.line) + 1)
  end
  if end_col < 1 then
    end_col = 1
  end
  local text = range_text(first.line, first.col, last.line, end_col)
  if text ~= "" then
    ed.clipboard(text)
  end
  if op == "y" then
    buf.set_cursor(first.line, first.col)
    restore_normal()
  elseif op == "d" then
    buf.delete(first.line, first.col, last.line, end_col)
    buf.set_cursor(first.line, first.col)
    restore_normal()
  elseif op == "c" then
    buf.delete(first.line, first.col, last.line, end_col)
    buf.set_cursor(first.line, first.col)
    restore_normal()
    M.set_mode("insert")
  end
end

function M.operator(op)
  M.op = op
  M.op_count = take_count()
  M.count = ""
  keys.use("op")
  ed.option("mode", "op")
end

local function operator_total()
  return M.op_count * take_count()
end

function M.op_line()
  local total = operator_total()
  local first = current().line
  local last = math.min(line_count(), first + total - 1)
  apply_linewise(M.op, first, last)
end

local function op_motion(kind)
  local total = operator_total()
  local start_pos = current()
  local op = M.op
  if kind == "w" then
    M.word_forward(total)
    apply_charwise(op, start_pos, current(), false)
  elseif kind == "b" then
    M.word_backward(total)
    apply_charwise(op, start_pos, current(), false)
  elseif kind == "e" then
    M.word_end(total)
    apply_charwise(op, start_pos, current(), true)
  elseif kind == "0" then
    M.line_start()
    apply_charwise(op, start_pos, current(), false)
  elseif kind == "caret" then
    M.first_nonblank()
    apply_charwise(op, start_pos, current(), false)
  elseif kind == "end" then
    buf.set_cursor(start_pos.line, char_len(start_pos.line) + 1)
    apply_charwise(op, start_pos, current(), false)
  elseif kind == "j" then
    local target = clamp_line(start_pos.line + total)
    apply_linewise(op, start_pos.line, target)
  elseif kind == "k" then
    local target = clamp_line(start_pos.line - total)
    apply_linewise(op, target, start_pos.line)
  elseif kind == "G" then
    local target = clamp_line(total)
    apply_linewise(op, math.min(start_pos.line, target), math.max(start_pos.line, target))
  elseif kind == "gg" then
    apply_linewise(op, 1, start_pos.line)
  end
end

function M.paste(before)
  local text = ed.clipboard()
  if text == "" then
    ed.message("clipboard is empty", "warn")
    return
  end
  local pos = current()
  if text:sub(-1) == "\n" then
    local body = text:sub(1, -2)
    if before then
      buf.insert_at(pos.line, 1, text)
      buf.set_cursor(pos.line, 1)
    elseif pos.line < line_count() then
      buf.insert_at(pos.line + 1, 1, text)
      buf.set_cursor(pos.line + 1, 1)
    else
      buf.insert_at(pos.line, char_len(pos.line) + 1, "\n" .. body)
      buf.set_cursor(pos.line + 1, 1)
    end
  else
    local col = before and pos.col or math.min(pos.col + 1, char_len(pos.line) + 1)
    buf.insert_at(pos.line, col, text)
    buf.set_cursor(pos.line, col)
  end
end

function M.delete_char(count)
  local pos = current()
  local length = char_len(pos.line)
  if pos.col > length then
    if pos.line < line_count() then
      buf.delete(pos.line, length + 1, pos.line + 1, 1)
    end
  else
    buf.delete(pos.line, pos.col, pos.line, math.min(length + 1, pos.col + count))
  end
end

function M.delete_back(count)
  buf.delete_back(count)
end

function M.open_line(below)
  local pos = current()
  if below then
    buf.insert_at(pos.line, char_len(pos.line) + 1, "\n")
  else
    buf.insert_at(pos.line, 1, "\n")
    buf.set_cursor(pos.line, 1)
  end
  M.set_mode("insert")
end

function M.join_lines(count)
  local pos = current()
  local last = math.min(line_count() - 1, pos.line + count - 1)
  for line = pos.line, last do
    local length = char_len(line)
    if length > 0 and char_len(line + 1) > 0 then
      local left = util.char_at(text_at(line), length)
      local right = util.char_at(text_at(line + 1), 1)
      if left ~= " " and right ~= " " then
        buf.insert_at(line, length + 1, " ")
      end
    end
    buf.delete(line, char_len(line) + 1, line + 1, 1)
  end
  buf.set_cursor(pos.line, 1)
end

function M.save()
  local path = buf.save()
  ed.message("wrote " .. tostring(path), "info")
end

function M.save_as_prompt()
  arang.ui.prompt({
    label = "save as: ",
    on_submit = function(text)
      local trimmed = util.trim(text)
      if trimmed == "" then
        return
      end
      local path = buf.save(util.expand(trimmed))
      ed.message("wrote " .. tostring(path), "info")
    end,
  })
end

function M.reload(force)
  if buf.reload(nil, force == true) then
    ed.message("reloaded " .. tostring(buf.path()), "info")
  else
    ed.message("buffer has unsaved changes (use :reload!)", "warn")
  end
end

function M.quit(force)
  if not force then
    local dirty = {}
    for _, info in ipairs(buf.list()) do
      if info.modified then
        dirty[#dirty + 1] = info.name
      end
    end
    if #dirty > 0 then
      ed.message("unsaved changes: " .. table.concat(dirty, ", ") .. " (use :q!)", "warn")
      return
    end
  end
  ed.quit(0)
end

-- ---------------------------------------------------------------- searching

local function find_from(text, needle, from_col)
  local byte = util.byte_offset(text, from_col)
  local start = string.find(text, needle, byte, true)
  if not start then
    return nil
  end
  return util.byte_to_char(text, start)
end

local function find_last_before(text, needle, before_col)
  local best = nil
  local init = 1
  while init <= #text do
    local start = string.find(text, needle, init, true)
    if not start then
      break
    end
    local col = util.byte_to_char(text, start)
    if col < before_col then
      best = col
    end
    init = start + 1
  end
  return best
end

function M.find_next(direction)
  if not M.search or M.search == "" then
    ed.message("no search pattern", "warn")
    return
  end
  local pos = current()
  local total = line_count()
  local function attempt(line, from_col)
    local text = text_at(line)
    if direction > 0 then
      return find_from(text, M.search, from_col)
    end
    return find_last_before(text, M.search, from_col)
  end

  for step = 0, total - 1 do
    local line = ((pos.line - 1 + direction * step) % total) + 1
    local from = 1
    if step == 0 then
      from = direction > 0 and (pos.col + 1) or pos.col
    end
    local col = attempt(line, from)
    if col then
      buf.set_cursor(line, col)
      M.preferred_col = nil
      return
    end
  end

  local col = attempt(pos.line, 1)
  if col then
    buf.set_cursor(pos.line, col)
    M.preferred_col = nil
    return
  end
  ed.message("pattern not found: " .. M.search, "warn")
end

function M.search_prompt(direction)
  arang.ui.prompt({
    label = direction > 0 and "/" or "?",
    on_submit = function(text)
      if text == "" then
        return
      end
      M.search = text
      M.search_dir = direction
      M.find_next(direction)
    end,
  })
end

-- ------------------------------------------------------------------- visual

local function visual_adjust()
  if M.visual_line then
    local pos = current()
    buf.set_cursor(pos.line, char_len(pos.line) + 1)
  end
end

local function visual(fn)
  return function()
    fn(take_count())
    visual_adjust()
  end
end

function M.visual_mode()
  if M.current == "visual" then
    M.set_mode("normal")
    return
  end
  ed.set_selection(current())
  M.visual_line = false
  M.set_mode("visual")
end

function M.visual_line_mode()
  local line = current().line
  ed.set_selection({ line = line, col = 1 })
  M.visual_line = true
  M.set_mode("visual")
  visual_adjust()
end

function M.visual_apply(op)
  local selection = ed.selection()
  if not selection then
    M.set_mode("normal")
    return
  end
  local first = selection.anchor
  local last = selection.cursor
  if last.line < first.line or (last.line == first.line and last.col < first.col) then
    first, last = last, first
  end

  local text
  local end_col
  if M.visual_line then
    text = table.concat(lines(first.line, last.line), "\n") .. "\n"
    ed.clipboard(text)
    if op == "y" then
      buf.set_cursor(first.line, 1)
      M.set_mode("normal")
    elseif op == "d" then
      delete_lines(first.line, last.line)
      buf.set_cursor(first.line, 1)
      M.set_mode("normal")
    elseif op == "c" then
      delete_lines(first.line, last.line)
      buf.set_cursor(first.line, 1)
      M.set_mode("insert")
    end
    return
  end

  end_col = math.min(last.col + 1, char_len(last.line) + 1)
  text = range_text(first.line, first.col, last.line, end_col)
  if text ~= "" then
    ed.clipboard(text)
  end

  if op == "y" then
    buf.set_cursor(first.line, first.col)
    M.set_mode("normal")
  elseif op == "d" then
    buf.delete(first.line, first.col, last.line, end_col)
    buf.set_cursor(first.line, first.col)
    M.set_mode("normal")
  elseif op == "c" then
    buf.delete(first.line, first.col, last.line, end_col)
    buf.set_cursor(first.line, first.col)
    M.set_mode("insert")
  end
end

function M.visual_swap()
  local selection = ed.selection()
  if not selection then
    return
  end
  local anchor = selection.anchor
  local cursor = selection.cursor
  ed.set_selection(cursor)
  buf.set_cursor(anchor.line, anchor.col)
end

-- ------------------------------------------------------------------ commands

function M.run_command(input)
  local line = util.trim(input)
  if line == "" then
    return
  end
  if tonumber(line) then
    M.goto_line(tonumber(line))
    return
  end

  local force = false
  if line:sub(-1) == "!" then
    force = true
    line = util.trim(line:sub(1, -2))
  end

  local command, rest = line:match("^(%S+)%s*(.*)$")
  if command == "w" or command == "write" then
    if rest ~= "" then
      buf.save(util.expand(rest))
    else
      buf.save()
    end
  elseif command == "saveas" then
    M.save_as_prompt()
  elseif command == "q" or command == "quit" then
    M.quit(force)
  elseif command == "qa" or command == "qall" then
    M.quit(force)
  elseif command == "wq" or command == "x" or command == "xit" then
    buf.save()
    M.quit(true)
  elseif command == "e" or command == "edit" then
    if rest == "" then
      ed.message("usage: :e <path>", "warn")
    else
      buf.open(util.expand(rest))
      M.set_mode("normal")
    end
  elseif command == "reload" then
    M.reload(force)
  elseif command == "new" or command == "enew" then
    buf.new()
    M.set_mode("normal")
  elseif command == "bn" or command == "bnext" then
    buf.next()
  elseif command == "bp" or command == "bprev" then
    buf.prev()
  elseif command == "ls" or command == "buffers" then
    local current = buf.current()
    local items = {}
    for _, info in ipairs(buf.list()) do
      local marker = info.id == current and "%" or " "
      local dirty = info.modified and "+" or " "
      items[#items + 1] = string.format(
        "%s%s %d: %s%s",
        marker,
        dirty,
        info.id,
        info.name,
        info.path and (" -> " .. info.path) or ""
      )
    end
    ed.message(table.concat(items, "\n"), "info")
  elseif command == "bd" or command == "bclose" then
    if not buf.close(nil, force) then
      ed.message("buffer has unsaved changes (use :bd!)", "warn")
    end
  elseif command == "wa" or command == "wall" then
    for _, info in ipairs(buf.list()) do
      if info.path and info.modified then
        buf.save(info.id)
      end
    end
    ed.message("saved all buffers with a path", "info")
  elseif command == "set" then
    local name, value = rest:match("^(%S+)=(.*)$")
    if not name then
      name, value = rest:match("^(%S+)%s+(.*)$")
    end
    if not name then
      ed.message("usage: :set name=value", "warn")
      return
    end
    local parsed = value
    if value == "true" then
      parsed = true
    elseif value == "false" then
      parsed = false
    elseif tonumber(value) then
      parsed = tonumber(value)
    end
    ed.option(name, parsed)
  elseif command == "lua" then
    local chunk, load_error = load(rest, "=lua")
    if not chunk then
      ed.message(tostring(load_error), "error")
    else
      local ok, runtime_error = pcall(chunk)
      if not ok then
        ed.message(tostring(runtime_error), "error")
      end
    end
  elseif command == "source" then
    local chunk, load_error = loadfile(util.expand(rest))
    if not chunk then
      ed.message(tostring(load_error), "error")
    else
      local ok, runtime_error = pcall(chunk)
      if not ok then
        ed.message(tostring(runtime_error), "error")
      end
    end
  elseif command == "cd" then
    arang.fs.chdir(util.expand(rest))
  elseif command == "pwd" then
    ed.message(arang.fs.cwd(), "info")
  elseif command == "find" then
    require("arang.picker").open()
  elseif command == "help" then
    ed.message(
      "Arang " .. arang.version .. " · API docs: docs/API.md · runtime: " .. arang.config.runtime
        .. "\nkeys: C-o/C-p files · C-f find · C-g line · C-b explorer · C-k shortcuts"
        .. "\nedit: i insert · v/V visual · C-z undo · C-y redo · C-s save · C-q quit"
        .. "\nfiles: :e <path> · :w [path] · :saveas · :reload · :ls · :wa"
        .. "\nbuffers: :bn · :bp · :bd[!] · :q[!] · :qa[!]",
      "info"
    )
  elseif command == "version" then
    ed.message("Arang " .. arang.version, "info")
  else
    ed.message("unknown command: " .. tostring(command), "warn")
  end
end

function M.command_prompt()
  arang.ui.prompt({
    label = ":",
    on_submit = function(text)
      M.run_command(text)
    end,
  })
end

-- ---------------------------------------------------------------- key tables

local function digit(d)
  M.count = M.count .. d
end

local function zero()
  if M.count == "" then
    M.line_start()
  else
    M.count = M.count .. "0"
  end
end

local function op_zero()
  if M.count == "" then
    op_motion("0")
  else
    M.count = M.count .. "0"
  end
end

function M.normal_mode()
  if M.current == "insert" then
    local pos = current()
    if pos.col > 1 then
      buf.set_cursor(pos.line, pos.col - 1)
    end
  end
  M.set_mode("normal")
end

function M.delete_word_back()
  local pos = current()
  local text = text_at(pos.line)
  local col = pos.col
  while col > 1 and util.char_at(text, col - 1):match("%s") do
    col = col - 1
  end
  while col > 1 and not util.char_at(text, col - 1):match("%s") do
    col = col - 1
  end
  if col < pos.col then
    buf.delete(pos.line, col, pos.line, pos.col)
  elseif pos.col > 1 then
    buf.delete(pos.line, pos.col - 1, pos.line, pos.col)
  end
end

function M.insert_tab()
  local pos = current()
  local width = ed.option("tab_width") or 4
  local length = char_len(pos.line)
  local column = pos.col - 1
  local spaces = width - (column % width)
  buf.insert(string.rep(" ", spaces))
  local _ = length
end

function M.on_key(key)
  if M.current == "insert" then
    local ch = key == "Space" and " " or key
    if util.char_len(ch) == 1 and not ch:match("%c") then
      buf.insert(ch)
    end
  end
end

function M.on_paste(text)
  if M.current == "visual" then
    M.visual_apply("d")
  end
  buf.insert(text)
  if M.current ~= "insert" then
    M.set_mode("insert")
  end
end

local function bind(map, lhs, rhs)
  keys.bind(map, lhs, rhs)
end

local function bind_motion(map, lhs, fn)
  bind(map, lhs, with_count(fn))
end

local function bind_visual_motion(lhs, fn)
  bind("visual", lhs, visual(fn))
end

function M.setup()
  -- Normal mode ------------------------------------------------------
  for index = 1, 9 do
    bind("normal", tostring(index), function()
      digit(tostring(index))
    end)
  end
  bind("normal", "0", zero)

  bind_motion("normal", "h", M.left)
  bind_motion("normal", "j", M.down)
  bind_motion("normal", "k", M.up)
  bind_motion("normal", "l", M.right)
  bind_motion("normal", "Left", M.left)
  bind_motion("normal", "Down", M.down)
  bind_motion("normal", "Up", M.up)
  bind_motion("normal", "Right", M.right)

  bind_motion("normal", "w", M.word_forward)
  bind_motion("normal", "b", M.word_backward)
  bind_motion("normal", "e", M.word_end)
  bind("normal", "$", M.line_end)
  bind("normal", "^", M.first_nonblank)
  bind("normal", "gg", M.goto_first)
  bind("normal", "G", M.goto_last)
  bind("normal", "C-d", with_count(M.half_page_down))
  bind("normal", "C-u", with_count(M.half_page_up))
  bind("normal", "PageDown", with_count(M.half_page_down))
  bind("normal", "PageUp", with_count(M.half_page_up))

  bind("normal", "i", function()
    M.set_mode("insert")
  end)
  bind("normal", "a", function()
    local pos = current()
    local length = char_len(pos.line)
    if pos.col <= length then
      buf.set_cursor(pos.line, pos.col + 1)
    end
    M.set_mode("insert")
  end)
  bind("normal", "I", function()
    M.first_nonblank()
    M.set_mode("insert")
  end)
  bind("normal", "A", function()
    M.insert_line_end()
    M.set_mode("insert")
  end)
  bind("normal", "o", function()
    M.open_line(true)
  end)
  bind("normal", "O", function()
    M.open_line(false)
  end)

  bind("normal", "v", M.visual_mode)
  bind("normal", "V", M.visual_line_mode)
  bind("normal", "Esc", function()
    ed.clear_message()
    ed.clear_selection()
    M.count = ""
    M.preferred_col = nil
  end)

  bind("normal", "x", with_count(M.delete_char))
  bind("normal", "X", with_count(M.delete_back))
  bind("normal", "p", function()
    M.paste(false)
  end)
  bind("normal", "P", function()
    M.paste(true)
  end)
  bind("normal", "J", with_count(M.join_lines))
  bind("normal", "u", function()
    buf.undo()
  end)
  bind("normal", "C-r", function()
    buf.redo()
  end)
  bind("normal", "D", function()
    M.operator("d")
    op_motion("end")
  end)
  bind("normal", "C", function()
    M.operator("c")
    op_motion("end")
  end)
  bind("normal", "Y", function()
    M.operator("y")
    M.op_line()
  end)
  bind("normal", "S", function()
    M.operator("c")
    M.op_line()
  end)

  bind("normal", "d", function()
    M.operator("d")
  end)
  bind("normal", "y", function()
    M.operator("y")
  end)
  bind("normal", "c", function()
    M.operator("c")
  end)

  bind("normal", "C-s", "editor.save")
  bind("normal", "C-p", "picker.find")
  bind("normal", "Space f", "picker.find")
  bind("normal", "Space w", "editor.save")
  bind("normal", "C-c", function()
    M.quit(false)
  end)
  bind("normal", ":", M.command_prompt)
  bind("normal", "/", function()
    M.search_prompt(1)
  end)
  bind("normal", "?", function()
    M.search_prompt(-1)
  end)
  bind("normal", "n", function()
    M.find_next(M.search_dir)
  end)
  bind("normal", "N", function()
    M.find_next(-M.search_dir)
  end)

  -- Operator pending -------------------------------------------------
  for index = 1, 9 do
    bind("op", tostring(index), function()
      digit(tostring(index))
    end)
  end
  bind("op", "0", op_zero)
  bind("op", "d", M.op_line)
  bind("op", "y", M.op_line)
  bind("op", "c", M.op_line)
  bind("op", "w", function()
    op_motion("w")
  end)
  bind("op", "b", function()
    op_motion("b")
  end)
  bind("op", "e", function()
    op_motion("e")
  end)
  bind("op", "$", function()
    op_motion("end")
  end)
  bind("op", "^", function()
    op_motion("caret")
  end)
  bind("op", "j", function()
    op_motion("j")
  end)
  bind("op", "k", function()
    op_motion("k")
  end)
  bind("op", "G", function()
    op_motion("G")
  end)
  bind("op", "gg", function()
    op_motion("gg")
  end)
  bind("op", "Esc", function()
    restore_normal()
  end)

  -- Insert mode ------------------------------------------------------
  bind("insert", "Esc", M.normal_mode)
  bind("insert", "C-c", M.normal_mode)
  bind("insert", "BSpace", function()
    buf.delete_back(1)
  end)
  bind("insert", "Del", function()
    buf.delete_char(1)
  end)
  bind("insert", "Enter", function()
    buf.insert("\n")
  end)
  bind("insert", "Tab", M.insert_tab)
  bind("insert", "Left", function()
    M.left(1)
  end)
  bind("insert", "Right", function()
    M.right(1)
  end)
  bind("insert", "Up", function()
    M.up(1)
  end)
  bind("insert", "Down", function()
    M.down(1)
  end)
  bind("insert", "Home", M.line_start)
  bind("insert", "End", M.insert_line_end)
  bind("insert", "C-w", M.delete_word_back)
  bind("insert", "C-u", function()
    local pos = current()
    buf.delete(pos.line, 1, pos.line, pos.col)
  end)
  bind("insert", "C-s", "editor.save")
  bind("insert", "PageDown", function()
    M.half_page_down(1)
  end)
  bind("insert", "PageUp", function()
    M.half_page_up(1)
  end)

  -- Visual mode ------------------------------------------------------
  bind_visual_motion("h", M.left)
  bind_visual_motion("j", M.down)
  bind_visual_motion("k", M.up)
  bind_visual_motion("l", M.right)
  bind_visual_motion("w", M.word_forward)
  bind_visual_motion("b", M.word_backward)
  bind_visual_motion("e", M.word_end)
  bind_visual_motion("0", M.line_start)
  bind_visual_motion("^", M.first_nonblank)
  bind_visual_motion("$", M.line_end)
  bind_visual_motion("G", M.goto_last)
  bind_visual_motion("gg", M.goto_first)
  bind_visual_motion("Down", M.down)
  bind_visual_motion("Up", M.up)
  bind_visual_motion("Left", M.left)
  bind_visual_motion("Right", M.right)
  for index = 1, 9 do
    bind("visual", tostring(index), function()
      digit(tostring(index))
    end)
  end
  bind("visual", "0", zero)
  bind("visual", "d", function()
    M.visual_apply("d")
  end)
  bind("visual", "x", function()
    M.visual_apply("d")
  end)
  bind("visual", "y", function()
    M.visual_apply("y")
  end)
  bind("visual", "c", function()
    M.visual_apply("c")
  end)
  bind("visual", "o", M.visual_swap)
  bind("visual", "v", M.visual_mode)
  bind("visual", "V", M.visual_line_mode)
  bind("visual", "Esc", function()
    M.set_mode("normal")
  end)

  -- Events -----------------------------------------------------------
  arang.cmd.register("editor.save", M.save)
  arang.cmd.register("editor.save_as", M.save_as_prompt)
  arang.cmd.register("editor.reload", function()
    M.reload(false)
  end)
  arang.cmd.register("editor.buffers", function()
    M.run_command("ls")
  end)
  arang.cmd.register("editor.quit", function()
    M.quit(false)
  end)
  arang.cmd.register("editor.command", M.command_prompt)
  arang.cmd.register("editor.find", function()
    require("arang.picker").open()
  end)
  arang.cmd.register("mode.normal", M.normal_mode)
  arang.cmd.register("mode.insert", function()
    M.set_mode("insert")
  end)
  arang.cmd.register("mode.visual", M.visual_mode)

  arang.on("key", M.on_key)
  arang.on("paste", M.on_paste)
  arang.on("buffer:open", function()
    M.set_mode("normal")
    buf.set_cursor(1, 1)
  end)

  M.set_mode("normal")
end

return M
