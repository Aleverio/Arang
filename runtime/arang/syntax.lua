-- Lightweight, per-line syntax highlighting.
--
-- This is deliberately not a parser. It is a small tokenizer plus a rule API,
-- so plugins can add their own filetypes in a few lines:
--
--   require("arang.syntax").add_rule("lua", "%f[%a]mykw%f[%A]", { fg = "#ff0000" })

local util = require("arang.util")
local theme = require("arang.theme")

local M = {}

local p = theme.palette

M.palette = {
  comment = { fg = p.faint, italic = true },
  string = { fg = p.accent_dim },
  number = { fg = p.bright },
  keyword = { fg = p.accent, bold = true },
  type = { fg = p.text },
  constant = { fg = p.bright, bold = true },
  function_name = { fg = p.bright, bold = true },
  heading = { fg = p.accent, bold = true },
  link = { fg = p.accent, underline = true },
  quote = { fg = p.muted, italic = true },
}

local extras = {}
local languages = {}

local function set_of(words)
  local set = {}
  for _, word in ipairs(words) do
    set[word] = true
  end
  return set
end

local function language(opts)
  opts.keywords = set_of(opts.keywords or {})
  opts.types = set_of(opts.types or {})
  opts.constants = set_of(opts.constants or {})
  return opts
end

languages.lua = language({
  line_comment = "--",
  block_comment = { "--[[", "]]" },
  strings = { '"', "'" },
  keywords = {
    "and", "break", "do", "else", "elseif", "end", "for", "function", "goto", "if",
    "in", "local", "not", "or", "repeat", "return", "then", "until", "while", "self",
  },
  types = { "string", "table", "number", "boolean", "thread", "userdata" },
  constants = { "true", "false", "nil" },
})

languages.rust = language({
  line_comment = "//",
  block_comment = { "/*", "*/" },
  strings = { '"', "'" },
  keywords = {
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
    "extern", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut",
    "pub", "ref", "return", "static", "struct", "super", "trait", "type", "unsafe", "use",
    "where", "while", "macro_rules",
  },
  types = {
    "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize",
    "f32", "f64", "bool", "char", "str", "String", "Vec", "Option", "Result", "Box", "Rc",
    "Arc", "HashMap", "BTreeMap", "Self",
  },
  constants = { "true", "false", "None", "Some", "Ok", "Err" },
})

languages.python = language({
  line_comment = "#",
  strings = { '"""', "'''", '"', "'" },
  keywords = {
    "def", "class", "return", "if", "elif", "else", "for", "while", "in", "not", "and", "or",
    "is", "import", "from", "as", "with", "try", "except", "finally", "raise", "lambda",
    "yield", "pass", "break", "continue", "global", "nonlocal", "assert", "del", "async",
    "await", "match", "case",
  },
  types = { "int", "str", "float", "bool", "list", "dict", "set", "tuple", "bytes", "object" },
  constants = { "None", "True", "False", "self" },
})

languages.javascript = language({
  line_comment = "//",
  block_comment = { "/*", "*/" },
  strings = { '"', "'", "`" },
  keywords = {
    "function", "var", "let", "const", "if", "else", "for", "while", "do", "return", "class",
    "new", "this", "typeof", "instanceof", "in", "of", "null", "undefined", "import",
    "export", "from", "default", "async", "await", "try", "catch", "finally", "throw",
    "switch", "case", "break", "continue", "yield", "super", "extends", "static", "get",
    "set", "delete", "void",
  },
  types = {
    "Array", "Object", "String", "Number", "Boolean", "Promise", "Map", "Set", "Symbol",
  },
  constants = { "true", "false", "null", "undefined" },
})

languages.typescript = language({
  line_comment = "//",
  block_comment = { "/*", "*/" },
  strings = { '"', "'", "`" },
  keywords = {
    "function", "var", "let", "const", "if", "else", "for", "while", "do", "return", "class",
    "new", "this", "typeof", "instanceof", "in", "of", "import", "export", "from", "default",
    "async", "await", "try", "catch", "finally", "throw", "switch", "case", "break",
    "continue", "yield", "super", "extends", "static", "interface", "type", "enum",
    "implements", "public", "private", "protected", "readonly", "namespace", "declare",
    "abstract", "as", "any", "unknown", "never",
  },
  types = { "string", "number", "boolean", "void", "object", "Array", "Promise", "Map", "Set" },
  constants = { "true", "false", "null", "undefined" },
})

languages.c = language({
  line_comment = "//",
  block_comment = { "/*", "*/" },
  strings = { '"', "'" },
  keywords = {
    "int", "char", "float", "double", "void", "long", "short", "unsigned", "signed", "if",
    "else", "for", "while", "do", "return", "break", "continue", "switch", "case", "default",
    "struct", "union", "enum", "typedef", "static", "extern", "const", "sizeof", "goto",
  },
  types = { "size_t", "int8_t", "int16_t", "int32_t", "int64_t", "uint8_t", "uint32_t" },
  constants = { "NULL", "true", "false" },
})

languages.cpp = language({
  line_comment = "//",
  block_comment = { "/*", "*/" },
  strings = { '"', "'" },
  keywords = {
    "int", "char", "float", "double", "void", "long", "short", "unsigned", "signed", "if",
    "else", "for", "while", "do", "return", "break", "continue", "switch", "case", "default",
    "struct", "union", "enum", "typedef", "static", "extern", "const", "sizeof", "goto",
    "class", "public", "private", "protected", "virtual", "override", "new", "delete",
    "namespace", "template", "typename", "using", "try", "catch", "throw", "auto",
    "constexpr", "nullptr", "this",
  },
  types = { "std", "string", "vector", "map", "unique_ptr", "shared_ptr" },
  constants = { "true", "false", "nullptr" },
})

languages.go = language({
  line_comment = "//",
  block_comment = { "/*", "*/" },
  strings = { '"', "`" },
  keywords = {
    "package", "import", "func", "var", "const", "type", "struct", "interface", "map", "chan",
    "go", "defer", "if", "else", "for", "range", "return", "break", "continue", "switch",
    "case", "default", "select", "fallthrough",
  },
  types = { "string", "int", "int64", "float64", "bool", "byte", "rune", "error" },
  constants = { "nil", "true", "false", "iota" },
})

languages.sh = language({
  line_comment = "#",
  strings = { '"', "'" },
  keywords = {
    "if", "then", "else", "elif", "fi", "for", "while", "do", "done", "case", "esac",
    "function", "return", "local", "export", "in", "select", "until",
  },
  types = {},
  constants = { "true", "false" },
})

languages.json = language({
  strings = { '"' },
  keywords = {},
  types = {},
  constants = { "true", "false", "null" },
})

languages.toml = language({
  line_comment = "#",
  strings = { '"', "'" },
  keywords = { "true", "false" },
  types = {},
  constants = { "true", "false" },
})

languages.yaml = language({
  line_comment = "#",
  strings = { '"', "'" },
  keywords = {},
  types = {},
  constants = { "true", "false", "null", "yes", "no", "on", "off" },
})

languages.sql = language({
  line_comment = "--",
  strings = { "'", '"' },
  keywords = {
    "select", "from", "where", "insert", "into", "values", "update", "set", "delete", "create",
    "table", "drop", "alter", "add", "join", "left", "right", "inner", "outer", "on", "group",
    "by", "order", "having", "limit", "offset", "as", "and", "or", "not", "distinct", "union",
    "all", "primary", "key", "foreign", "references",
  },
  types = { "int", "text", "varchar", "boolean", "timestamp", "serial" },
  constants = { "null", "true", "false" },
})

languages.markdown = language({
  strings = {},
  keywords = {},
  types = {},
  constants = {},
})

local function add_extra(filetype, pattern, style)
  extras[filetype] = extras[filetype] or {}
  table.insert(extras[filetype], { pattern = pattern, style = style })
end

add_extra("markdown", "^#+%s+.*", M.palette.heading)
add_extra("markdown", "^```.*", M.palette.comment)
add_extra("markdown", "^>%s.*", M.palette.quote)
add_extra("markdown", "`[^`]+`", M.palette.string)
add_extra("markdown", "%*%*[^%*]+%*%*", { fg = "#d5c4a1", bold = true })
add_extra("markdown", "%[[^%]]+%]%([^%)]+%)", M.palette.link)
add_extra("markdown", "^%-%-%-+$", M.palette.comment)

local function scan_string(line, start, delimiter)
  local length = util.char_len(line)
  local index = start + util.char_len(delimiter)
  local delim_length = util.char_len(delimiter)
  while index <= length do
    local ch = util.char_at(line, index)
    if ch == "\\" then
      index = index + 2
    elseif util.sub(line, index, index + delim_length - 1) == delimiter then
      return index + delim_length - 1
    else
      index = index + 1
    end
  end
  return length
end

local function tokenize(line, lang)
  local spans = {}
  local length = util.char_len(line)
  local index = 1
  local comment = lang.line_comment
  local block = lang.block_comment
  local strings = lang.strings or { '"', "'" }

  while index <= length do
    local ch = util.char_at(line, index)
    local matched = false

    if comment and util.sub(line, index, index + util.char_len(comment) - 1) == comment then
      spans[#spans + 1] = {
        start = util.byte_offset(line, index),
        stop = #line,
        style = M.palette.comment,
      }
      break
    end

    if block and util.sub(line, index, index + #block[1] - 1) == block[1] then
      local close = string.find(line, block[2], util.byte_offset(line, index) + #block[1], true)
      local stop_byte = close and (close + #block[2] - 1) or #line
      spans[#spans + 1] = {
        start = util.byte_offset(line, index),
        stop = stop_byte,
        style = M.palette.comment,
      }
      index = util.byte_to_char(line, stop_byte + 1)
      matched = true
    end

    if not matched then
      for _, delimiter in ipairs(strings) do
        if util.sub(line, index, index + util.char_len(delimiter) - 1) == delimiter then
          local stop = scan_string(line, index, delimiter)
          spans[#spans + 1] = {
            start = util.byte_offset(line, index),
            stop = util.byte_offset(line, stop) + util.char_len(util.char_at(line, stop)) - 1,
            style = M.palette.string,
          }
          index = stop + 1
          matched = true
          break
        end
      end
    end

    if not matched then
      if ch:match("%d") then
        local start = index
        while index <= length do
          local current = util.char_at(line, index)
          local previous = index > start and util.char_at(line, index - 1) or ""
          if current:match("[%w_%.]") then
            index = index + 1
          elseif (current == "+" or current == "-") and previous:match("[eE]") then
            index = index + 1
          else
            break
          end
        end
        spans[#spans + 1] = {
          start = util.byte_offset(line, start),
          stop = util.byte_offset(line, index) - 1,
          style = M.palette.number,
        }
      elseif ch:match("[%a_]") then
        local start = index
        while index <= length and util.char_at(line, index):match("[%w_]") do
          index = index + 1
        end
        local word = util.sub(line, start, index - 1)
        local style = nil
        if lang.keywords[word] then
          style = M.palette.keyword
        elseif lang.types[word] then
          style = M.palette.type
        elseif lang.constants[word] then
          style = M.palette.constant
        elseif util.char_at(line, index) == "(" then
          style = M.palette.function_name
        end
        if style then
          spans[#spans + 1] = {
            start = util.byte_offset(line, start),
            stop = util.byte_offset(line, index) - 1,
            style = style,
          }
        end
      else
        index = index + 1
      end
    end
  end

  return spans
end

function M.setup()
  arang.ui.highlight(function(line, _number, filetype, _buffer)
    local filetype_name = filetype or ""
    local spans = {}

    local rules = extras[filetype_name]
    if rules then
      for _, rule in ipairs(rules) do
        local init = 1
        while init <= #line do
          local start, stop = string.find(line, rule.pattern, init)
          if not start then
            break
          end
          spans[#spans + 1] = { start = start, stop = stop, style = rule.style }
          init = stop + 1
        end
      end
    end

    local lang = languages[filetype_name]
    if lang then
      local tokens = tokenize(line, lang)
      for _, span in ipairs(tokens) do
        spans[#spans + 1] = span
      end
    end

    return spans
  end)
end

--- Add a per-line pattern rule for a filetype. `pattern` is a Lua pattern.
function M.add_rule(filetype, pattern, style)
  add_extra(filetype, pattern, style)
end

--- Register a whole language table (advanced).
function M.add_language(name, opts)
  languages[name] = language(opts)
end

return M
