-- The default look: an informative status line and a quiet command line.
--
-- Every hook here is optional. Replace them, stack your own, or delete this
-- file and call `arang.ui.statusline` yourself.

local theme = require("arang.theme")

local M = {}

local mode_labels = {
  normal = " NORMAL ",
  insert = " INSERT ",
  visual = " VISUAL ",
  op = " PENDING ",
  picker = " FIND ",
  dashboard = " START ",
  explorer = " TREE ",
  shortcuts = " KEYS ",
}

local function mode_name()
  -- Shell overlays use their own keymaps without changing the editor mode, so
  -- the status line asks them directly instead of trusting the editor option.
  if require("arang.explorer").active then
    return "explorer"
  end
  if require("arang.shortcuts").active then
    return "shortcuts"
  end
  if require("arang.welcome").active then
    return "dashboard"
  end
  return arang.editor.option("mode") or "normal"
end

local function shell_active()
  return require("arang.explorer").active
    or require("arang.shortcuts").active
    or require("arang.welcome").active
end

local function percent(ctx)
  if ctx.total_lines <= 1 then
    return "ALL"
  end
  return tostring(math.floor((ctx.line / ctx.total_lines) * 100)) .. "%"
end

local function buffer_position()
  local list = arang.buffer.list()
  local current = arang.buffer.current()
  local index = 1
  for position, info in ipairs(list) do
    if info.id == current then
      index = position
      break
    end
  end
  return index, math.max(1, #list)
end

local function statusline(ctx)
  local mode = mode_name()
  local info = arang.buffer.info() or {}
  local name = info.name or "[No Name]"
  local index, total = buffer_position()
  local segments = {}

  segments[#segments + 1] = {
    text = mode_labels[mode] or (" " .. mode:upper() .. " "),
    style = theme.mode_style(mode),
  }

  segments[#segments + 1] = {
    text = " " .. name .. (ctx.modified and " +" or "") .. " ",
    style = theme.base,
  }

  if #arang.editor.pending() > 0 then
    segments[#segments + 1] = {
      text = " " .. arang.editor.pending() .. " ",
      style = { fg = theme.palette.warn, bg = theme.palette.bg, bold = true },
    }
  end

  segments[#segments + 1] = {
    text = string.format(" buf %d/%d ", index, total),
    style = theme.muted,
    align = "right",
  }
  segments[#segments + 1] = {
    text = " " .. percent(ctx) .. " ",
    style = theme.accent,
    align = "right",
  }
  segments[#segments + 1] = {
    text = string.format(" ln %d, col %d ", ctx.line, ctx.col),
    style = theme.base,
    align = "right",
  }
  segments[#segments + 1] = {
    text = " " .. (ctx.filetype or "text") .. " ",
    style = theme.muted,
    align = "right",
  }
  segments[#segments + 1] = {
    text = " F1 keys ",
    style = theme.accent,
    align = "right",
  }

  return segments
end

local function cmdline(ctx)
  local picker = require("arang.picker")
  if picker.is_active() or shell_active() then
    return {}
  end

  local search = require("arang.mode").search
  if search and search ~= "" then
    return {
      {
        text = " /" .. search .. " ",
        style = { fg = theme.palette.accent, bg = theme.palette.bg },
      },
    }
  end

  if #ctx.pending > 0 then
    return {
      {
        text = " " .. ctx.pending,
        style = { fg = theme.palette.bright, bg = theme.palette.bg, bold = true },
      },
    }
  end

  if ctx.width >= 64 then
    return {
      {
        text = " C-b explorer   C-o open   C-s save   F1 shortcuts ",
        style = theme.muted,
        align = "right",
      },
    }
  end

  return {}
end

function M.setup()
  arang.ui.statusline(statusline)
  arang.ui.cmdline(cmdline)
end

return M
