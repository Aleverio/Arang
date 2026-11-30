-- Shared visual language for the default runtime UI.
--
-- Everything here is plain Lua data. No Rust side knows about these colors,
-- and no component is required to use them. Keeping the palette in one place
-- makes the editor feel like one product instead of a pile of overlays.

local M = {}

M.palette = {
  bg = "#0d1117",
  panel = "#131a23",
  panel_alt = "#18212c",
  border = "#2b3947",
  border_focus = "#4d6a83",
  text = "#cbd5e1",
  bright = "#e6eef7",
  muted = "#718298",
  faint = "#445465",
  accent = "#7fb3d5",
  accent_dim = "#4f7794",
  warn = "#c79a9a",
}

local p = M.palette

M.base = { fg = p.text, bg = p.bg }
M.muted = { fg = p.muted, bg = p.bg }
M.accent = { fg = p.accent, bg = p.bg }
M.bright = { fg = p.bright, bg = p.bg }
M.panel = { fg = p.text, bg = p.panel }
M.panel_muted = { fg = p.muted, bg = p.panel }
M.selected = { fg = p.bright, bg = p.border_focus, bold = true }
M.border = { fg = p.border, bg = p.bg }
M.border_focus = { fg = p.border_focus, bg = p.panel }
M.key = { fg = p.accent, bg = p.panel, bold = true }
M.value = { fg = p.text, bg = p.panel }
M.header = { fg = p.bright, bg = p.panel_alt, bold = true }

M.mode = {
  normal = { fg = p.bg, bg = p.accent_dim, bold = true },
  insert = { fg = p.bg, bg = p.text, bold = true },
  visual = { fg = p.bg, bg = p.muted, bold = true },
  picker = { fg = p.bg, bg = p.accent, bold = true },
  dashboard = { fg = p.bg, bg = p.border_focus, bold = true },
  explorer = { fg = p.bg, bg = p.muted, bold = true },
  shortcuts = { fg = p.bg, bg = p.accent_dim, bold = true },
  op = { fg = p.bg, bg = p.warn, bold = true },
}

--- Build a style table from a foreground, background and optional flags.
function M.make(fg, bg, flags)
  local style = { fg = fg, bg = bg }
  if flags then
    for key, value in pairs(flags) do
      style[key] = value
    end
  end
  return style
end

--- Style for a mode chip in the status line.
function M.mode_style(mode)
  return M.mode[mode] or M.mode.normal
end

return M
