//! The Lua host: loads the runtime, owns the Lua state, routes input, and
//! turns plugin state into render data.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use anyhow::{anyhow, Context};
use arang_core::command::COMMAND_SOURCE_CORE;
use arang_core::util::{display_width, number_width};
use arang_core::{BuildProfile, Cursor, Editor, Keymaps, MessageLevel, Outcome, StyleSpec};
use mlua::{Function, Lua, MultiValue, Table, Value};

use crate::api;
use crate::convert::{buffer_info, segments, spans, style};
use crate::prelude::PRELUDE;
use crate::render::{
    cursor_tuple, Align, ByteSpan, CharSpan, DrawOp, PromptView, RenderLine, Segment, ViewData,
};
use crate::shared::Shared;

fn lua_error(error: mlua::Error) -> anyhow::Error {
    anyhow!("{error}")
}

#[derive(Clone, Debug)]
pub struct HostOptions {
    pub runtime_dir: PathBuf,
    pub config_dir: Option<PathBuf>,
    pub config_file: Option<PathBuf>,
    pub load_user_config: bool,
    pub project_config: bool,
    pub plugin_dir: Option<PathBuf>,
    pub log_path: Option<PathBuf>,
    /// Resource profile applied to the editor and module registry.
    pub profile: BuildProfile,
    /// `-c` snippets, executed after configs and before files are opened.
    pub commands: Vec<String>,
    pub files: Vec<PathBuf>,
}

impl HostOptions {
    pub fn new(runtime_dir: impl Into<PathBuf>) -> Self {
        Self {
            runtime_dir: runtime_dir.into(),
            config_dir: None,
            config_file: None,
            load_user_config: true,
            project_config: false,
            plugin_dir: None,
            log_path: None,
            profile: BuildProfile::Full,
            commands: Vec::new(),
            files: Vec::new(),
        }
    }
}

pub struct Host {
    lua: Lua,
    shared: Rc<Shared>,
    runtime_dir: PathBuf,
    load_errors: Vec<String>,
    config_files: Vec<PathBuf>,
    hook_errors: RefCell<HashSet<String>>,
}

impl Host {
    pub fn new(options: HostOptions) -> anyhow::Result<Self> {
        let shared = Shared::new(
            options.runtime_dir.clone(),
            options.config_dir.clone(),
            options.config_file.clone(),
            options.log_path.clone(),
        );
        shared
            .module_registry
            .borrow_mut()
            .set_profile(options.profile);
        shared
            .editor
            .borrow_mut()
            .set_budget(options.profile.budget());
        let lua = Lua::new();
        api::install(&lua, &shared).map_err(lua_error)?;

        let mut host = Self {
            lua,
            shared,
            runtime_dir: options.runtime_dir.clone(),
            load_errors: Vec::new(),
            config_files: Vec::new(),
            hook_errors: RefCell::new(HashSet::new()),
        };

        host.setup_package_path(options.project_config)
            .map_err(lua_error)?;
        host.exec(PRELUDE, "@arang/prelude")
            .context("failed to install the Lua prelude")?;
        host.load_runtime()?;
        host.load_configs(&options)?;
        host.open_files(&options.files)?;
        host.emit("startup", Vec::new())?;
        Ok(host)
    }

    // ------------------------------------------------------------------ setup

    fn setup_package_path(&mut self, project_config: bool) -> mlua::Result<()> {
        let package: Table = self.lua.globals().get("package")?;
        let existing: String = package.get("path")?;
        let mut paths: Vec<String> = Vec::new();

        let mut add_dir = |dir: &Path| {
            paths.push(format!("{}/?.lua", dir.display()));
            paths.push(format!("{}/?/init.lua", dir.display()));
        };

        if let Some(dir) = &self.shared.config_dir {
            add_dir(dir);
            add_dir(&dir.join("plugins"));
        }
        if project_config {
            add_dir(&std::env::current_dir().unwrap_or_default().join(".arang"));
        }
        add_dir(&self.runtime_dir);
        paths.push(existing);
        package.set("path", paths.join(";"))?;
        Ok(())
    }

    fn load_runtime(&mut self) -> anyhow::Result<()> {
        let init = self.runtime_dir.join("init.lua");
        let source = fs::read_to_string(&init)
            .with_context(|| format!("cannot read runtime at {}", init.display()))?;
        self.exec(&source, &init.display().to_string())
            .with_context(|| format!("runtime error in {}", init.display()))?;
        Ok(())
    }

    fn load_configs(&mut self, options: &HostOptions) -> anyhow::Result<()> {
        if options.load_user_config {
            let path = match &options.config_file {
                Some(path) => Some(path.clone()),
                None => self
                    .shared
                    .config_dir
                    .as_ref()
                    .map(|dir| dir.join("init.lua")),
            };
            if let Some(path) = path {
                let required = options.config_file.is_some();
                if path.exists() {
                    self.load_file(&path);
                } else if required {
                    self.record_error(format!("config not found: {}", path.display()));
                }
            }
        }

        if options.project_config {
            let path = std::env::current_dir()
                .unwrap_or_default()
                .join(".arang")
                .join("init.lua");
            if path.exists() {
                self.load_file(&path);
            }
        }

        if let Some(dir) = &options.plugin_dir {
            if dir.is_dir() {
                let mut plugins: Vec<PathBuf> = fs::read_dir(dir)
                    .map(|entries| {
                        entries
                            .filter_map(|entry| entry.ok())
                            .map(|entry| entry.path())
                            .filter(|path| path.extension().is_some_and(|ext| ext == "lua"))
                            .collect()
                    })
                    .unwrap_or_default();
                plugins.sort();
                for plugin in plugins {
                    let stem = plugin
                        .file_stem()
                        .and_then(|name| name.to_str())
                        .unwrap_or("unknown");
                    self.load_file_as(&format!("plugin.{stem}"), &plugin);
                }
            }
        }

        for command in &options.commands {
            if let Err(error) = self.eval(command) {
                self.record_error(format!("-c: {error}"));
            }
        }

        Ok(())
    }

    fn open_files(&mut self, files: &[PathBuf]) -> anyhow::Result<()> {
        for file in files {
            let result = self.shared.editor.borrow_mut().open_or_create_path(file);
            match result {
                Ok(id) => {
                    self.emit("buffer:open", vec![Value::Integer(id as i64)])?;
                    self.emit_event(&arang_core::Event::BufferOpened { id: id as u64 })?;
                }
                Err(error) => self.record_error(error.to_string()),
            }
        }
        Ok(())
    }

    fn load_file(&mut self, path: &Path) {
        self.load_file_as(COMMAND_SOURCE_CORE, path);
    }

    /// Load a Lua file under an explicit owner. Builtin/runtime/config files
    /// keep the trusted owner; plugin files are loaded as community owners.
    fn load_file_as(&mut self, owner: &str, path: &Path) {
        match fs::read_to_string(path) {
            Ok(source) => {
                self.config_files.push(path.to_path_buf());
                if let Err(error) = self.exec_as(owner, &source, &path.display().to_string()) {
                    self.record_error(format!("{}: {error}", path.display()));
                }
            }
            Err(error) => self.record_error(format!("{}: {error}", path.display())),
        }
    }

    fn exec_as(&mut self, owner: &str, source: &str, name: &str) -> anyhow::Result<()> {
        self.ensure_owner_declared(owner)?;
        let previous = self.owner()?;
        self.set_owner(owner)?;
        let result = self.exec(source, name);
        self.set_owner(&previous)?;
        result
    }

    /// First execution under an unknown owner declares it as community.
    /// Legacy Lua code that only assigns `current_owner` stays undeclared
    /// (and therefore trusted), which keeps old runtime/config code working.
    fn ensure_owner_declared(&self, owner: &str) -> anyhow::Result<()> {
        if arang_core::command::is_trusted_owner(owner) {
            return Ok(());
        }
        let arang: Table = self.lua.globals().get("__arang").map_err(lua_error)?;
        let meta: Table = arang.get("owner_meta").map_err(lua_error)?;
        if meta
            .get::<Option<Table>>(owner)
            .map_err(lua_error)?
            .is_some()
        {
            return Ok(());
        }
        self.as_core_owner(|this| -> mlua::Result<()> {
            let arang: Table = this.lua.globals().get("arang")?;
            let cap: Table = arang.get("cap")?;
            let declare: Function = cap.get("declare")?;
            let opts = this.lua.create_table()?;
            opts.set("namespace", owner.to_string())?;
            opts.set("trusted", false)?;
            declare.call::<u64>((owner.to_string(), opts))?;
            Ok(())
        })
    }

    fn exec(&mut self, source: &str, name: &str) -> anyhow::Result<()> {
        self.lua
            .load(source)
            .set_name(name.to_string())
            .exec()
            .map_err(|error| anyhow!("{error}"))
    }

    fn record_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.shared.log("error", &message);
        self.load_errors.push(message.clone());
        self.shared
            .editor
            .borrow_mut()
            .set_message(message, MessageLevel::Error);
    }

    // ------------------------------------------------------------------- info

    pub fn load_errors(&self) -> &[String] {
        &self.load_errors
    }

    pub fn config_files(&self) -> &[PathBuf] {
        &self.config_files
    }

    pub fn runtime_dir(&self) -> &Path {
        &self.runtime_dir
    }

    pub fn profile(&self) -> BuildProfile {
        self.shared.module_registry.borrow().profile()
    }

    pub fn lua(&self) -> &Lua {
        &self.lua
    }

    pub fn editor(&self) -> Rc<RefCell<Editor>> {
        self.shared.editor.clone()
    }

    pub fn keymaps(&self) -> Rc<RefCell<Keymaps>> {
        self.shared.keymaps.clone()
    }

    pub fn revision(&self) -> u64 {
        self.shared.editor.borrow().revision()
    }

    pub fn should_quit(&self) -> bool {
        self.shared.editor.borrow().should_quit()
    }

    pub fn exit_code(&self) -> i32 {
        self.shared.editor.borrow().exit_code()
    }

    pub fn set_size(&self, width: u16, height: u16) {
        self.shared.size.set((width, height));
    }

    pub fn log(&self, level: &str, message: &str) {
        self.shared.log(level, message);
    }

    /// Current Lua owner (P1D metadata); "global" when unset.
    pub fn owner(&self) -> anyhow::Result<String> {
        let arang: Table = self.lua.globals().get("__arang").map_err(lua_error)?;
        let helper: Function = arang.get("owner_or_default").map_err(lua_error)?;
        helper.call::<String>(()).map_err(lua_error)
    }

    fn set_owner(&self, owner: &str) -> anyhow::Result<()> {
        let arang: Table = self.lua.globals().get("__arang").map_err(lua_error)?;
        arang
            .set("current_owner", owner.to_string())
            .map_err(lua_error)
    }

    fn as_core_owner<T>(&self, f: impl FnOnce(&Self) -> mlua::Result<T>) -> anyhow::Result<T> {
        let previous = self.owner()?;
        self.set_owner(COMMAND_SOURCE_CORE)?;
        let result = f(self);
        self.set_owner(&previous)?;
        result.map_err(lua_error)
    }

    /// Grant capabilities to an owner. Only callable from host/core context.
    pub fn grant_capability(&self, owner: &str, capability: &str) -> anyhow::Result<u64> {
        self.as_core_owner(|this| -> mlua::Result<u64> {
            let arang: Table = this.lua.globals().get("arang")?;
            let cap: Table = arang.get("cap")?;
            let grant: Function = cap.get("grant")?;
            grant.call::<u64>((owner.to_string(), capability.to_string()))
        })
    }

    /// Revoke a previously granted capability.
    pub fn revoke_capability(&self, owner: &str, capability: &str) -> anyhow::Result<u64> {
        self.as_core_owner(|this| -> mlua::Result<u64> {
            let arang: Table = this.lua.globals().get("arang")?;
            let cap: Table = arang.get("cap")?;
            let revoke: Function = cap.get("revoke")?;
            revoke.call::<u64>((owner.to_string(), capability.to_string()))
        })
    }

    /// Effective capability check for an owner (trusted owners always true).
    pub fn has_capability(&self, owner: &str, capability: &str) -> anyhow::Result<bool> {
        let arang: Table = self.lua.globals().get("arang").map_err(lua_error)?;
        let cap: Table = arang.get("cap").map_err(lua_error)?;
        let has: Function = cap.get("has").map_err(lua_error)?;
        has.call::<bool>((owner.to_string(), capability.to_string()))
            .map_err(lua_error)
    }

    // ------------------------------------------------------------------- eval

    pub fn eval(&mut self, code: &str) -> anyhow::Result<()> {
        if let Err(error) = self.exec(code, "@arang/command") {
            let message = error.to_string();
            self.record_error(message.clone());
            return Err(anyhow!(message));
        }
        Ok(())
    }

    /// Evaluate code with an explicit owner, restoring the previous owner even
    /// when the chunk fails. Used for plugin lifecycle and capability tests.
    pub fn eval_as(&mut self, owner: &str, code: &str) -> anyhow::Result<()> {
        if let Err(error) = self.exec_as(owner, code, "@arang/command") {
            let message = error.to_string();
            self.record_error(message.clone());
            return Err(anyhow!(message));
        }
        Ok(())
    }

    pub fn emit(&self, event: &str, args: Vec<Value>) -> anyhow::Result<()> {
        let result = (|| -> mlua::Result<()> {
            let arang: Table = self.lua.globals().get("__arang")?;
            let helper: Function = arang.get("emit_args")?;
            let table = self.lua.create_table()?;
            for (index, value) in args.into_iter().enumerate() {
                table.set(index + 1, value)?;
            }
            helper.call::<()>((event, table))
        })();
        if let Err(error) = result {
            self.shared.log("error", &format!("emit {event}: {error}"));
        }
        Ok(())
    }

    /// Typed-event bridge (A6 / P1D): deliver a core [`arang_core::Event`] to
    /// `arang.on_typed` subscribers. Additive; does not affect string hooks.
    /// Typed events always originate from this host, never from Lua faking.
    pub fn emit_event(&self, event: &arang_core::Event) -> anyhow::Result<()> {
        let result = api::emit_event_typed(&self.lua, event).map_err(lua_error);
        if let Err(error) = result {
            self.shared.log(
                "error",
                &format!("emit_event {}: {error}", event.canonical_name()),
            );
        }
        Ok(())
    }

    /// Number of typed subscriptions currently recorded in the core bus.
    /// Used by tests to verify the Lua bridge stays in sync with the core.
    pub fn typed_subscription_count(&self) -> usize {
        self.shared.event_bus.borrow().list().len()
    }

    /// Number of command descriptors currently recorded in the core registry.
    pub fn command_descriptor_count(&self) -> usize {
        self.shared.command_registry.borrow().list().len()
    }

    /// Unload/suspend cleanup: remove string hooks + typed hooks + commands
    /// owned by `owner`. Returns the number of removed entries.
    pub fn unsubscribe_all(&self, owner: &str) -> anyhow::Result<u64> {
        let arang: Table = self.lua.globals().get("__arang").map_err(lua_error)?;
        let clear: Function = arang.get("unsubscribe_all").map_err(lua_error)?;
        clear.call::<u64>(owner.to_string()).map_err(lua_error)
    }

    fn dispatch(&mut self, name: &str, args: &[String]) -> anyhow::Result<()> {
        let result = (|| -> mlua::Result<bool> {
            let arang: Table = self.lua.globals().get("__arang")?;
            let helper: Function = arang.get("dispatch")?;
            let table = self.lua.create_table()?;
            for (index, value) in args.iter().enumerate() {
                table.set(index + 1, value.as_str())?;
            }
            helper.call::<bool>((name, table))
        })();

        match result {
            Ok(true) => {}
            Ok(false) => {
                self.shared
                    .editor
                    .borrow_mut()
                    .set_message(format!("unknown command: {name}"), MessageLevel::Error);
            }
            Err(error) => {
                self.shared
                    .log("error", &format!("command {name}: {error}"));
                self.shared
                    .editor
                    .borrow_mut()
                    .set_message(format!("{name}: {error}"), MessageLevel::Error);
            }
        }

        let value = Value::String(self.lua.create_string(name).map_err(lua_error)?);
        self.emit("command", vec![value])?;
        self.emit_event(&arang_core::Event::CommandExecuted {
            id: name.to_string(),
        })?;
        Ok(())
    }

    // ------------------------------------------------------------------ input

    pub fn handle_key(&mut self, key: &str) -> anyhow::Result<()> {
        let content_before = self.shared.editor.borrow().content_revision();
        self.shared.editor.borrow_mut().clear_message();

        if self.shared.editor.borrow_mut().handle_prompt_key(key) {
            self.process_prompt_events()?;
            self.after_call(content_before)?;
            return Ok(());
        }

        let mut current = key.to_string();
        loop {
            let outcome = self.shared.keymaps.borrow_mut().feed(&current);
            match outcome {
                Outcome::Pending => break,
                Outcome::Action(action) => {
                    self.dispatch(&action.name, &action.args)?;
                    break;
                }
                Outcome::Replay(action, replay) => {
                    self.dispatch(&action.name, &action.args)?;
                    current = replay;
                }
                Outcome::Unhandled(key) => {
                    let value = Value::String(self.lua.create_string(&key).map_err(lua_error)?);
                    self.emit("key", vec![value])?;
                    break;
                }
            }
        }

        self.process_prompt_events()?;
        self.after_call(content_before)?;
        Ok(())
    }

    pub fn handle_paste(&mut self, text: &str) -> anyhow::Result<()> {
        let content_before = self.shared.editor.borrow().content_revision();
        if self.shared.editor.borrow_mut().prompt_insert_text(text) {
            self.process_prompt_events()?;
        } else {
            let value = Value::String(self.lua.create_string(text).map_err(lua_error)?);
            self.emit("paste", vec![value])?;
        }
        self.after_call(content_before)?;
        Ok(())
    }

    fn process_prompt_events(&mut self) -> anyhow::Result<()> {
        let events = self.shared.editor.borrow_mut().drain_prompt_events();
        if events.is_empty() {
            return Ok(());
        }
        for event in events {
            let (kind, tag, text) = match event {
                arang_core::PromptEvent::Submit { tag, input } => ("submit", tag, input),
                arang_core::PromptEvent::Cancel { tag } => ("cancel", tag, String::new()),
                arang_core::PromptEvent::Change { tag, input } => ("change", tag, input),
            };
            let result = (|| -> mlua::Result<()> {
                let arang: Table = self.lua.globals().get("__arang")?;
                let helper: Function = arang.get("prompt_event")?;
                helper.call::<()>((kind, tag, text))
            })();
            if let Err(error) = result {
                self.shared.log("error", &format!("prompt {kind}: {error}"));
            }
        }
        Ok(())
    }

    fn after_call(&mut self, content_before: u64) -> anyhow::Result<()> {
        let content_after = self.shared.editor.borrow().content_revision();
        if content_after != content_before {
            let editor = self.shared.editor.borrow();
            let id = editor.active_id();
            let version = editor.active_buffer().version;
            drop(editor);
            self.emit("buffer:change", vec![Value::Integer(id as i64)])?;
            // additive typed bridge: real core event for `arang.on_typed`
            self.emit_event(&arang_core::Event::BufferChanged { id, version })?;
        }
        Ok(())
    }

    // ---------------------------------------------------------------- rendering

    fn ui_hook(&self, name: &str) -> Option<Function> {
        let arang: Table = self.lua.globals().get("__arang").ok()?;
        let ui: Table = arang.get("ui").ok()?;
        match ui.get::<Value>(name).ok()? {
            Value::Function(function) => Some(function),
            _ => None,
        }
    }

    fn call_ui_hook(&self, name: &str, args: MultiValue) -> Option<Value> {
        let function = self.ui_hook(name)?;
        match function.call::<Value>(args) {
            Ok(value) => Some(value),
            Err(error) => {
                self.report_hook_error(name, &error);
                None
            }
        }
    }

    fn report_hook_error(&self, name: &str, error: &mlua::Error) {
        let mut seen = self.hook_errors.borrow_mut();
        if seen.insert(name.to_string()) {
            self.shared.log("error", &format!("{name} hook: {error}"));
        }
    }

    fn frame_context(
        &self,
        width: u16,
        height: u16,
        main_height: u16,
        gutter_width: u16,
        text_width: u16,
        first_line: usize,
        last_line: usize,
    ) -> mlua::Result<Table> {
        let ctx = self.lua.create_table()?;
        ctx.set("width", width)?;
        ctx.set("height", height)?;
        ctx.set("main_height", main_height)?;
        ctx.set("gutter_width", gutter_width)?;
        ctx.set("text_width", text_width)?;
        ctx.set("first_line", first_line as i64 + 1)?;
        ctx.set("last_line", last_line as i64)?;

        let editor = self.shared.editor.borrow();
        let buffer = editor.active_buffer();
        ctx.set("buf", buffer_info(&self.lua, buffer)?)?;
        ctx.set("line", buffer.cursor.line as i64 + 1)?;
        ctx.set("col", buffer.cursor.col as i64 + 1)?;
        ctx.set("total_lines", buffer.line_count() as i64)?;
        ctx.set("name", buffer.name.clone())?;
        ctx.set("filetype", buffer.filetype.clone())?;
        ctx.set("modified", buffer.modified)?;
        ctx.set("mode", editor.option_string("mode"))?;
        ctx.set("pending", self.shared.keymaps.borrow().pending())?;
        Ok(ctx)
    }

    fn create_draw_table(
        &self,
        width: u16,
        height: u16,
        ops: Rc<RefCell<Vec<DrawOp>>>,
    ) -> mlua::Result<Table> {
        let draw = self.lua.create_table()?;
        draw.set("width", width)?;
        draw.set("height", height)?;

        let sink = ops.clone();
        draw.set(
            "text",
            self.lua.create_function(
                move |_, (x, y, text, style_value): (i64, i64, String, Value)| {
                    let style = style(style_value)?;
                    sink.borrow_mut().push(DrawOp::Text { x, y, text, style });
                    Ok(())
                },
            )?,
        )?;

        let sink = ops.clone();
        draw.set(
            "fill",
            self.lua.create_function(
                move |_, (x, y, w, h, style_value): (i64, i64, i64, i64, Value)| {
                    let style = style(style_value)?;
                    sink.borrow_mut().push(DrawOp::Fill {
                        x,
                        y,
                        w,
                        h,
                        ch: None,
                        style,
                    });
                    Ok(())
                },
            )?,
        )?;

        let sink = ops.clone();
        draw.set(
            "box",
            self.lua.create_function(
                move |_, (x, y, w, h, opts): (i64, i64, i64, i64, Option<Table>)| {
                    let mut title = None;
                    let mut box_style = StyleSpec::default();
                    let mut border = StyleSpec::default();
                    if let Some(opts) = opts {
                        title = opts.get::<Option<String>>("title")?;
                        box_style = style(opts.get::<Value>("style")?)?;
                        border = style(opts.get::<Value>("border")?)?;
                    }
                    sink.borrow_mut().push(DrawOp::Box {
                        x,
                        y,
                        w,
                        h,
                        title,
                        style: box_style,
                        border,
                    });
                    Ok(())
                },
            )?,
        )?;

        let sink = ops;
        draw.set(
            "cursor",
            self.lua.create_function(move |_, (x, y): (i64, i64)| {
                sink.borrow_mut().push(DrawOp::Cursor { x, y });
                Ok(())
            })?,
        )?;

        Ok(draw)
    }

    pub fn prepare_view(&mut self, width: u16, height: u16) -> ViewData {
        self.shared.size.set((width, height));
        if width == 0 || height == 0 {
            return ViewData::default();
        }
        let main_height = height.saturating_sub(2).max(1);

        let (
            tab_width,
            margin,
            line_numbers,
            relative,
            gutter_override,
            cursor,
            selection,
            buf_id,
            buf_name,
            modified,
            total_lines,
            filetype,
        ) = {
            let editor = self.shared.editor.borrow();
            let buffer = editor.active_buffer();
            (
                editor.tab_width(),
                editor.scroll_margin(),
                editor.option_bool("line_numbers", true),
                editor.option_bool("relative_numbers", false),
                editor.option_int("gutter_width", 0).max(0) as usize,
                buffer.cursor,
                editor.selection_range(),
                buffer.id,
                buffer.name.clone(),
                buffer.modified,
                buffer.line_count(),
                buffer.filetype.clone(),
            )
        };

        let has_gutter_hook = self.ui_hook("gutter").is_some();
        let mut gutter_width = if gutter_override > 0 {
            gutter_override
        } else if line_numbers {
            number_width(total_lines) + 1
        } else if has_gutter_hook {
            2
        } else {
            0
        };
        gutter_width = gutter_width.min(width.saturating_sub(1) as usize);
        let gutter_width = gutter_width as u16;
        let text_width = width.saturating_sub(gutter_width).max(1);

        {
            let mut editor = self.shared.editor.borrow_mut();
            editor.active_buffer_mut().ensure_visible(
                main_height as usize,
                text_width as usize,
                tab_width,
                gutter_width as usize,
                margin,
            );
        }

        let (scroll_top, scroll_left) = {
            let editor = self.shared.editor.borrow();
            let buffer = editor.active_buffer();
            (buffer.scroll.top, buffer.scroll.left)
        };
        let top = scroll_top.min(total_lines.saturating_sub(1));
        let end = (top + main_height as usize).min(total_lines);
        let visible: Vec<(usize, String)> = {
            let editor = self.shared.editor.borrow();
            (top..end)
                .map(|index| (index, editor.active_buffer().line(index)))
                .collect()
        };

        let ctx = match self.frame_context(
            width,
            height,
            main_height,
            gutter_width,
            text_width,
            top,
            end,
        ) {
            Ok(ctx) => ctx,
            Err(error) => {
                self.shared.log("error", &format!("frame context: {error}"));
                return ViewData::default();
            }
        };

        // Gutter ------------------------------------------------------------
        let mut gutter = Vec::with_capacity(visible.len());
        if self.ui_hook("gutter").is_some() {
            for (index, _) in &visible {
                let number = index + 1;
                let args = MultiValue::from_vec(vec![
                    Value::Integer(number as i64),
                    Value::Table(ctx.clone()),
                ]);
                let text = match self.call_ui_hook("gutter", args) {
                    Some(Value::String(text)) => text.to_string_lossy().to_string(),
                    Some(Value::Integer(number)) => number.to_string(),
                    Some(Value::Number(number)) => number.to_string(),
                    _ => String::new(),
                };
                gutter.push(text);
            }
        } else if line_numbers && gutter_width > 0 {
            for (index, _) in &visible {
                let number = index + 1;
                let display = if relative && *index != cursor.line {
                    (*index as i64 - cursor.line as i64).unsigned_abs() as usize
                } else {
                    number
                };
                let width = gutter_width as usize;
                gutter.push(format!(
                    "{:>width$} ",
                    display,
                    width = width.saturating_sub(1)
                ));
            }
        } else {
            gutter.resize(visible.len(), String::new());
        }

        // Highlighting ------------------------------------------------------
        let highlight_hook = self.ui_hook("highlight").is_some();
        let mut lines = Vec::with_capacity(visible.len());
        for (index, text) in &visible {
            let number = index + 1;
            let mut char_spans = Vec::new();
            if highlight_hook {
                let filetype_value = match &filetype {
                    Some(filetype) => match self.lua.create_string(filetype) {
                        Ok(value) => Value::String(value),
                        Err(_) => Value::Nil,
                    },
                    None => Value::Nil,
                };
                let text_value = match self.lua.create_string(text) {
                    Ok(value) => Value::String(value),
                    Err(_) => Value::Nil,
                };
                let args = MultiValue::from_vec(vec![
                    text_value,
                    Value::Integer(number as i64),
                    filetype_value,
                    Value::Integer(buf_id as i64),
                ]);
                if let Some(value) = self.call_ui_hook("highlight", args) {
                    match spans(value) {
                        Ok(byte_spans) => char_spans = convert_spans(text, byte_spans),
                        Err(error) => self.report_hook_error("highlight", &error),
                    }
                }
            }
            let length = text.chars().count();
            lines.push(RenderLine {
                number,
                text: text.clone(),
                spans: char_spans,
                selection: selection_for_line(selection, *index, length),
            });
        }

        // Statusline --------------------------------------------------------
        let statusline = match self.call_ui_hook(
            "statusline",
            MultiValue::from_vec(vec![Value::Table(ctx.clone())]),
        ) {
            Some(value) => match segments(value) {
                Ok(segments) => segments,
                Err(error) => {
                    self.report_hook_error("statusline", &error);
                    Vec::new()
                }
            },
            None => default_statusline(&buf_name, modified, cursor, &filetype),
        };

        // Prompt / cmdline --------------------------------------------------
        let prompt = self
            .shared
            .editor
            .borrow()
            .prompt()
            .map(|prompt| PromptView {
                label: prompt.label.clone(),
                input: prompt.input.clone(),
                cursor: prompt.cursor,
            });
        let message = self
            .shared
            .editor
            .borrow()
            .message()
            .map(|message| message.text.clone());
        let message_level = self.shared.editor.borrow().message().map(|m| m.level);

        let mut cmdline = if let Some(prompt) = &prompt {
            vec![
                Segment::plain(prompt.label.clone()),
                Segment::plain(prompt.input.clone()),
            ]
        } else {
            match self.call_ui_hook(
                "cmdline",
                MultiValue::from_vec(vec![Value::Table(ctx.clone())]),
            ) {
                Some(value) => match segments(value) {
                    Ok(segments) => segments,
                    Err(error) => {
                        self.report_hook_error("cmdline", &error);
                        Vec::new()
                    }
                },
                None => default_cmdline(
                    message.as_deref(),
                    message_level,
                    &self.shared.keymaps.borrow().pending(),
                ),
            }
        };
        if cmdline.is_empty() && prompt.is_none() && message.is_some() {
            cmdline = default_cmdline(message.as_deref(), message_level, "");
        }

        // Cursor ------------------------------------------------------------
        let cursor_position = if let Some(prompt) = &prompt {
            let prefix: String = prompt.input.chars().take(prompt.cursor).collect();
            let x = display_width(&prompt.label, tab_width) + display_width(&prefix, tab_width);
            Some((
                (x as u16).min(width.saturating_sub(1)),
                height.saturating_sub(1),
            ))
        } else if cursor.line >= top && cursor.line < end {
            let text = self
                .shared
                .editor
                .borrow()
                .active_buffer()
                .line(cursor.line);
            let prefix: String = text.chars().take(cursor.col).collect();
            let display = display_width(&prefix, tab_width);
            if display >= scroll_left {
                let x = gutter_width as usize + display - scroll_left;
                if x < width as usize {
                    Some((x as u16, (cursor.line - top) as u16))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        // Overlays ----------------------------------------------------------
        let mut overlays = Vec::new();
        let mut overlay_cursor = None;
        if let Ok(arang) = self.lua.globals().get::<Table>("__arang") {
            if let Ok(list) = arang.get::<Table>("overlays") {
                for item in list.sequence_values::<Table>() {
                    let Ok(entry) = item else {
                        continue;
                    };
                    let Ok(Value::Function(function)) = entry.get::<Value>("fn") else {
                        continue;
                    };
                    let sink = Rc::new(RefCell::new(Vec::new()));
                    let Ok(draw) = self.create_draw_table(width, height, sink.clone()) else {
                        continue;
                    };
                    if let Err(error) = function.call::<()>((ctx.clone(), draw)) {
                        self.report_hook_error("overlay", &error);
                        continue;
                    }
                    let mut ops = sink.borrow_mut();
                    for op in ops.iter() {
                        if let DrawOp::Cursor { x, y } = op {
                            overlay_cursor = cursor_tuple(*x, *y);
                        }
                    }
                    overlays.append(&mut ops);
                }
            }
        }

        ViewData {
            width,
            height,
            main_height,
            gutter_width,
            text_width,
            tab_width,
            scroll_top: top,
            scroll_left,
            gutter,
            lines,
            cursor: cursor_position,
            overlay_cursor,
            statusline,
            cmdline,
            overlays,
            prompt,
            message,
            buf_name,
            cursor_line: cursor.line,
            cursor_col: cursor.col,
            total_lines,
            modified,
        }
    }
}

fn default_statusline(
    name: &str,
    modified: bool,
    cursor: Cursor,
    filetype: &Option<String>,
) -> Vec<Segment> {
    let style = StyleSpec {
        fg: arang_core::ColorSpec::Indexed(252),
        bg: arang_core::ColorSpec::Indexed(236),
        ..StyleSpec::default()
    };
    let mut left = Segment::plain(format!(" {}{} ", name, if modified { " [+]" } else { "" }));
    left.style = style;
    let mut right = Segment::plain(format!(
        " {}:{}  {} ",
        cursor.line + 1,
        cursor.col + 1,
        filetype.as_deref().unwrap_or("text")
    ));
    right.align = Align::Right;
    right.style = style;
    vec![left, right]
}

fn default_cmdline(
    message: Option<&str>,
    level: Option<MessageLevel>,
    pending: &str,
) -> Vec<Segment> {
    if let Some(message) = message {
        let style = match level {
            Some(MessageLevel::Error) => StyleSpec {
                fg: arang_core::ColorSpec::Indexed(203),
                ..StyleSpec::default()
            },
            Some(MessageLevel::Warn) => StyleSpec {
                fg: arang_core::ColorSpec::Indexed(214),
                ..StyleSpec::default()
            },
            _ => StyleSpec::default(),
        };
        vec![Segment {
            text: format!(" {message}"),
            style,
            align: Align::Left,
        }]
    } else if !pending.is_empty() {
        vec![Segment {
            text: format!(" {pending}"),
            style: StyleSpec {
                dim: true,
                ..StyleSpec::default()
            },
            align: Align::Left,
        }]
    } else {
        Vec::new()
    }
}

fn selection_for_line(
    selection: Option<(Cursor, Cursor)>,
    line: usize,
    line_len: usize,
) -> Option<(usize, usize)> {
    let (start, end) = selection?;
    if line < start.line || line > end.line {
        return None;
    }
    let from = if line == start.line { start.col } else { 0 };
    let to = if line == end.line { end.col } else { line_len };
    let from = from.min(line_len);
    let to = to.min(line_len);
    if from >= to {
        None
    } else {
        Some((from, to))
    }
}

fn convert_spans(text: &str, byte_spans: Vec<ByteSpan>) -> Vec<CharSpan> {
    let mut converted = Vec::new();
    for span in byte_spans {
        let mut start = span.start.min(text.len());
        let mut end = span.end.min(text.len());
        while start < end && !text.is_char_boundary(start) {
            start += 1;
        }
        while end > start && !text.is_char_boundary(end) {
            end -= 1;
        }
        if end <= start {
            continue;
        }
        let char_start = text[..start].chars().count();
        let char_end = char_start + text[start..end].chars().count();
        converted.push(CharSpan {
            start: char_start,
            end: char_end,
            style: span.style,
        });
    }
    converted.sort_by_key(|span| span.start);
    let mut clipped = Vec::new();
    let mut last = 0;
    for span in converted {
        if span.end <= last {
            continue;
        }
        let start = span.start.max(last);
        clipped.push(CharSpan {
            start,
            end: span.end,
            style: span.style,
        });
        last = span.end;
    }
    clipped
}
