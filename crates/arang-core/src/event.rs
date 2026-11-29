//! Typed event contract (A6 / P1D).
//!
//! Kernel events are defined here, in `arang-core`, with no Lua dependency.
//! The `arang-lua` boundary converts [`Event`] into a Lua table; canonical
//! string names ([`Event::canonical_name`]) stay compatible with the existing
//! string event API (`arang.on` / `arang.emit`).
//!
//! Core events are reserved for the kernel/host: plugins cannot forge them.
//! Plugin-emitted events must use [`Event::Custom`] with a namespaced name
//! (see [`Event::custom`]); custom names can never collide with core names
//! or the reserved `arang` namespace.

use crate::command::CommandId;
use crate::{Error, Result, Value};

/// Identifier of a buffer; matches `crate::Buffer::id`.
pub type BufferId = u64;

/// Canonical name of a buffer content change event.
pub const EVENT_BUFFER_CHANGED: &str = "buffer:change";
/// Canonical name of a cursor movement event.
pub const EVENT_CURSOR_MOVED: &str = "cursor:move";
/// Canonical name of a buffer opened event.
pub const EVENT_BUFFER_OPENED: &str = "buffer:open";
/// Canonical name of a buffer closed event.
pub const EVENT_BUFFER_CLOSED: &str = "buffer:close";
/// Canonical name of a mode change event.
pub const EVENT_MODE_CHANGED: &str = "mode:change";
/// Canonical name of a command executed event.
pub const EVENT_COMMAND_EXECUTED: &str = "command";

/// Canonical names reserved for core events; custom events may not reuse them.
pub const CORE_EVENT_NAMES: [&str; 6] = [
    EVENT_BUFFER_CHANGED,
    EVENT_CURSOR_MOVED,
    EVENT_BUFFER_OPENED,
    EVENT_BUFFER_CLOSED,
    EVENT_MODE_CHANGED,
    EVENT_COMMAND_EXECUTED,
];

/// Namespace reserved for kernel/core events; custom names may not use it.
pub const CORE_EVENT_NAMESPACE: &str = "arang";

/// Namespaced prefix recommended for plugin-emitted custom events
/// (`plugin.<module-id>.<name>`); not strictly required, any namespace works.
pub const CUSTOM_EVENT_PLUGIN_PREFIX: &str = "plugin";

/// Maximum event emit recursion depth (matches the Lua `__arang.emit` limit).
pub const EVENT_RECURSION_LIMIT: u32 = 16;

/// A typed editor event.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Buffer text changed; `version` is the buffer's `version` counter.
    BufferChanged { id: BufferId, version: u64 },
    /// Cursor moved in a buffer.
    CursorMoved { id: BufferId },
    /// A buffer was opened.
    BufferOpened { id: BufferId },
    /// A buffer was closed.
    BufferClosed { id: BufferId },
    /// Mode changed; `from` is `None` when the previous mode is unknown.
    ModeChanged { from: Option<String>, to: String },
    /// A command was executed; `id` is the namespaced [`CommandId`].
    CommandExecuted { id: CommandId },
    /// Namespaced custom event; emitted only by plugins/host, never a core name.
    Custom { name: String, payload: Vec<Value> },
}

impl Event {
    /// Build a custom namespaced event, validating the name.
    ///
    /// The name must be namespaced (`ns.name` or `ns:name`, non-empty segments),
    /// must not reuse a core event name, and must not sit in the reserved
    /// `arang` namespace.
    pub fn custom(name: impl Into<String>, payload: Vec<Value>) -> Result<Self> {
        let name = name.into();
        validate_custom_name(&name)?;
        Ok(Event::Custom { name, payload })
    }

    /// Canonical string name used on the Lua boundary and for matching.
    pub fn canonical_name(&self) -> &str {
        match self {
            Event::BufferChanged { .. } => EVENT_BUFFER_CHANGED,
            Event::CursorMoved { .. } => EVENT_CURSOR_MOVED,
            Event::BufferOpened { .. } => EVENT_BUFFER_OPENED,
            Event::BufferClosed { .. } => EVENT_BUFFER_CLOSED,
            Event::ModeChanged { .. } => EVENT_MODE_CHANGED,
            Event::CommandExecuted { .. } => EVENT_COMMAND_EXECUTED,
            Event::Custom { name, .. } => name,
        }
    }

    /// `true` for kernel/core variants; only these can reach typed subscribers
    /// as trusted core events (custom events are plugin-namespaced).
    pub fn is_core(&self) -> bool {
        !matches!(self, Event::Custom { .. })
    }
}

/// Validate a custom (non-core) namespaced event name.
pub fn validate_custom_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(Error::invalid("custom event name must not be empty"));
    }
    if CORE_EVENT_NAMES.contains(&name) {
        return Err(Error::invalid(format!(
            "custom event name '{name}' collides with a core event name"
        )));
    }
    if name == CORE_EVENT_NAMESPACE
        || name.starts_with(&format!("{CORE_EVENT_NAMESPACE}."))
        || name.starts_with(&format!("{CORE_EVENT_NAMESPACE}:"))
    {
        return Err(Error::invalid(format!(
            "custom event name '{name}' uses reserved '{CORE_EVENT_NAMESPACE}' namespace"
        )));
    }
    // Namespaced: at least one `.`/`:` separator, all segments non-empty.
    let segments: Vec<&str> = name.split(|c| c == '.' || c == ':').collect();
    if segments.len() < 2 {
        return Err(Error::invalid(format!(
            "custom event name '{name}' must be namespaced (e.g. 'plugin.<module>.<event>' or '<module>:<event>')"
        )));
    }
    if segments.iter().any(|segment| segment.is_empty()) {
        return Err(Error::invalid(format!(
            "custom event name '{name}' has an empty segment"
        )));
    }
    Ok(())
}

/// Who owns a subscription; used for cleanup on unload/suspend.
///
/// `unsubscribe_all(owner)` removes every subscription (and owned command)
/// registered under this owner.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum EventOwner {
    /// Not tied to any module or buffer.
    Global,
    /// Owned by a module/plugin (`ModuleId`).
    Module(String),
    /// Scoped to a buffer; cleaned up when the buffer closes.
    Buffer(BufferId),
}

impl EventOwner {
    pub fn module(id: impl Into<String>) -> Self {
        EventOwner::Module(id.into())
    }

    /// Canonical string key used at the Lua boundary and for matching.
    pub fn key(&self) -> String {
        match self {
            EventOwner::Global => "global".to_string(),
            EventOwner::Module(id) => id.clone(),
            EventOwner::Buffer(id) => format!("buffer:{id}"),
        }
    }

    /// Parse a boundary key back into an owner.
    pub fn from_key(key: &str) -> Self {
        if key == "global" {
            EventOwner::Global
        } else if let Some(rest) = key.strip_prefix("buffer:") {
            rest.parse::<BufferId>()
                .map(EventOwner::Buffer)
                .unwrap_or_else(|_| EventOwner::Module(key.to_string()))
        } else {
            EventOwner::Module(key.to_string())
        }
    }
}

impl Default for EventOwner {
    fn default() -> Self {
        EventOwner::Global
    }
}

/// Unique subscription identifier; usable for `unsubscribe`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubscriptionId(pub u64);

impl From<u64> for SubscriptionId {
    fn from(value: u64) -> Self {
        SubscriptionId(value)
    }
}

impl From<SubscriptionId> for u64 {
    fn from(value: SubscriptionId) -> Self {
        value.0
    }
}

/// Lifecycle of a subscription (A6 §3.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubscriptionState {
    Active,
    /// Owner suspended: kept but not delivered.
    Suspended,
    Removed,
}

/// What a subscription listens to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventFilter {
    /// All events.
    Any,
    /// Exact canonical name match.
    Name(String),
    /// Custom events whose name starts with this namespace prefix.
    CustomPrefix(String),
}

impl EventFilter {
    pub fn matches(&self, event: &Event) -> bool {
        match self {
            EventFilter::Any => true,
            EventFilter::Name(name) => event.canonical_name() == name,
            EventFilter::CustomPrefix(prefix) => match event {
                Event::Custom { name, .. } => name.starts_with(prefix.as_str()),
                _ => false,
            },
        }
    }
}

/// A recorded subscription (handler lives on the host side).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Subscription {
    pub id: SubscriptionId,
    pub filter: EventFilter,
    pub owner: EventOwner,
    pub state: SubscriptionState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_event_names_are_canonical() {
        assert_eq!(
            Event::BufferChanged { id: 3, version: 7 }.canonical_name(),
            "buffer:change"
        );
        assert_eq!(Event::CursorMoved { id: 3 }.canonical_name(), "cursor:move");
        assert_eq!(
            Event::BufferOpened { id: 3 }.canonical_name(),
            "buffer:open"
        );
        assert_eq!(
            Event::BufferClosed { id: 3 }.canonical_name(),
            "buffer:close"
        );
        assert_eq!(
            Event::ModeChanged {
                from: Some("normal".into()),
                to: "insert".into()
            }
            .canonical_name(),
            "mode:change"
        );
        assert_eq!(
            Event::CommandExecuted {
                id: "arang.buffer.save".into()
            }
            .canonical_name(),
            "command"
        );
    }

    #[test]
    fn core_events_are_marked_core() {
        assert!(Event::BufferOpened { id: 1 }.is_core());
        assert!(!Event::custom("plugin.x.y", Vec::new()).unwrap().is_core());
    }

    #[test]
    fn custom_requires_namespace_and_blocks_core_names() {
        assert!(Event::custom("buffer:change", Vec::new()).is_err());
        assert!(Event::custom("mode:change", Vec::new()).is_err());
        assert!(Event::custom("command", Vec::new()).is_err());
        assert!(Event::custom("plain", Vec::new()).is_err());
        assert!(Event::custom("", Vec::new()).is_err());
        assert!(Event::custom(".x", Vec::new()).is_err());
        assert!(Event::custom("x.", Vec::new()).is_err());
        assert!(Event::custom("x..y", Vec::new()).is_err());
        assert!(Event::custom("x:", Vec::new()).is_err());
        assert!(Event::custom("arang.buffer", Vec::new()).is_err());
        assert!(Event::custom("arang:x", Vec::new()).is_err());
    }

    #[test]
    fn custom_accepts_namespaced_names() {
        let dotted = Event::custom("plugin.foo.lint", vec![Value::Bool(true)]).unwrap();
        assert_eq!(dotted.canonical_name(), "plugin.foo.lint");
        let colon = Event::custom("statusclock:tick", Vec::new()).unwrap();
        assert_eq!(colon.canonical_name(), "statusclock:tick");
        match dotted {
            Event::Custom { payload, .. } => assert_eq!(payload, vec![Value::Bool(true)]),
            _ => panic!("expected custom"),
        }
    }

    #[test]
    fn owner_keys_roundtrip() {
        assert_eq!(EventOwner::Global.key(), "global");
        assert_eq!(EventOwner::module("foo").key(), "foo");
        assert_eq!(EventOwner::Buffer(9).key(), "buffer:9");
        assert_eq!(EventOwner::from_key("global"), EventOwner::Global);
        assert_eq!(EventOwner::from_key("foo"), EventOwner::module("foo"));
        assert_eq!(EventOwner::from_key("buffer:9"), EventOwner::Buffer(9));
    }

    #[test]
    fn event_filter_matching() {
        let ev = Event::BufferChanged { id: 1, version: 2 };
        assert!(EventFilter::Any.matches(&ev));
        assert!(EventFilter::Name("buffer:change".into()).matches(&ev));
        assert!(!EventFilter::Name("buffer:open".into()).matches(&ev));
        let custom = Event::custom("plugin.x.y", Vec::new()).unwrap();
        assert!(EventFilter::CustomPrefix("plugin.x".into()).matches(&custom));
        assert!(!EventFilter::CustomPrefix("plugin.z".into()).matches(&custom));
        assert!(!EventFilter::CustomPrefix("plugin.x".into()).matches(&ev));
    }
}
