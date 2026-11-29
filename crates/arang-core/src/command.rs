//! Typed command descriptor contract (A6 / P1D).
//!
//! `CommandDescriptor` is metadata for discovery (command palette, manifest,
//! docs). **Capability requirements are recorded, not enforced** — enforcement
//! is P1E. Capability names follow the A3 schema (`fs.read`, `buffer.edit`, …,
//! `event.emit:<name>` / `event.subscribe:<name>`, …).
//!
//! `CommandDescriptor` ids are namespaced stable strings: `arang.*` for core
//! (e.g. `arang.buffer.save`), `plugin.<module-id>.*` (or `<module-id>.*`)
//! for extensions. Legacy un-namespaced command names keep working at the Lua
//! boundary; use [`CommandDescriptor::synthetic`] for those.

use crate::{Error, Result, Value};

/// Stable namespaced command identifier (e.g. `arang.buffer.save`, `plugin.foo.lint`).
pub type CommandId = String;

/// Synthetic owner/source for anonymous keymap-bound commands (`__fn_N`).
pub const COMMAND_SOURCE_KEYMAP: &str = "__keymap";
/// Default source for commands registered directly from Lua outside a module.
pub const COMMAND_SOURCE_LUA: &str = "__lua";
/// Default source for kernel/core commands.
pub const COMMAND_SOURCE_CORE: &str = "arang";
/// Owner/source used when a subscription or command has no module context.
pub const COMMAND_SOURCE_GLOBAL: &str = "global";

// ---------------------------------------------------------------- capability

/// Capability name schema (A3). Metadata only in P1D; not enforced yet.
///
/// Namespaced-event capabilities carry the event name:
/// `event.emit:<event>` / `event.subscribe:<event>`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Capability {
    /// `fs.read` — read files under an allowed prefix.
    FsRead,
    /// `fs.write` — write files under an allowed prefix.
    FsWrite,
    /// `fs.list` — list directories under an allowed prefix.
    FsList,
    /// `fs.cwd` — read/change process working directory.
    FsCwd,
    /// `shell.exec` — spawn external processes.
    ShellExec,
    /// `runtime.load` — load extra runtime/module Lua code.
    RuntimeLoad,
    /// `config.write` — write editor configuration.
    ConfigWrite,
    /// `buffer.edit` — edit buffers.
    BufferEdit,
    /// `command.register` — register commands (namespaced).
    CommandRegister,
    /// `ui.overlay` — add UI overlays.
    UiOverlay,
    /// `event.emit:<event>` — emit a namespaced event.
    EventEmit(String),
    /// `event.subscribe:<event>` — subscribe to an event.
    EventSubscribe(String),
}

impl Capability {
    pub const FS_READ: &'static str = "fs.read";
    pub const FS_WRITE: &'static str = "fs.write";
    pub const FS_LIST: &'static str = "fs.list";
    pub const FS_CWD: &'static str = "fs.cwd";
    pub const SHELL_EXEC: &'static str = "shell.exec";
    pub const RUNTIME_LOAD: &'static str = "runtime.load";
    pub const CONFIG_WRITE: &'static str = "config.write";
    pub const BUFFER_EDIT: &'static str = "buffer.edit";
    pub const COMMAND_REGISTER: &'static str = "command.register";
    pub const UI_OVERLAY: &'static str = "ui.overlay";
    pub const EVENT_EMIT_PREFIX: &'static str = "event.emit:";
    pub const EVENT_SUBSCRIBE_PREFIX: &'static str = "event.subscribe:";

    /// Canonical capability name (e.g. `fs.read`, `event.emit:plugin.x.y`).
    pub fn name(&self) -> String {
        match self {
            Capability::FsRead => Self::FS_READ.to_string(),
            Capability::FsWrite => Self::FS_WRITE.to_string(),
            Capability::FsList => Self::FS_LIST.to_string(),
            Capability::FsCwd => Self::FS_CWD.to_string(),
            Capability::ShellExec => Self::SHELL_EXEC.to_string(),
            Capability::RuntimeLoad => Self::RUNTIME_LOAD.to_string(),
            Capability::ConfigWrite => Self::CONFIG_WRITE.to_string(),
            Capability::BufferEdit => Self::BUFFER_EDIT.to_string(),
            Capability::CommandRegister => Self::COMMAND_REGISTER.to_string(),
            Capability::UiOverlay => Self::UI_OVERLAY.to_string(),
            Capability::EventEmit(event) => format!("{}{event}", Self::EVENT_EMIT_PREFIX),
            Capability::EventSubscribe(event) => format!("{}{event}", Self::EVENT_SUBSCRIBE_PREFIX),
        }
    }

    /// Parse a canonical capability name. Unknown names are rejected.
    pub fn parse(name: &str) -> Result<Self> {
        Ok(match name {
            Self::FS_READ => Capability::FsRead,
            Self::FS_WRITE => Capability::FsWrite,
            Self::FS_LIST => Capability::FsList,
            Self::FS_CWD => Capability::FsCwd,
            Self::SHELL_EXEC => Capability::ShellExec,
            Self::RUNTIME_LOAD => Capability::RuntimeLoad,
            Self::CONFIG_WRITE => Capability::ConfigWrite,
            Self::BUFFER_EDIT => Capability::BufferEdit,
            Self::COMMAND_REGISTER => Capability::CommandRegister,
            Self::UI_OVERLAY => Capability::UiOverlay,
            other => {
                if let Some(event) = other.strip_prefix(Self::EVENT_EMIT_PREFIX) {
                    Capability::EventEmit(event.to_string())
                } else if let Some(event) = other.strip_prefix(Self::EVENT_SUBSCRIBE_PREFIX) {
                    Capability::EventSubscribe(event.to_string())
                } else {
                    return Err(Error::invalid(format!("unknown capability: {other}")));
                }
            }
        })
    }
}

/// Capability requirement attached to a command (A6 `CapabilityRequirement`).
/// Recorded for discovery; **not enforced** in P1D.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CapabilityRequirement {
    /// No capability required.
    #[default]
    None,
    /// Caller needs at least one of these capabilities.
    Any(Vec<Capability>),
    /// Caller needs all of these capabilities.
    All(Vec<Capability>),
}

impl CapabilityRequirement {
    /// Capability names mentioned, in order (for discovery output).
    pub fn capabilities(&self) -> &[Capability] {
        match self {
            CapabilityRequirement::None => &[],
            CapabilityRequirement::Any(caps) | CapabilityRequirement::All(caps) => caps,
        }
    }

    /// Discovery label: `none` / `any` / `all`.
    pub fn mode(&self) -> &'static str {
        match self {
            CapabilityRequirement::None => "none",
            CapabilityRequirement::Any(_) => "any",
            CapabilityRequirement::All(_) => "all",
        }
    }
}

// ---------------------------------------------------------------- args schema

/// Type of a command argument (simple schema, A6 `ArgType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgType {
    /// String.
    Str,
    /// Integer.
    Int,
    /// Boolean.
    Bool,
    /// Floating point.
    Float,
    /// Any [`Value`].
    Value,
}

impl ArgType {
    pub fn name(&self) -> &'static str {
        match self {
            ArgType::Str => "string",
            ArgType::Int => "int",
            ArgType::Bool => "bool",
            ArgType::Float => "float",
            ArgType::Value => "value",
        }
    }

    /// Parse a schema type name. Accepts common aliases.
    pub fn parse(name: &str) -> Result<Self> {
        Ok(match name.to_ascii_lowercase().as_str() {
            "string" | "str" => ArgType::Str,
            "int" | "integer" | "number_int" => ArgType::Int,
            "bool" | "boolean" => ArgType::Bool,
            "float" | "number" | "double" => ArgType::Float,
            "value" | "any" => ArgType::Value,
            other => return Err(Error::invalid(format!("unknown arg type: {other}"))),
        })
    }
}

/// One argument in [`ArgSchema`].
#[derive(Clone, Debug, PartialEq)]
pub struct ArgSpec {
    pub name: String,
    pub arg_type: ArgType,
    pub required: bool,
    pub default: Option<Value>,
    pub description: Option<String>,
    pub enum_values: Option<Vec<Value>>,
}

impl ArgSpec {
    pub fn new(name: impl Into<String>, arg_type: ArgType) -> Self {
        Self {
            name: name.into(),
            arg_type,
            required: true,
            default: None,
            description: None,
            enum_values: None,
        }
    }

    pub fn optional(mut self) -> Self {
        self.required = false;
        self
    }

    pub fn with_default(mut self, default: Value) -> Self {
        self.default = Some(default);
        self.required = false;
        self
    }
}

/// Simple argument schema: an ordered list of [`ArgSpec`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArgSchema {
    pub args: Vec<ArgSpec>,
}

impl ArgSchema {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, arg: ArgSpec) -> Self {
        self.args.push(arg);
        self
    }
}

impl From<Vec<ArgSpec>> for ArgSchema {
    fn from(args: Vec<ArgSpec>) -> Self {
        ArgSchema { args }
    }
}

// ------------------------------------------------------------------ command

/// Optional execution context filter (A6 `when`); matching is host's concern.
/// Kept as a simple expression string for now.
pub type ContextFilter = String;

/// Typed command descriptor for discovery and manifest output.
#[derive(Clone, Debug, PartialEq)]
pub struct CommandDescriptor {
    /// Namespaced stable id: `arang.*` core, `plugin.<module-id>.*` extension.
    pub id: CommandId,
    /// User-facing label (host/UI fills in; e.g. Bahasa Indonesia).
    pub title: String,
    pub description: Option<String>,
    /// Discovery group, e.g. `Buffer`, `Plugin: foo`.
    pub category: Option<String>,
    pub aliases: Vec<String>,
    pub keywords: Vec<String>,
    pub args_schema: ArgSchema,
    /// Capability requirement; recorded, **not enforced** (P1E).
    pub capability: CapabilityRequirement,
    /// Optional context filter for discovery.
    pub when: Option<ContextFilter>,
    /// Owner: module id, [`COMMAND_SOURCE_CORE`], [`COMMAND_SOURCE_LUA`],
    /// [`COMMAND_SOURCE_KEYMAP`], or [`COMMAND_SOURCE_GLOBAL`].
    pub source: String,
    /// Hide from command palette.
    pub hidden: bool,
}

impl CommandDescriptor {
    /// Construct a descriptor with a validated namespaced id.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        source: impl Into<String>,
    ) -> Result<Self> {
        let id = id.into();
        validate_command_id(&id)?;
        Ok(Self {
            id,
            title: title.into(),
            description: None,
            category: None,
            aliases: Vec::new(),
            keywords: Vec::new(),
            args_schema: ArgSchema::new(),
            capability: CapabilityRequirement::None,
            when: None,
            source: source.into(),
            hidden: false,
        })
    }

    /// Construct a synthesized descriptor for a legacy/un-namespaced command.
    /// Never fails; discovery still returns metadata for old commands.
    pub fn synthetic(id: impl Into<String>, source: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            title: id.clone(),
            id,
            description: None,
            category: None,
            aliases: Vec::new(),
            keywords: Vec::new(),
            args_schema: ArgSchema::new(),
            capability: CapabilityRequirement::None,
            when: None,
            source: source.into(),
            hidden: false,
        }
    }

    /// Synthetic hidden descriptor for anonymous keymap commands (`__fn_N`).
    pub fn keymap_synthetic(id: impl Into<String>) -> Self {
        let mut descriptor = Self::synthetic(id, COMMAND_SOURCE_KEYMAP);
        descriptor.hidden = true;
        descriptor
    }
}

/// A namespaced command id: at least one `.`, all segments non-empty.
pub fn validate_command_id(id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(Error::invalid("command id must not be empty"));
    }
    let segments: Vec<&str> = id.split('.').collect();
    if segments.len() < 2 {
        return Err(Error::invalid(format!(
            "command id '{id}' must be namespaced (e.g. 'arang.buffer.save' or 'plugin.<module>.<name>')"
        )));
    }
    if segments.iter().any(|segment| segment.is_empty()) {
        return Err(Error::invalid(format!(
            "command id '{id}' has an empty segment"
        )));
    }
    Ok(())
}

/// `true` if `id` is namespaced per [`validate_command_id`].
pub fn is_namespaced_command_id(id: &str) -> bool {
    validate_command_id(id).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_names_match_a3_schema() {
        assert_eq!(Capability::FsRead.name(), "fs.read");
        assert_eq!(Capability::FsWrite.name(), "fs.write");
        assert_eq!(Capability::FsList.name(), "fs.list");
        assert_eq!(Capability::FsCwd.name(), "fs.cwd");
        assert_eq!(Capability::ShellExec.name(), "shell.exec");
        assert_eq!(Capability::RuntimeLoad.name(), "runtime.load");
        assert_eq!(Capability::ConfigWrite.name(), "config.write");
        assert_eq!(Capability::BufferEdit.name(), "buffer.edit");
        assert_eq!(Capability::CommandRegister.name(), "command.register");
        assert_eq!(Capability::UiOverlay.name(), "ui.overlay");
        assert_eq!(
            Capability::EventEmit("plugin.x.y".into()).name(),
            "event.emit:plugin.x.y"
        );
        assert_eq!(
            Capability::EventSubscribe("buffer:change".into()).name(),
            "event.subscribe:buffer:change"
        );
    }

    #[test]
    fn capability_parse_roundtrip() {
        for name in [
            "fs.read",
            "fs.write",
            "fs.list",
            "fs.cwd",
            "shell.exec",
            "runtime.load",
            "config.write",
            "buffer.edit",
            "command.register",
            "ui.overlay",
            "event.emit:plugin.x.y",
            "event.subscribe:buffer:change",
        ] {
            let cap = Capability::parse(name).unwrap();
            assert_eq!(cap.name(), name);
        }
        assert!(Capability::parse("nonsense").is_err());
        assert!(Capability::parse("event.emit:").is_ok()); // namespaced event name checked elsewhere
    }

    #[test]
    fn capability_requirement_metadata() {
        let req = CapabilityRequirement::All(vec![Capability::FsRead, Capability::BufferEdit]);
        assert_eq!(req.mode(), "all");
        assert_eq!(req.capabilities().len(), 2);
        assert_eq!(
            CapabilityRequirement::default(),
            CapabilityRequirement::None
        );
        assert_eq!(
            CapabilityRequirement::Any(vec![Capability::ShellExec]).mode(),
            "any"
        );
    }

    #[test]
    fn arg_schema_roundtrip() {
        let schema = ArgSchema::new()
            .with(ArgSpec::new("path", ArgType::Str))
            .with(ArgSpec::new("count", ArgType::Int).with_default(Value::Int(1)));
        assert_eq!(schema.args.len(), 2);
        assert!(schema.args[0].required);
        assert!(!schema.args[1].required);
        assert_eq!(schema.args[1].default, Some(Value::Int(1)));
        assert_eq!(ArgType::parse("string").unwrap(), ArgType::Str);
        assert_eq!(ArgType::parse("boolean").unwrap(), ArgType::Bool);
        assert!(ArgType::parse("nope").is_err());
    }

    #[test]
    fn command_id_namespacing() {
        assert!(CommandDescriptor::new("arang.buffer.save", "Simpan", "arang").is_ok());
        assert!(CommandDescriptor::new("plugin.foo.lint", "Lint", "plugin.foo").is_ok());
        assert!(CommandDescriptor::new("save", "Simpan", "x").is_err());
        assert!(CommandDescriptor::new("", "x", "x").is_err());
        assert!(CommandDescriptor::new("a..b", "x", "x").is_err());
        // legacy names still representable via synthetic descriptors
        let d = CommandDescriptor::synthetic("save", COMMAND_SOURCE_LUA);
        assert_eq!(d.id, "save");
        assert!(!d.hidden);
        let k = CommandDescriptor::keymap_synthetic("__fn_3");
        assert_eq!(k.source, COMMAND_SOURCE_KEYMAP);
        assert!(k.hidden);
    }
}
