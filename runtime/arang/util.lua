local M = {}

function M.split(text, separator)
  local parts = {}
  local from = 1
  while true do
    local start, stop = string.find(text, separator, from, true)
    if not start then
      parts[#parts + 1] = string.sub(text, from)
      break
    end
    parts[#parts + 1] = string.sub(text, from, start - 1)
    from = stop + 1
  end
  return parts
end

function M.trim(text)
  return (string.gsub(text, "^%s*(.-)%s*$", "%1"))
end

function M.starts_with(text, prefix)
  return string.sub(text, 1, #prefix) == prefix
end

function M.ends_with(text, suffix)
  return suffix == "" or string.sub(text, -#suffix) == suffix
end

function M.join(list, separator)
  return table.concat(list, separator)
end

function M.basename(path)
  return (string.gsub(path, ".*/", ""))
end

function M.dirname(path)
  local directory = string.match(path, "^(.*)/[^/]*$")
  if directory == nil or directory == "" then
    return "."
  end
  return directory
end

function M.ext(path)
  return string.match(path, "%.([%w_]+)$")
end

function M.expand(path)
  if string.sub(path, 1, 1) == "~" then
    local home = os.getenv("HOME") or ""
    return home .. string.sub(path, 2)
  end
  return path
end

function M.clamp(value, low, high)
  if value < low then
    return low
  elseif value > high then
    return high
  end
  return value
end

function M.char_len(text)
  if utf8 and utf8.len then
    return utf8.len(text) or #text
  end
  return #text
end

function M.byte_offset(text, char_index)
  if not utf8 or not utf8.offset then
    return math.min(char_index, #text + 1)
  end
  return utf8.offset(text, char_index) or (#text + 1)
end

function M.byte_to_char(text, byte_index)
  if byte_index <= 1 then
    return 1
  end
  local prefix = string.sub(text, 1, byte_index - 1)
  return M.char_len(prefix) + 1
end

-- Character based substring. `first` and `last` are 1-based, inclusive.
function M.sub(text, first, last)
  last = last or M.char_len(text)
  if last < first then
    return ""
  end
  local a = M.byte_offset(text, first)
  local b = M.byte_offset(text, last + 1)
  return string.sub(text, a, b - 1)
end

function M.char_at(text, index)
  return M.sub(text, index, index)
end

return M
