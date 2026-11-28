-- The default look: a statusline and command line.
--
-- Every hook here is optional. Replace them, stack your own, or delete this
-- file and call `arang.ui.statusline` yourself.

local util = require("arang.util")

local M = {}

local mode_labels = {
  normal = " NORMAL ",
  insert = " INSERT ",
  visual = " VISUAL ",
  op = " PENDING ",
  picker = " FIND ",
}

local mode_colors = {
  normal = { fg = "#1d2021", bg = "#83a598", bold = true },
  insert = { fg = "#1d2021", bg = "#b8bb26", bold = true },
  visual = { fg = "#1d2021", bg = "#fabd2f", bold = true },
  op = { fg = "#1d2021", bg = "#fe8019", bold = true },
  picker = { fg = "#1d2021", bg = "#d3869b", bold = true },
}

local bar = { fg = "#ebdbb2", bg = "#32302f" }
local muted = { fg = "#928374", bg = "#32302f" }
local accent = { fg = "#8ec07c", bg = "#32302f" }

local function mode_name()
  return arang.editor.option("mode") or "normal"
end

local function percent(ctx)
  if ctx.total_lines <= 1 then
    return "All"
  end
  return tostring(math.floor((ctx.line / ctx.total_lines) * 100)) .. "%"
end

local function statusline(ctx)
  local mode = mode_name()
  local info = arang.buffer.info() or {}
  local name = info.name or "[No Name]"
  local segments = {}

  segments[#segments + 1] = {
    text = mode_labels[mode] or (" " .. mode:upper() .. " "),
    style = mode_colors[mode] or mode_colors.normal,
  }

  segments[#segments + 1] = {
    text = " " .. name .. (ctx.modified and " [+]" or "") .. " ",
    style = bar,
  }

  if #arang.editor.pending() > 0 then
    segments[#segments + 1] = {
      text = " " .. arang.editor.pending(),
      style = { fg = "#fe8019", bg = "#32302f", bold = true },
    }
  end

  segments[#segments + 1] = {
    text = " " .. percent(ctx) .. " ",
    style = accent,
    align = "right",
  }
  segments[#segments + 1] = {
    text = string.format(" %d:%d ", ctx.line, ctx.col),
    style = bar,
    align = "right",
  }
  segments[#segments + 1] = {
    text = " " .. (ctx.filetype or "text") .. " ",
    style = muted,
    align = "right",
  }

  return segments
end

local function cmdline(ctx)
  local picker = require("arang.picker")
  if picker.is_active() then
    return {}
  end

  local search = require("arang.mode").search
  if search and search ~= "" then
    return {
      {
        text = " /" .. search .. " ",
        style = { fg = "#fabd2f", bg = "#32302f" },
      },
    }
  end

  if #ctx.pending > 0 then
    return {
      {
        text = " " .. ctx.pending,
        style = { fg = "#fe8019", bg = "#32302f", bold = true },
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
