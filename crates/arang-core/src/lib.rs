//! Arang core: the editor kernel.
//!
//! The kernel is intentionally small. It provides text buffers, a cursor,
//! viewport scrolling, undo/redo, key sequence resolution and options. It has
//! no notion of modes, commands, plugins or terminals: those are provided by
//! the Lua runtime and the TUI layer.

pub mod buffer;
pub mod command;
pub mod editor;
pub mod error;
pub mod event;
pub mod keymap;
pub mod module;
pub mod pal;
pub mod profile;
pub mod style;
pub mod transaction;
pub mod util;
pub mod value;
pub mod view;

pub use buffer::{Buffer, Cursor, Scroll};
pub use command::{
    ArgSchema, ArgSpec, ArgType, Capability, CapabilityRequirement, CommandDescriptor, CommandId,
    CommandRegistry, ContextFilter, COMMAND_SOURCE_CORE, COMMAND_SOURCE_GLOBAL,
    COMMAND_SOURCE_KEYMAP, COMMAND_SOURCE_LUA,
};
pub use editor::{Editor, Message, MessageLevel, Prompt, PromptEvent};
pub use error::{Error, Result};
pub use event::{
    BufferId, Event, EventBus, EventFilter, EventOwner, Subscription, SubscriptionId,
    SubscriptionState, CORE_EVENT_NAMES, CUSTOM_EVENT_PLUGIN_PREFIX, EVENT_BUFFER_CHANGED,
    EVENT_BUFFER_CLOSED, EVENT_BUFFER_OPENED, EVENT_COMMAND_EXECUTED, EVENT_CURSOR_MOVED,
    EVENT_MODE_CHANGED, EVENT_RECURSION_LIMIT,
};
pub use keymap::{Action, Keymaps, Outcome};
pub use module::{
    module_owner, ModuleDependency, ModuleInfo, ModuleKind, ModuleManifest, ModuleRegistry,
    ModuleState, ProvidedCommand, ProvidedEvent, COMPATIBILITY_PLATFORMS, COMPATIBILITY_PROFILES,
    KNOWN_CAPABILITIES, MODULE_API_CONTRACT_V0, MODULE_LUA_VERSION, MODULE_MANIFEST_SCHEMA,
};
pub use pal::{
    Clock, Fs, Input, KeyEvent, Resource, StdClock, StdFs, StdInput, StdResource, StdTerminal,
    Terminal,
};
pub use profile::{BuildProfile, ResourceBudget, PROFILE_ENV};
pub use style::{ColorSpec, StyleSpec};
pub use transaction::{
    AppliedOperation, Commit, CommitId, CommitKind, History, Operation, Snapshot, Tick, Transaction,
};
pub use value::Value;
pub use view::*;
