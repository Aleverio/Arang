-- Arang's default runtime.
--
-- This file is ordinary Lua loaded after the kernel starts. Nothing here is
-- privileged: you can replace it with your own `init.lua` via `--runtime`, or
-- override any piece from your user config. The kernel only provides buffers,
-- keymaps, prompts and rendering primitives.

local editor = arang.editor

-- Defaults ---------------------------------------------------------------
editor.option("line_numbers", true)
editor.option("relative_numbers", false)
editor.option("tab_width", 4)
editor.option("scroll_margin", 3)
editor.option("mode", "normal")

-- Components -------------------------------------------------------------
-- Order matters for overlays: later components paint on top of earlier ones.
require("arang.theme")
require("arang.ui").setup()
require("arang.syntax").setup()
require("arang.mode").setup()
require("arang.picker").setup()
require("arang.explorer").setup()
require("arang.shortcuts").setup()
require("arang.welcome").setup()

-- A couple of top-level aliases so `:lua arang.cmd.run("save")` works too.
arang.cmd.register("save", function()
  arang.cmd.run("editor.save")
end)

arang.log.debug("runtime loaded from " .. tostring(arang.config.runtime))
