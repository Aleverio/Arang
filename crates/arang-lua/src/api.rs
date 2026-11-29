//! The `arang` Lua API. This is the contract plugins are written against.

use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use arang_core::command::{allows_for_owner, CapabilitySet, COMMAND_SOURCE_CORE};
use arang_core::{
    module_owner, Action, Capability, CapabilityRequirement, CommandDescriptor, Cursor,
    MessageLevel, ModuleKind, ModuleManifest, ModuleState, ProvidedCommand, ProvidedEvent,
    Value as CoreValue, MODULE_MANIFEST_SCHEMA,
};
use mlua::{Function, Lua, MultiValue, Result, Table, Value, Variadic};

use crate::convert::{
    buffer_info, core_value, cursor_from_value, cursor_table, expect_string, runtime_error,
    segments, spans, style, to_lua,
};
use crate::shared::Shared;

/// Version of the stable Lua API contract exposed as `arang.api_version`.
/// Additive bindings do not change it; removing or changing an existing
/// binding requires a new major value and a documented migration.
pub const API_VERSION: i32 = 1;

pub fn install(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<()> {
    let arang = lua.create_table()?;
    arang.set("version", env!("CARGO_PKG_VERSION"))?;
    arang.set("api_version", API_VERSION)?;
    arang.set("editor", editor_api(lua, shared)?)?;
    arang.set("buffer", buffer_api(lua, shared)?)?;
    arang.set("fs", fs_api(lua)?)?;
    arang.set("key", key_api(lua, shared)?)?;
    arang.set("cmd", cmd_api(lua, shared)?)?;
    arang.set("module", module_api(lua, shared)?)?;
    arang.set("ui", ui_api(lua, shared)?)?;
    arang.set("log", log_api(lua, shared)?)?;
    arang.set("cap", cap_api(lua)?)?;
    // additive alias: `arang.command` mirrors the legacy `arang.cmd` table
    let command_alias: Value = arang.get("cmd")?;
    arang.set("command", command_alias)?;

    // Core event bus bridge. The bridge owns no Lua callbacks; it only maps
    // Lua ids to core subscription ids and delegates matching/state/owner
    // decisions to `arang_core::EventBus` on `Shared`.
    install_event_bridge(lua, shared)?;
    install_command_bridge(lua, shared)?;
    let bridge: Table = lua.globals().get("__arang_bridge")?;
    let bus_api = lua.create_table()?;
    for name in ["list", "matching", "suspend", "resume"] {
        bus_api.set(name, bridge.get::<Function>(name)?)?;
    }
    arang.set("bus", bus_api)?;

    arang.set(
        "on",
        lua.create_function(|lua, (event, f): (String, Function)| {
            let arang: Table = lua.globals().get("__arang")?;
            require_event_capability(lua, "event.subscribe:", &event)?;
            let add: Function = arang.get("add_hook")?;
            add.call::<i64>((event, f))
        })?,
    )?;
    arang.set(
        "off",
        lua.create_function(|lua, id: i64| {
            let arang: Table = lua.globals().get("__arang")?;
            let remove: Function = arang.get("remove_hook")?;
            remove.call::<()>(id)
        })?,
    )?;
    arang.set(
        "emit",
        lua.create_function(|lua, (event, args): (String, Variadic<Value>)| {
            require_event_capability(lua, "event.emit:", &event)?;
            emit(lua, &event, args.into_iter().collect())
        })?,
    )?;

    // ---- additive typed-event + ownership API (A6 / P1D; old API unchanged)

    // `arang.on_owned(event, fn, owner)` — string event with recorded owner.
    arang.set(
        "on_owned",
        lua.create_function(
            |lua, (event, f, owner): (String, Function, Option<String>)| {
                require_event_capability(lua, "event.subscribe:", &event)?;
                let arang: Table = lua.globals().get("__arang")?;
                let add: Function = arang.get("add_hook")?;
                let owner = match owner {
                    Some(owner) => Value::String(lua.create_string(owner)?),
                    None => Value::Nil,
                };
                add.call::<i64>((event, f, owner))
            },
        )?,
    )?;

    // `arang.unsubscribe(id)` — alias of `arang.off(id)`.
    arang.set(
        "unsubscribe",
        lua.create_function(|lua, id: i64| {
            let arang: Table = lua.globals().get("__arang")?;
            let remove: Function = arang.get("remove_hook")?;
            remove.call::<()>(id)
        })?,
    )?;

    // `arang.unsubscribe_all(owner)` — remove hooks + commands owned by `owner`.
    arang.set(
        "unsubscribe_all",
        lua.create_function(|lua, owner: String| {
            let arang: Table = lua.globals().get("__arang")?;
            let clear: Function = arang.get("unsubscribe_all")?;
            clear.call::<u64>(owner)
        })?,
    )?;

    // `arang.on_typed(event, fn, opts?)` — typed core-event subscription.
    // `event` = canonical name ("buffer:change", ...) or "*"; handler receives
    // a typed event table. `opts.owner` records the subscription owner.
    arang.set(
        "on_typed",
        lua.create_function(
            |lua, (event, f, opts): (Option<String>, Function, Option<Table>)| {
                let arang: Table = lua.globals().get("__arang")?;
                let add: Function = arang.get("add_typed_hook")?;
                let owner = match &opts {
                    Some(opts) => match opts.get::<Option<String>>("owner")? {
                        Some(owner) => Value::String(lua.create_string(owner)?),
                        None => Value::Nil,
                    },
                    None => Value::Nil,
                };
                let event = event.unwrap_or_else(|| "*".to_string());
                require_event_capability(lua, "event.subscribe:", &event)?;
                add.call::<i64>((event, f, owner))
            },
        )?,
    )?;

    // `arang.off_typed(id)` — remove a typed subscription.
    arang.set(
        "off_typed",
        lua.create_function(|lua, id: i64| {
            let arang: Table = lua.globals().get("__arang")?;
            let remove: Function = arang.get("remove_typed_hook")?;
            remove.call::<()>(id)
        })?,
    )?;

    // `arang.emit_custom(name, ...)` — namespaced custom event on the typed
    // channel; core event names / `arang.*` namespace are rejected.
    arang.set(
        "emit_custom",
        lua.create_function(|lua, (name, args): (String, Variadic<Value>)| {
            let payload = args
                .into_iter()
                .map(core_value)
                .collect::<Result<Vec<CoreValue>>>()?;
            let event = arang_core::Event::custom(name.clone(), payload).map_err(core_err)?;
            require_event_capability(lua, "event.emit:", &name)?;
            emit_event_typed(lua, &event)
        })?,
    )?;

    let config = lua.create_table()?;
    config.set(
        "dir",
        shared
            .config_dir
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
    )?;
    config.set(
        "file",
        shared
            .config_file
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
    )?;
    config.set("runtime", shared.runtime_dir.to_string_lossy().to_string())?;
    arang.set("config", config)?;

    lua.globals().set("arang", arang)?;
    Ok(())
}

// ----------------------------------------------------------- event bridge

/// Rust side of the typed-event bridge.
///
/// The core `EventBus` holds subscription metadata (filter, owner, state) and
/// is the only place where matching is decided. Lua callbacks stay in
/// `__arang.typed_hooks`; `__arang.bridge_maps` translates Lua hook ids to
/// core subscription ids. No second callback registry is introduced here.
fn install_event_bridge(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<()> {
    let bridge = lua.create_table()?;

    bridge.set("subscribe", {
        let shared = shared.clone();
        lua.create_function(move |lua, (lua_id, name, owner): (i64, String, String)| {
            let filter = if name == "*" {
                arang_core::EventFilter::Any
            } else {
                arang_core::EventFilter::Name(name)
            };
            let owner = arang_core::EventOwner::from_key(&owner);
            let id = shared
                .event_bus
                .borrow_mut()
                .subscribe(filter, owner, arang_core::SubscriptionState::Active)
                .0;

            let (by_lua, by_core) = bridge_maps(lua)?;
            by_lua.set(lua_id.to_string(), id as i64)?;
            by_core.set(id.to_string(), lua_id)?;
            Ok(id as i64)
        })?
    })?;

    bridge.set("unsubscribe", {
        let shared = shared.clone();
        lua.create_function(move |lua, lua_id: i64| {
            let (by_lua, by_core) = bridge_maps(lua)?;
            let Some(core_id) = by_lua.get::<Option<i64>>(lua_id.to_string())? else {
                return Ok(false);
            };
            let removed = shared
                .event_bus
                .borrow_mut()
                .unsubscribe(arang_core::SubscriptionId(core_id as u64));
            by_lua.set(lua_id.to_string(), Value::Nil)?;
            by_core.set(core_id.to_string(), Value::Nil)?;
            Ok(removed)
        })?
    })?;

    bridge.set("clear_owner", {
        let shared = shared.clone();
        lua.create_function(move |lua, owner: String| {
            let owner = arang_core::EventOwner::from_key(&owner);
            let core_ids: Vec<u64> = shared
                .event_bus
                .borrow()
                .list()
                .into_iter()
                .filter(|subscription| subscription.owner == owner)
                .map(|subscription| subscription.id.0)
                .collect();
            let removed = shared.event_bus.borrow_mut().clear_owner(&owner) as u64;

            let (by_lua, by_core) = bridge_maps(lua)?;
            for core_id in core_ids {
                let key = core_id.to_string();
                if let Some(lua_id) = by_core.get::<Option<i64>>(key.clone())? {
                    by_lua.set(lua_id.to_string(), Value::Nil)?;
                }
                by_core.set(key, Value::Nil)?;
            }
            Ok(removed)
        })?
    })?;

    bridge.set("matching", {
        let shared = shared.clone();
        lua.create_function(move |lua, name: String| {
            let ids: Vec<i64> = if name == "*" {
                shared
                    .event_bus
                    .borrow()
                    .list()
                    .into_iter()
                    .filter(|subscription| {
                        subscription.state == arang_core::SubscriptionState::Active
                    })
                    .map(|subscription| subscription.id.0 as i64)
                    .collect()
            } else {
                let Some(event) = representative_event(&name) else {
                    return Ok(Vec::new());
                };
                shared
                    .event_bus
                    .borrow()
                    .matching(&event)
                    .into_iter()
                    .map(|id| id.0 as i64)
                    .collect()
            };
            // Keep the `lua` argument used on both branches to avoid an
            // unused-variable warning in the wildcard path.
            let _ = lua;
            Ok(ids)
        })?
    })?;

    bridge.set("suspend", {
        let shared = shared.clone();
        lua.create_function(move |lua, lua_id: i64| {
            let (by_lua, _) = bridge_maps(lua)?;
            let Some(core_id) = by_lua.get::<Option<i64>>(lua_id.to_string())? else {
                return Ok(false);
            };
            Ok(shared
                .event_bus
                .borrow_mut()
                .suspend(arang_core::SubscriptionId(core_id as u64)))
        })?
    })?;

    bridge.set("resume", {
        let shared = shared.clone();
        lua.create_function(move |lua, lua_id: i64| {
            let (by_lua, _) = bridge_maps(lua)?;
            let Some(core_id) = by_lua.get::<Option<i64>>(lua_id.to_string())? else {
                return Ok(false);
            };
            Ok(shared
                .event_bus
                .borrow_mut()
                .resume(arang_core::SubscriptionId(core_id as u64)))
        })?
    })?;

    bridge.set("list", {
        let shared = shared.clone();
        lua.create_function(move |lua, ()| {
            let (_, by_core) = bridge_maps(lua)?;
            let rows: Vec<Table> = shared
                .event_bus
                .borrow()
                .list()
                .into_iter()
                .map(|subscription| -> Result<Table> {
                    let row = lua.create_table()?;
                    row.set("id", subscription.id.0 as i64)?;
                    let lua_id = by_core
                        .get::<Option<i64>>(subscription.id.0.to_string())?
                        .unwrap_or(0);
                    row.set("lua_id", lua_id)?;
                    let event = match subscription.filter {
                        arang_core::EventFilter::Any => "*".to_string(),
                        arang_core::EventFilter::Name(name) => name,
                        arang_core::EventFilter::CustomPrefix(prefix) => {
                            format!("{prefix}*")
                        }
                    };
                    let state = match subscription.state {
                        arang_core::SubscriptionState::Active => "active",
                        arang_core::SubscriptionState::Suspended => "suspended",
                        arang_core::SubscriptionState::Removed => "removed",
                    };
                    row.set("event", event)?;
                    row.set("owner", subscription.owner.key())?;
                    row.set("state", state)?;
                    Ok(row)
                })
                .collect::<Result<Vec<_>>>()?;
            Ok(rows)
        })?
    })?;

    lua.globals().set("__arang_bridge", bridge)?;
    Ok(())
}

fn bridge_maps(lua: &Lua) -> Result<(Table, Table)> {
    let arang: Table = lua.globals().get("__arang")?;
    let maps: Table = arang.get("bridge_maps")?;
    Ok((maps.get("by_lua")?, maps.get("by_core")?))
}

/// Build a representative event for a canonical name so the core bus can do
/// the matching. Invalid custom names yield `None` (no core match).
fn representative_event(name: &str) -> Option<arang_core::Event> {
    match name {
        "buffer:change" => Some(arang_core::Event::BufferChanged { id: 0, version: 0 }),
        "cursor:move" => Some(arang_core::Event::CursorMoved { id: 0 }),
        "buffer:open" => Some(arang_core::Event::BufferOpened { id: 0 }),
        "buffer:close" => Some(arang_core::Event::BufferClosed { id: 0 }),
        "mode:change" => Some(arang_core::Event::ModeChanged {
            from: None,
            to: String::new(),
        }),
        "command" => Some(arang_core::Event::CommandExecuted { id: String::new() }),
        other => arang_core::Event::custom(other, Vec::new()).ok(),
    }
}

// -------------------------------------------------------- command bridge

/// Rust side of the command-descriptor bridge.
///
/// Lua keeps the callable functions in `__arang.commands`; the core
/// `CommandRegistry` owns descriptors, duplicate detection, argument schemas,
/// and capability requirements. Lua helpers delegate registry mutations here.
fn install_command_bridge(lua: &Lua, shared: &Rc<Shared>) -> mlua::Result<()> {
    let bridge = lua.create_table()?;

    bridge.set("register", {
        let shared = shared.clone();
        lua.create_function(
            move |lua, (name, meta, owner): (String, Option<Table>, String)| {
                let mut descriptor = command_descriptor_from_opts(lua, &name, meta)?;
                let source = if name.starts_with("arang.")
                    && arang_core::command::is_trusted_owner(&owner)
                {
                    arang_core::COMMAND_SOURCE_CORE.to_string()
                } else {
                    owner.clone()
                };
                descriptor.source = source.clone();

                let mut registry = shared.command_registry.borrow_mut();
                if arang_core::command::is_namespaced_command_id(&name) {
                    registry.register(descriptor).map_err(core_err)?;
                } else {
                    registry.register_synthetic(descriptor).map_err(core_err)?;
                }
                Ok(source)
            },
        )?
    })?;

    bridge.set("remove", {
        let shared = shared.clone();
        lua.create_function(move |_, name: String| {
            Ok(shared.command_registry.borrow_mut().remove(&name))
        })?
    })?;

    bridge.set("get", {
        let shared = shared.clone();
        lua.create_function(move |lua, name: String| {
            let registry = shared.command_registry.borrow();
            match registry.get(&name) {
                Some(descriptor) => Ok(Some(descriptor_to_lua(lua, descriptor)?)),
                None => Ok(None),
            }
        })?
    })?;

    bridge.set("list", {
        let shared = shared.clone();
        lua.create_function(move |lua, ()| {
            let rows = shared
                .command_registry
                .borrow()
                .list()
                .iter()
                .map(|descriptor| descriptor_to_lua(lua, descriptor))
                .collect::<Result<Vec<_>>>()?;
            Ok(rows)
        })?
    })?;

    lua.globals().set("__arang_cmd_bridge", bridge)?;
    Ok(())
}

// --------------------------------------------------------------------- utils

fn emit(lua: &Lua, event: &str, args: Vec<Value>) -> Result<()> {
    let arang: Table = lua.globals().get("__arang")?;
    let helper: Function = arang.get("emit_args")?;
    let table = lua.create_table()?;
    for (index, value) in args.into_iter().enumerate() {
        table.set(index + 1, value)?;
    }
    helper.call::<()>((event, table))
}

fn core_err(error: arang_core::Error) -> mlua::Error {
    runtime_error(error.to_string())
}

// ------------------------------------------------------ capability enforcement

fn current_owner(lua: &Lua) -> Result<String> {
    let arang: Table = lua.globals().get("__arang")?;
    let helper: Function = arang.get("owner_or_default")?;
    helper.call::<String>(())
}

/// Core trust list plus declared owner metadata. An owner that was never
/// declared keeps legacy trusted behaviour (old Lua code may assign
/// `__arang.current_owner` directly); host-loaded plugin owners are declared
/// as community by the host's `exec_as` bridge.
fn owner_is_trusted(lua: &Lua, owner: &str) -> Result<bool> {
    if arang_core::command::is_trusted_owner(owner) {
        return Ok(true);
    }
    let arang: Table = lua.globals().get("__arang")?;
    let meta: Table = arang.get("owner_meta")?;
    let declared: Option<Table> = meta.get(owner)?;
    Ok(match declared {
        Some(entry) => entry.get::<Option<bool>>("trusted")?.unwrap_or(false),
        None => true,
    })
}

fn owner_grant_table(lua: &Lua, owner: &str) -> Result<Table> {
    let arang: Table = lua.globals().get("__arang")?;
    let grants: Table = arang.get("capability_grants")?;
    match grants.get::<Option<Table>>(owner)? {
        Some(entry) => Ok(entry),
        None => {
            let entry = lua.create_table()?;
            grants.set(owner, entry.clone())?;
            Ok(entry)
        }
    }
}

fn capability_set_for_owner(lua: &Lua, owner: &str) -> Result<CapabilitySet> {
    let arang: Table = lua.globals().get("__arang")?;
    let grants: Table = arang.get("capability_grants")?;
    let mut set = CapabilitySet::new();
    if let Some(entry) = grants.get::<Option<Table>>(owner)? {
        for pair in entry.pairs::<String, bool>() {
            let (name, enabled) = pair?;
            if enabled {
                if let Ok(cap) = Capability::parse(&name) {
                    set.grant(cap);
                }
            }
        }
    }
    Ok(set)
}

fn require_capability(lua: &Lua, cap: Capability) -> Result<()> {
    let owner = current_owner(lua)?;
    let grants = capability_set_for_owner(lua, &owner)?;
    if owner_is_trusted(lua, &owner)?
        || allows_for_owner(&owner, &grants, &cap)
        || event_wildcard_allows(&grants, &cap)
    {
        return Ok(());
    }
    Err(runtime_error(format!(
        "capability denied: {} for owner {}",
        cap.name(),
        owner
    )))
}

/// A manifest may request `event.emit:*` / `event.subscribe:*`. Those grants
/// match every event in the corresponding namespace (A3).
fn event_wildcard_allows(grants: &CapabilitySet, cap: &Capability) -> bool {
    match cap {
        Capability::EventEmit(_) => grants.contains(&Capability::EventEmit("*".to_string())),
        Capability::EventSubscribe(_) => {
            grants.contains(&Capability::EventSubscribe("*".to_string()))
        }
        _ => false,
    }
}

fn require_event_capability(lua: &Lua, prefix: &str, event: &str) -> Result<()> {
    let cap = Capability::parse(&format!("{prefix}{event}")).map_err(core_err)?;
    require_capability(lua, cap)
}

fn require_trusted_owner(lua: &Lua) -> Result<()> {
    let owner = current_owner(lua)?;
    if owner_is_trusted(lua, &owner)? {
        Ok(())
    } else {
        Err(runtime_error(format!(
            "capability management denied for owner {owner}"
        )))
    }
}

fn capability_values(values: Variadic<Value>) -> Result<Vec<Capability>> {
    let mut out = Vec::new();
    for value in values {
        out.extend(capability_list_from_value(value)?);
    }
    Ok(out)
}

/// Wrap existing API functions with one capability check; signatures stay intact.
fn guard_api(lua: &Lua, table: &Table, cap: Capability, names: &[&str]) -> Result<()> {
    for &name in names {
        let function: Function = table.get(name)?;
        let cap = cap.clone();
        let guarded = lua.create_function(move |lua, args: Variadic<Value>| {
            require_capability(lua, cap.clone())?;
            function.call::<MultiValue>(args)
        })?;
        table.set(name, guarded)?;
    }
    Ok(())
}

// --------------------------------------------------------- scoped fs access

#[derive(Clone, Copy)]
enum FsScopeKind {
    Read,
    Write,
    List,
}

impl FsScopeKind {
    fn base(self) -> Capability {
        match self {
            FsScopeKind::Read => Capability::FsRead,
            FsScopeKind::Write => Capability::FsWrite,
            FsScopeKind::List => Capability::FsList,
        }
    }
}

/// Collapse `.` and `..` lexically and make the path absolute. `..` at the
/// filesystem root is a no-op, matching path resolution semantics.
fn normalize_absolute(path: &str) -> PathBuf {
    let raw = Path::new(path);
    let joined = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(raw)
    };

    let mut normalized = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push("/"),
            Component::CurDir => {}
            Component::ParentDir => {
                if !normalized.pop() {
                    normalized.push("..");
                }
            }
            Component::Normal(part) => normalized.push(part),
        }
    }
    if normalized.as_os_str().is_empty() {
        PathBuf::from("/")
    } else {
        normalized
    }
}

fn resolved_path(path: &Path) -> PathBuf {
    if path.exists() {
        path.canonicalize()
            .unwrap_or_else(|_| normalize_absolute(&path.to_string_lossy()))
    } else {
        normalize_absolute(&path.to_string_lossy())
    }
}

fn within_scope(target: &Path, roots: &[PathBuf]) -> bool {
    let target = resolved_path(target);
    roots
        .iter()
        .any(|root| target.starts_with(resolved_path(root)))
}

fn scoped_roots(lua: &Lua, kind: FsScopeKind) -> Result<Vec<PathBuf>> {
    let owner = current_owner(lua)?;
    let set = capability_set_for_owner(lua, &owner)?;
    let mut roots = Vec::new();
    for name in set.names() {
        let Ok(capability) = Capability::parse(&name) else {
            continue;
        };
        let scope = match (kind, capability) {
            (FsScopeKind::Read, Capability::FsReadScope(scope)) => Some(scope),
            (FsScopeKind::Write, Capability::FsWriteScope(scope)) => Some(scope),
            (FsScopeKind::List, Capability::FsListScope(scope)) => Some(scope),
            _ => None,
        };
        if let Some(scope) = scope {
            roots.push(normalize_absolute(&scope));
        }
    }
    roots.sort();
    roots.dedup();
    Ok(roots)
}

fn require_scoped_fs(lua: &Lua, base: Capability, kind: FsScopeKind, path: &str) -> Result<()> {
    let owner = current_owner(lua)?;
    if owner_is_trusted(lua, &owner)? {
        return Ok(());
    }
    let set = capability_set_for_owner(lua, &owner)?;
    if set.contains(&base) {
        return Ok(());
    }
    let roots = scoped_roots(lua, kind)?;
    if roots.is_empty() {
        return Err(runtime_error(format!("capability denied: {}", base.name())));
    }
    let target = normalize_absolute(path);
    if within_scope(&target, &roots) {
        return Ok(());
    }
    Err(runtime_error(format!(
        "capability denied: {} outside allowed scope for path {path}",
        base.name()
    )))
}

/// Like [`guard_api`], but accepts either the unscoped capability or a scope
/// that contains the first argument (the path).
fn guard_fs_api(
    lua: &Lua,
    table: &Table,
    base: Capability,
    kind: FsScopeKind,
    names: &[&str],
) -> Result<()> {
    for &name in names {
        let function: Function = table.get(name)?;
        let owned_name = name.to_string();
        let base = base.clone();
        let guarded = lua.create_function(move |lua, args: Variadic<Value>| {
            let path = match args.first() {
                Some(Value::String(path)) => path.to_string_lossy().to_string(),
                Some(Value::Nil) | None => ".".to_string(),
                Some(other) => {
                    return Err(runtime_error(format!(
                        "{owned_name} path must be a string, got {}",
                        other.type_name()
                    )))
                }
            };
            require_scoped_fs(lua, base.clone(), kind, &path)?;
            function.call::<MultiValue>(args)
        })?;
        table.set(name, guarded)?;
    }
    Ok(())
}

/// Additive capability management API. Grant/revoke/declare are restricted to
/// trusted owners; the Rust host bridge uses that same path for community owners.
fn cap_api(lua: &Lua) -> Result<Table> {
    let table = lua.create_table()?;

    table.set(
        "current",
        lua.create_function(|lua, ()| current_owner(lua))?,
    )?;
    table.set(
        "require",
        lua.create_function(|lua, name: String| {
            let cap = Capability::parse(&name).map_err(core_err)?;
            require_capability(lua, cap)
        })?,
    )?;
    table.set(
        "has",
        lua.create_function(|lua, (owner, name): (String, String)| {
            let cap = Capability::parse(&name).map_err(core_err)?;
            Ok(owner_is_trusted(lua, &owner)?
                || allows_for_owner(&owner, &capability_set_for_owner(lua, &owner)?, &cap))
        })?,
    )?;
    table.set(
        "grant",
        lua.create_function(|lua, (owner, caps): (String, Variadic<Value>)| {
            require_trusted_owner(lua)?;
            let mut count = 0usize;
            for cap in capability_values(caps)? {
                owner_grant_table(lua, &owner)?.set(cap.name(), true)?;
                count += 1;
            }
            Ok(count)
        })?,
    )?;
    table.set(
        "revoke",
        lua.create_function(|lua, (owner, caps): (String, Variadic<Value>)| {
            require_trusted_owner(lua)?;
            let arang: Table = lua.globals().get("__arang")?;
            let grants: Table = arang.get("capability_grants")?;
            let mut count = 0usize;
            for cap in capability_values(caps)? {
                let name = cap.name();
                if let Some(entry) = grants.get::<Option<Table>>(owner.clone())? {
                    if entry.get::<Option<bool>>(name.clone())?.is_some() {
                        entry.set(name, Value::Nil)?;
                        count += 1;
                    }
                }
            }
            Ok(count)
        })?,
    )?;
    // `declare(owner, { namespace=, trusted=, capabilities= })` records owner
    // metadata; `trusted` defaults to false, so community owners stay deny.
    table.set(
        "declare",
        lua.create_function(|lua, (owner, opts): (String, Option<Table>)| {
            require_trusted_owner(lua)?;
            let arang: Table = lua.globals().get("__arang")?;
            let meta: Table = arang.get("owner_meta")?;
            let entry = lua.create_table()?;
            entry.set(
                "namespace",
                match &opts {
                    Some(opts) => opts.get::<Option<String>>("namespace")?,
                    None => None,
                },
            )?;
            entry.set(
                "trusted",
                match &opts {
                    Some(opts) => opts.get::<Option<bool>>("trusted")?.unwrap_or(false),
                    None => false,
                },
            )?;
            meta.set(owner.clone(), entry)?;
            let caps = match opts {
                Some(opts) => capability_list_from_value(opts.get::<Value>("capabilities")?)?,
                None => Vec::new(),
            };
            let mut granted = 0usize;
            for cap in caps {
                owner_grant_table(lua, &owner)?.set(cap.name(), true)?;
                granted += 1;
            }
            Ok(granted)
        })?,
    )?;
    table.set(
        "with_owner",
        lua.create_function(
            |lua, (owner, function, args): (String, Function, Variadic<Value>)| {
                let arang: Table = lua.globals().get("__arang")?;
                let previous: Value = arang.get("current_owner")?;
                arang.set("current_owner", owner)?;
                let result = function.call::<MultiValue>(args);
                arang.set("current_owner", previous)?;
                result
            },
        )?,
    )?;

    Ok(table)
}

// ------------------------------------------------------- module lifecycle API

/// Phase 4 developer-extension API. Mutating operations are restricted to a
/// trusted owner (host/runtime), so community modules cannot install other
/// modules or change lifecycle state. Read-only discovery is open to everyone.
fn module_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;
    table.set("schema", MODULE_MANIFEST_SCHEMA)?;

    let s = shared.clone();
    table.set(
        "load",
        lua.create_function(move |lua, manifest: Table| {
            require_trusted_owner(lua)?;
            let manifest = manifest_from_lua(lua, manifest)?;
            let owner = module_owner(&manifest.id);
            let requested = manifest.capabilities.clone();
            s.module_registry
                .borrow_mut()
                .load(manifest, env!("CARGO_PKG_VERSION"))
                .map_err(core_err)?;
            declare_module_owner(lua, &owner, &requested)?;
            Ok(owner)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "activate",
        lua.create_function(move |lua, (id, hooks): (String, Table)| {
            require_trusted_owner(lua)?;
            let (manifest, first_load) = {
                let mut registry = s.module_registry.borrow_mut();
                registry.activate(&id).map_err(core_err)?;
                let first_load = registry.mark_loaded(&id).map_err(core_err)?;
                let manifest = registry
                    .manifest(&id)
                    .cloned()
                    .ok_or_else(|| runtime_error(format!("no module with id {id}")))?;
                (manifest, first_load)
            };
            let owner = module_owner(&id);
            require_declared_hooks(&hooks, &manifest)?;
            let result = (|| -> Result<()> {
                if first_load {
                    call_module_hook(lua, &hooks, "on_load", &owner)?;
                }
                call_module_hook(lua, &hooks, "on_activate", &owner)?;
                Ok(())
            })();
            if let Err(error) = result {
                let _ = cleanup_module_owner(lua, &owner);
                s.module_registry.borrow_mut().fail_activation(&id);
                return Err(error);
            }
            Ok(true)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "suspend",
        lua.create_function(move |lua, (id, hooks): (String, Table)| {
            require_trusted_owner(lua)?;
            let manifest = {
                let mut registry = s.module_registry.borrow_mut();
                registry.suspend(&id).map_err(core_err)?;
                registry
                    .manifest(&id)
                    .cloned()
                    .ok_or_else(|| runtime_error(format!("no module with id {id}")))?
            };
            let owner = module_owner(&id);
            require_declared_hooks(&hooks, &manifest)?;
            let result = call_module_hook(lua, &hooks, "on_suspend", &owner);
            let removed = cleanup_module_owner(lua, &owner)?;
            if result.is_err() {
                s.module_registry
                    .borrow_mut()
                    .resume(&id)
                    .map_err(core_err)?;
            }
            result?;
            Ok(removed)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "resume",
        lua.create_function(move |lua, (id, hooks): (String, Table)| {
            require_trusted_owner(lua)?;
            let manifest = {
                let mut registry = s.module_registry.borrow_mut();
                registry.resume(&id).map_err(core_err)?;
                registry
                    .manifest(&id)
                    .cloned()
                    .ok_or_else(|| runtime_error(format!("no module with id {id}")))?
            };
            require_declared_hooks(&hooks, &manifest)?;
            call_module_hook(lua, &hooks, "on_resume", &module_owner(&id))?;
            Ok(true)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "unload",
        lua.create_function(move |lua, (id, hooks): (String, Table)| {
            require_trusted_owner(lua)?;
            let manifest = s
                .module_registry
                .borrow()
                .manifest(&id)
                .cloned()
                .ok_or_else(|| runtime_error(format!("no module with id {id}")))?;
            require_declared_hooks(&hooks, &manifest)?;
            let result = call_module_hook(lua, &hooks, "on_unload", &module_owner(&id));
            let removed = cleanup_module_owner(lua, &module_owner(&id))?;
            s.module_registry
                .borrow_mut()
                .unload(&id)
                .map_err(core_err)?;
            result?;
            Ok(removed)
        })?,
    )?;

    table.set(
        "cleanup",
        lua.create_function(move |lua, id: String| {
            require_trusted_owner(lua)?;
            cleanup_module_owner(lua, &module_owner(&id))
        })?,
    )?;

    table.set(
        "owner",
        lua.create_function(|_, id: String| Ok(module_owner(&id)))?,
    )?;

    let s = shared.clone();
    table.set(
        "profile",
        lua.create_function(move |_, ()| Ok(s.module_registry.borrow().profile().name()))?,
    )?;

    let s = shared.clone();
    table.set(
        "state",
        lua.create_function(move |_, id: String| {
            Ok(s.module_registry
                .borrow()
                .state(&id)
                .map(ModuleState::as_str))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "list",
        lua.create_function(move |lua, ()| {
            let result = lua.create_table()?;
            for (index, info) in s.module_registry.borrow().list().into_iter().enumerate() {
                let entry = lua.create_table()?;
                entry.set("id", info.id.as_str())?;
                entry.set("name", info.name.as_str())?;
                entry.set("kind", info.kind.as_str())?;
                entry.set("state", info.state.as_str())?;
                entry.set("owner", module_owner(&info.id).as_str())?;
                result.set(index + 1, entry)?;
            }
            Ok(result)
        })?,
    )?;

    Ok(table)
}

fn manifest_string(value: Value, field: &str) -> Result<String> {
    match value {
        Value::String(value) => Ok(value.to_string_lossy().to_string()),
        other => Err(runtime_error(format!(
            "{field} must be a string, got {}",
            other.type_name()
        ))),
    }
}

fn manifest_opt_string(table: &Table, field: &str) -> Result<Option<String>> {
    match table.get::<Value>(field)? {
        Value::Nil => Ok(None),
        value => Ok(Some(manifest_string(value, field)?)),
    }
}

fn manifest_bool(table: &Table, field: &str, default: bool) -> Result<bool> {
    match table.get::<Value>(field)? {
        Value::Nil => Ok(default),
        Value::Boolean(value) => Ok(value),
        other => Err(runtime_error(format!(
            "{field} must be a boolean, got {}",
            other.type_name()
        ))),
    }
}

fn manifest_string_list(value: Value, field: &str) -> Result<Vec<String>> {
    match value {
        Value::Nil => Ok(Vec::new()),
        Value::Table(table) => {
            let mut out = Vec::new();
            for item in table.sequence_values::<Value>() {
                out.push(manifest_string(item?, field)?);
            }
            Ok(out)
        }
        other => Err(runtime_error(format!(
            "{field} must be a list of strings, got {}",
            other.type_name()
        ))),
    }
}

fn manifest_check_keys(table: &Table, field: &str, allowed: &[&str]) -> Result<()> {
    for pair in table.pairs::<String, Value>() {
        let (key, _) = pair?;
        if !allowed.contains(&key.as_str()) && !key.starts_with("x_") && !key.starts_with("x.") {
            return Err(runtime_error(format!("{field}: unknown field {key}")));
        }
    }
    Ok(())
}

/// Convert the manifest Lua table into the portable core contract. Unknown
/// fields are rejected except under the `x` extension namespace.
fn manifest_from_lua(_lua: &Lua, value: Table) -> Result<ModuleManifest> {
    manifest_check_keys(
        &value,
        "manifest",
        &[
            "schema",
            "module",
            "api",
            "dependencies",
            "capabilities",
            "compatibility",
            "lifecycle",
            "provides",
            "x",
        ],
    )?;
    let module: Table = value.get("module")?;
    manifest_check_keys(
        &module,
        "module",
        &[
            "id",
            "name",
            "version",
            "kind",
            "entry",
            "description",
            "authors",
            "license",
            "homepage",
            "repository",
            "official",
        ],
    )?;

    let id = manifest_string(module.get::<Value>("id")?, "module.id")?;
    let name = manifest_string(module.get::<Value>("name")?, "module.name")?;
    let version = manifest_string(module.get::<Value>("version")?, "module.version")?;
    let kind = ModuleKind::parse(&manifest_string(
        module.get::<Value>("kind")?,
        "module.kind",
    )?)
    .map_err(core_err)?;
    let entry = PathBuf::from(manifest_string(
        module.get::<Value>("entry")?,
        "module.entry",
    )?);
    let license = manifest_string(module.get::<Value>("license")?, "module.license")?;
    let mut manifest = ModuleManifest::new(id, name, version, kind, entry, license);
    manifest.schema = manifest_string(value.get::<Value>("schema")?, "schema")?;
    manifest.description = manifest_opt_string(&module, "description")?;
    manifest.authors = manifest_string_list(module.get::<Value>("authors")?, "module.authors")?;
    manifest.homepage = manifest_opt_string(&module, "homepage")?;
    manifest.repository = manifest_opt_string(&module, "repository")?;
    manifest.official = manifest_bool(&module, "official", false)?;

    if let Some(api) = value.get::<Option<Table>>("api")? {
        manifest_check_keys(&api, "api", &["contract", "min_host", "max_host", "lua"])?;
        if let Some(contract) = manifest_opt_string(&api, "contract")? {
            manifest.api_contract = contract;
        }
        if let Some(min) = manifest_opt_string(&api, "min_host")? {
            manifest.min_host = min;
        }
        if let Some(max) = manifest_opt_string(&api, "max_host")? {
            manifest.max_host = max;
        }
        manifest.lua = manifest_opt_string(&api, "lua")?;
    }

    if let Some(dependencies) = value.get::<Option<Table>>("dependencies")? {
        for pair in dependencies.pairs::<String, Value>() {
            let (id, spec) = pair?;
            let (version, optional, purpose) = match spec {
                Value::String(version) => (
                    manifest_string(Value::String(version), "version")?,
                    false,
                    None,
                ),
                Value::Table(table) => (
                    manifest_string(table.get::<Value>("version")?, "dependencies.version")?,
                    manifest_bool(&table, "optional", false)?,
                    manifest_opt_string(&table, "purpose")?,
                ),
                other => {
                    return Err(runtime_error(format!(
                        "dependencies.{id} must be a string or table, got {}",
                        other.type_name()
                    )))
                }
            };
            manifest.dependencies.push(arang_core::ModuleDependency {
                id,
                version,
                optional,
                purpose,
            });
        }
    }

    if let Some(capabilities) = value.get::<Option<Table>>("capabilities")? {
        manifest_check_keys(&capabilities, "capabilities", &["requested", "scopes"])?;
        manifest.capabilities = manifest_string_list(
            capabilities.get::<Value>("requested")?,
            "capabilities.requested",
        )?;
        if let Some(scopes) = capabilities.get::<Option<Table>>("scopes")? {
            for pair in scopes.pairs::<String, Value>() {
                let (name, paths) = pair?;
                manifest
                    .capability_scopes
                    .insert(name, manifest_string_list(paths, "capabilities.scopes")?);
            }
        }
    }

    if let Some(compatibility) = value.get::<Option<Table>>("compatibility")? {
        manifest_check_keys(
            &compatibility,
            "compatibility",
            &["profiles", "platforms", "replaces", "conflicts"],
        )?;
        manifest.compatibility_profiles = manifest_string_list(
            compatibility.get::<Value>("profiles")?,
            "compatibility.profiles",
        )?;
        manifest.compatibility_platforms = manifest_string_list(
            compatibility.get::<Value>("platforms")?,
            "compatibility.platforms",
        )?;
        manifest.replaces = manifest_string_list(
            compatibility.get::<Value>("replaces")?,
            "compatibility.replaces",
        )?;
        manifest.conflicts = manifest_string_list(
            compatibility.get::<Value>("conflicts")?,
            "compatibility.conflicts",
        )?;
    }

    if let Some(lifecycle) = value.get::<Option<Table>>("lifecycle")? {
        manifest_check_keys(
            &lifecycle,
            "lifecycle",
            &[
                "on_load",
                "on_activate",
                "on_suspend",
                "on_resume",
                "on_unload",
            ],
        )?;
        for pair in lifecycle.pairs::<String, Value>() {
            let (hook, target) = pair?;
            manifest.lifecycle.insert(
                hook.clone(),
                manifest_string(target, &format!("lifecycle.{hook}"))?,
            );
        }
    }

    if let Some(provides) = value.get::<Option<Table>>("provides")? {
        manifest_check_keys(&provides, "provides", &["commands", "events"])?;
        if let Some(commands) = provides.get::<Option<Table>>("commands")? {
            for pair in commands.pairs::<String, Value>() {
                let (id, spec) = pair?;
                let mut command = ProvidedCommand::new(id);
                if let Value::Table(table) = spec {
                    command.args = manifest_string_list(
                        table.get::<Value>("args")?,
                        "provides.commands.args",
                    )?;
                    command.capability = manifest_opt_string(&table, "capability")?;
                }
                manifest.provides_commands.push(command);
            }
        }
        if let Some(events) = provides.get::<Option<Table>>("events")? {
            for pair in events.pairs::<String, Value>() {
                let (name, spec) = pair?;
                let mut event = ProvidedEvent::new(name);
                if let Value::Table(table) = spec {
                    event.args =
                        manifest_string_list(table.get::<Value>("args")?, "provides.events.args")?;
                }
                manifest.provides_events.push(event);
            }
        }
    }

    Ok(manifest)
}

fn require_declared_hooks(hooks: &Table, manifest: &ModuleManifest) -> Result<()> {
    for hook in manifest.lifecycle.keys() {
        if hooks.get::<Option<Function>>(hook.as_str())?.is_none() {
            return Err(runtime_error(format!(
                "module {}: missing hook function {hook}",
                manifest.id
            )));
        }
    }
    Ok(())
}

fn call_module_hook(lua: &Lua, hooks: &Table, name: &str, owner: &str) -> Result<bool> {
    let Some(function) = hooks.get::<Option<Function>>(name)? else {
        return Ok(false);
    };
    let arang: Table = lua.globals().get("__arang")?;
    let previous: Value = arang.get("current_owner")?;
    arang.set("current_owner", owner.to_string())?;
    let result = function.call::<()>(());
    arang.set("current_owner", previous)?;
    result.map(|()| true)
}

fn cleanup_module_owner(lua: &Lua, owner: &str) -> Result<u64> {
    let arang: Table = lua.globals().get("__arang")?;
    let clear: Function = arang.get("unsubscribe_all")?;
    clear.call::<u64>(owner.to_string())
}

/// Declare a module owner as community and grant exactly the requested
/// capabilities. Run under the core owner so the trusted-only `cap.declare`
/// gate accepts it.
fn declare_module_owner(lua: &Lua, owner: &str, requested: &[String]) -> Result<()> {
    let arang: Table = lua.globals().get("__arang")?;
    let previous: Value = arang.get("current_owner")?;
    arang.set("current_owner", COMMAND_SOURCE_CORE)?;
    let result = (|| -> Result<()> {
        let global: Table = lua.globals().get("arang")?;
        let cap: Table = global.get("cap")?;
        let declare: Function = cap.get("declare")?;
        let opts = lua.create_table()?;
        opts.set("namespace", owner.to_string())?;
        let list = lua.create_table()?;
        for (index, name) in requested.iter().enumerate() {
            list.set(index + 1, name.as_str())?;
        }
        opts.set("capabilities", list)?;
        declare.call::<i64>((owner.to_string(), opts))?;
        Ok(())
    })();
    arang.set("current_owner", previous)?;
    result
}

fn active_id(shared: &Shared) -> u64 {
    shared.editor.borrow().active_id()
}

fn id_or_active(shared: &Shared, id: Option<u64>) -> u64 {
    id.unwrap_or_else(|| active_id(shared))
}

fn value_to_text(value: Value) -> Result<String> {
    match value {
        Value::String(s) => Ok(s.to_string_lossy().to_string()),
        Value::Table(table) => {
            let mut lines = Vec::new();
            for item in table.sequence_values::<Value>() {
                lines.push(expect_string(item?, "line")?);
            }
            Ok(lines.join("\n"))
        }
        other => Err(runtime_error(format!(
            "expected text or a list of lines, got {}",
            other.type_name()
        ))),
    }
}

fn add_command(lua: &Lua, function: Function) -> Result<String> {
    let arang: Table = lua.globals().get("__arang")?;
    let helper: Function = arang.get("add_command")?;
    helper.call::<String>(function)
}

fn level_from(value: Option<String>) -> MessageLevel {
    match value.unwrap_or_default().to_ascii_lowercase().as_str() {
        "error" | "err" => MessageLevel::Error,
        "warn" | "warning" => MessageLevel::Warn,
        _ => MessageLevel::Info,
    }
}

// -------------------------------------------------------------------- editor

fn editor_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    let s = shared.clone();
    table.set(
        "quit",
        lua.create_function(move |_, code: Option<i32>| {
            s.editor.borrow_mut().quit(code.unwrap_or(0));
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "message",
        lua.create_function(move |_, (text, level): (Value, Option<String>)| {
            let text = expect_string(text, "message")?;
            s.editor.borrow_mut().set_message(text, level_from(level));
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "clear_message",
        lua.create_function(move |_, ()| {
            s.editor.borrow_mut().clear_message();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "redraw",
        lua.create_function(move |_, ()| {
            s.editor.borrow_mut().touch();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "buffer_count",
        lua.create_function(move |_, ()| Ok(s.editor.borrow().buffer_count() as i64))?,
    )?;

    let s = shared.clone();
    table.set(
        "profile",
        lua.create_function(move |_, ()| {
            Ok(s.module_registry.borrow().profile().name().to_string())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "budget",
        lua.create_function(move |lua, ()| {
            let budget = s.editor.borrow().budget();
            let table = lua.create_table()?;
            table.set(
                "max_buffers",
                budget.max_buffers.min(i64::MAX as usize) as i64,
            )?;
            table.set(
                "history_limit",
                budget.history_limit.min(i64::MAX as usize) as i64,
            )?;
            table.set(
                "max_line_bytes",
                budget.max_line_bytes.min(i64::MAX as usize) as i64,
            )?;
            table.set("max_render_cols", budget.max_render_cols as i64)?;
            Ok(table)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "option",
        lua.create_function(move |lua, (name, value): (String, Option<Value>)| {
            if let Some(value) = value {
                let value = core_value(value)?;
                s.editor.borrow_mut().set_option(name.clone(), value);
            }
            match s.editor.borrow().option(&name) {
                Some(value) => to_lua(lua, value),
                None => Ok(Value::Nil),
            }
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "options",
        lua.create_function(move |lua, ()| {
            let table = lua.create_table()?;
            for (name, value) in s.editor.borrow().options() {
                table.set(name.clone(), to_lua(lua, value)?)?;
            }
            Ok(table)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "pending",
        lua.create_function(move |_, ()| Ok(s.keymaps.borrow().pending()))?,
    )?;

    let s = shared.clone();
    table.set(
        "selection",
        lua.create_function(move |lua, ()| {
            let editor = s.editor.borrow();
            match editor.selection_range() {
                Some((start, end)) => {
                    let table = lua.create_table()?;
                    table.set("anchor", cursor_table(lua, start)?)?;
                    table.set("cursor", cursor_table(lua, end)?)?;
                    Ok(Value::Table(table))
                }
                None => Ok(Value::Nil),
            }
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "set_selection",
        lua.create_function(move |_, value: Value| {
            let anchor = cursor_from_value(value)?;
            s.editor.borrow_mut().set_selection(anchor);
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "clear_selection",
        lua.create_function(move |_, ()| {
            s.editor.borrow_mut().clear_selection();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "clipboard",
        lua.create_function(move |_, value: Option<String>| {
            if let Some(text) = value {
                s.editor.borrow_mut().set_clipboard(text);
            }
            Ok(s.editor.borrow().clipboard().to_string())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "cwd",
        lua.create_function(move |_, ()| Ok(s.editor.borrow().cwd.to_string_lossy().to_string()))?,
    )?;

    Ok(table)
}

// -------------------------------------------------------------------- buffer

fn buffer_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    let s = shared.clone();
    table.set(
        "new",
        lua.create_function(move |lua, opts: Option<Table>| {
            let (name, lines) = match &opts {
                Some(opts) => (
                    opts.get::<Option<String>>("name")?,
                    opts.get::<Option<Value>>("lines")?,
                ),
                None => (None, None),
            };
            let id = s.editor.borrow_mut().new_buffer(name);
            if let Some(lines) = lines {
                let text = value_to_text(lines)?;
                let mut editor = s.editor.borrow_mut();
                editor.replace_text(Some(id), &text).map_err(core_err)?;
                if let Some(buffer) = editor.buffer_mut(id) {
                    buffer.cursor = Cursor::default();
                    buffer.mark_clean();
                }
            }
            drop(opts);
            emit(lua, "buffer:open", vec![Value::Integer(id as i64)])?;
            emit_event_typed(lua, &arang_core::Event::BufferOpened { id })?;
            Ok(id as i64)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "open",
        lua.create_function(move |lua, path: String| {
            let id = s
                .editor
                .borrow_mut()
                .open_or_create_path(&path)
                .map_err(core_err)?;
            emit(lua, "buffer:open", vec![Value::Integer(id as i64)])?;
            emit_event_typed(lua, &arang_core::Event::BufferOpened { id })?;
            Ok(id as i64)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "save",
        lua.create_function(move |lua, (first, second): (Value, Option<String>)| {
            let (id, path) = match first {
                Value::Nil => (None, second.map(PathBuf::from)),
                Value::Integer(id) => (Some(id as u64), second.map(PathBuf::from)),
                Value::String(path) => (
                    None,
                    Some(PathBuf::from(path.to_string_lossy().to_string())),
                ),
                other => {
                    return Err(runtime_error(format!(
                        "buffer.save expects an id or path, got {}",
                        other.type_name()
                    )))
                }
            };
            let saved = s.editor.borrow_mut().save(id, path).map_err(core_err)?;
            let buffer_id = id_or_active(&s, id);
            emit(
                lua,
                "buffer:save",
                vec![
                    Value::Integer(buffer_id as i64),
                    Value::String(lua.create_string(saved.to_string_lossy().as_bytes())?),
                ],
            )?;
            Ok(saved.to_string_lossy().to_string())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "reload",
        lua.create_function(move |lua, (id, force): (Option<u64>, Option<bool>)| {
            let id = id_or_active(&s, id);
            let reloaded = s
                .editor
                .borrow_mut()
                .reload_buffer(id, force.unwrap_or(false))
                .map_err(core_err)?;
            if reloaded {
                let version = s
                    .editor
                    .borrow()
                    .buffer(id)
                    .map(|buffer| buffer.version)
                    .unwrap_or(0);
                emit(
                    lua,
                    "buffer:change",
                    vec![Value::Integer(id as i64), Value::Integer(version as i64)],
                )?;
                emit_event_typed(lua, &arang_core::Event::BufferChanged { id, version })?;
            }
            Ok(reloaded)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "close",
        lua.create_function(move |lua, (id, force): (Option<u64>, Option<bool>)| {
            let id = id_or_active(&s, id);
            let closed = s
                .editor
                .borrow_mut()
                .close_buffer(id, force.unwrap_or(false));
            if closed {
                emit(lua, "buffer:close", vec![Value::Integer(id as i64)])?;
                emit_event_typed(lua, &arang_core::Event::BufferClosed { id })?;
            }
            Ok(closed)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "list",
        lua.create_function(move |lua, ()| {
            let editor = s.editor.borrow();
            let list = lua.create_table()?;
            for (index, buffer) in editor.buffers().iter().enumerate() {
                list.set(index + 1, buffer_info(lua, buffer)?)?;
            }
            Ok(list)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "info",
        lua.create_function(move |lua, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            match editor.buffer(id) {
                Some(buffer) => Ok(Value::Table(buffer_info(lua, buffer)?)),
                None => Ok(Value::Nil),
            }
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "current",
        lua.create_function(move |_, ()| Ok(active_id(&s) as i64))?,
    )?;

    let s = shared.clone();
    table.set(
        "focus",
        lua.create_function(move |_, id: u64| Ok(s.editor.borrow_mut().focus(id)))?,
    )?;

    let s = shared.clone();
    table.set(
        "next",
        lua.create_function(move |_, ()| Ok(s.editor.borrow_mut().cycle(1) as i64))?,
    )?;

    let s = shared.clone();
    table.set(
        "prev",
        lua.create_function(move |_, ()| Ok(s.editor.borrow_mut().cycle(-1) as i64))?,
    )?;

    let s = shared.clone();
    table.set(
        "lines",
        lua.create_function(move |lua, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let lines = s.editor.borrow().lines(Some(id)).map_err(core_err)?;
            let table = lua.create_table()?;
            for (index, line) in lines.into_iter().enumerate() {
                table.set(index + 1, line)?;
            }
            Ok(table)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "set_lines",
        lua.create_function(move |_, (first, second): (Value, Option<Value>)| {
            let (id, value) = match first {
                Value::Integer(id) => (Some(id as u64), second),
                Value::String(_) | Value::Table(_) => (None, Some(first)),
                other => {
                    return Err(runtime_error(format!(
                        "buffer.set_lines expects an id, string or table, got {}",
                        other.type_name()
                    )))
                }
            };
            let text = value_to_text(value.unwrap_or(Value::Nil))?;
            s.editor
                .borrow_mut()
                .replace_text(id, &text)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "line",
        lua.create_function(move |_, (number, id): (i64, Option<u64>)| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            let index = number.max(1) as usize - 1;
            Ok(buffer.line(index))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "set_line",
        lua.create_function(move |_, (number, text, id): (i64, String, Option<u64>)| {
            s.editor
                .borrow_mut()
                .set_line(id, number.max(1) as usize - 1, &text)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "line_count",
        lua.create_function(move |_, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            Ok(buffer.line_count() as i64)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "text",
        lua.create_function(move |_, id: Option<u64>| {
            s.editor.borrow().text(id).map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "insert",
        lua.create_function(move |_, (text, id): (String, Option<u64>)| {
            s.editor
                .borrow_mut()
                .insert_text(id, &text)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "insert_at",
        lua.create_function(
            move |_, (line, col, text, id): (i64, i64, String, Option<u64>)| {
                let at = Cursor::new(line.max(1) as usize - 1, col.max(1) as usize - 1);
                s.editor
                    .borrow_mut()
                    .insert_at(id, at, &text)
                    .map_err(core_err)
            },
        )?,
    )?;

    let s = shared.clone();
    table.set(
        "delete",
        lua.create_function(
            move |_,
                  (start_line, start_col, end_line, end_col, id): (
                i64,
                i64,
                i64,
                i64,
                Option<u64>,
            )| {
                let start = Cursor::new(
                    start_line.max(1) as usize - 1,
                    start_col.max(1) as usize - 1,
                );
                let end = Cursor::new(end_line.max(1) as usize - 1, end_col.max(1) as usize - 1);
                s.editor
                    .borrow_mut()
                    .delete_range(id, start, end)
                    .map_err(core_err)
            },
        )?,
    )?;

    let s = shared.clone();
    table.set(
        "cursor",
        lua.create_function(move |lua, id: Option<u64>| {
            let cursor = s.editor.borrow().cursor(id).map_err(core_err)?;
            Ok(Value::Table(cursor_table(lua, cursor)?))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "set_cursor",
        lua.create_function(move |lua, (line, col, id): (i64, i64, Option<u64>)| {
            let cursor = s
                .editor
                .borrow_mut()
                .set_cursor_line_col(id, line.max(1) as usize - 1, col.max(1) as usize - 1)
                .map_err(core_err)?;
            Ok(Value::Table(cursor_table(lua, cursor)?))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "move",
        lua.create_function(move |_, (dline, dcol, id): (i64, i64, Option<u64>)| {
            let mut editor = s.editor.borrow_mut();
            let current = editor.cursor(id).map_err(core_err)?;
            let line = (current.line as i64 + dline).max(0) as usize;
            let col = (current.col as i64 + dcol).max(0) as usize;
            editor
                .set_cursor_line_col(id, line, col)
                .map_err(core_err)?;
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "delete_char",
        lua.create_function(move |_, (count, id): (Option<i64>, Option<u64>)| {
            s.editor
                .borrow_mut()
                .delete_forward(id, count.unwrap_or(1).max(1) as usize)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "delete_back",
        lua.create_function(move |_, (count, id): (Option<i64>, Option<u64>)| {
            s.editor
                .borrow_mut()
                .delete_backward(id, count.unwrap_or(1).max(1) as usize)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "delete_line",
        lua.create_function(move |_, (line, id): (i64, Option<u64>)| {
            s.editor
                .borrow_mut()
                .delete_line(id, line.max(1) as usize - 1)
                .map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "undo",
        lua.create_function(move |_, id: Option<u64>| {
            s.editor.borrow_mut().undo(id).map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "redo",
        lua.create_function(move |_, id: Option<u64>| {
            s.editor.borrow_mut().redo(id).map_err(core_err)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "name",
        lua.create_function(move |_, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            Ok(buffer.name.clone())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "path",
        lua.create_function(move |_, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            Ok(buffer
                .path
                .as_ref()
                .map(|path| path.to_string_lossy().to_string()))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "modified",
        lua.create_function(move |_, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            Ok(buffer.modified)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "filetype",
        lua.create_function(move |_, id: Option<u64>| {
            let id = id_or_active(&s, id);
            let editor = s.editor.borrow();
            let buffer = editor
                .buffer(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            Ok(buffer.filetype.clone())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "set_filetype",
        lua.create_function(move |_, (filetype, id): (Option<String>, Option<u64>)| {
            let id = id_or_active(&s, id);
            let mut editor = s.editor.borrow_mut();
            let buffer = editor
                .buffer_mut(id)
                .ok_or_else(|| runtime_error(format!("no buffer with id {id}")))?;
            buffer.filetype = filetype;
            editor.touch();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "transaction",
        lua.create_function(move |_, (func, opts): (Function, Option<Table>)| {
            let kind = if let Some(opts) = opts {
                match opts.get::<Option<String>>("kind")?.as_deref() {
                    Some("typing") => arang_core::transaction::CommitKind::Typing,
                    Some("command") | None => arang_core::transaction::CommitKind::Command,
                    Some("programmatic") => arang_core::transaction::CommitKind::Programmatic,
                    Some("checkpoint") => arang_core::transaction::CommitKind::Checkpoint,
                    Some(other) => {
                        return Err(runtime_error(format!("unknown transaction kind: {other}")))
                    }
                }
            } else {
                arang_core::transaction::CommitKind::Command
            };

            let active = {
                let editor = s.editor.borrow();
                let id = editor.active_id();
                editor
                    .buffer(id)
                    .map(|b| b.has_active_group())
                    .unwrap_or(false)
            };
            if active {
                func.call::<()>(())?;
                return Ok(Value::Nil);
            }

            s.editor
                .borrow_mut()
                .begin_buffer_transaction(None, kind)
                .map_err(core_err)?;
            let call_result: mlua::Result<()> = func.call(());
            match call_result {
                Ok(()) => {
                    let id = s
                        .editor
                        .borrow_mut()
                        .commit_buffer_transaction(None)
                        .map_err(core_err)?;
                    Ok(id.map(|id| Value::Integer(id as i64)).unwrap_or(Value::Nil))
                }
                Err(err) => {
                    let _ = s.editor.borrow_mut().abort_buffer_transaction(None);
                    Err(err)
                }
            }
        })?,
    )?;

    guard_api(
        lua,
        &table,
        Capability::BufferEdit,
        &[
            "new",
            "open",
            "save",
            "reload",
            "close",
            "set_lines",
            "set_line",
            "insert",
            "insert_at",
            "delete",
            "set_cursor",
            "move",
            "delete_char",
            "delete_back",
            "delete_line",
            "undo",
            "redo",
            "set_filetype",
            "transaction",
        ],
    )?;

    Ok(table)
}

// ------------------------------------------------------------------------ fs

fn fs_api(lua: &Lua) -> Result<Table> {
    let table = lua.create_table()?;

    table.set(
        "read",
        lua.create_function(|_, path: String| {
            std::fs::read_to_string(&path)
                .map_err(|error| runtime_error(format!("{path}: {error}")))
        })?,
    )?;

    table.set(
        "write",
        lua.create_function(|_, (path, text): (String, String)| {
            std::fs::write(&path, text)
                .map(|_| true)
                .map_err(|error| runtime_error(format!("{path}: {error}")))
        })?,
    )?;

    table.set(
        "exists",
        lua.create_function(|_, path: String| Ok(std::path::Path::new(&path).exists()))?,
    )?;

    table.set(
        "is_dir",
        lua.create_function(|_, path: String| Ok(std::path::Path::new(&path).is_dir()))?,
    )?;

    table.set(
        "list",
        lua.create_function(|lua, path: String| {
            let mut entries: Vec<_> = std::fs::read_dir(&path)
                .map_err(|error| runtime_error(format!("{path}: {error}")))?
                .filter_map(|entry| entry.ok())
                .collect();
            entries.sort_by_key(|entry| entry.file_name());
            let list = lua.create_table()?;
            for (index, entry) in entries.into_iter().enumerate() {
                let item = lua.create_table()?;
                item.set("name", entry.file_name().to_string_lossy().to_string())?;
                item.set("path", entry.path().to_string_lossy().to_string())?;
                item.set("is_dir", entry.path().is_dir())?;
                list.set(index + 1, item)?;
            }
            Ok(list)
        })?,
    )?;

    table.set(
        "walk",
        lua.create_function(|lua, (root, opts): (Option<String>, Option<Table>)| {
            let root = root.unwrap_or_else(|| ".".to_string());
            let root_path = PathBuf::from(&root);
            let mut limit = 5000usize;
            let mut hidden = false;
            let mut dirs = false;
            let mut all = false;
            if let Some(opts) = opts {
                limit = opts.get::<Option<i64>>("limit")?.unwrap_or(5000).max(1) as usize;
                hidden = opts.get::<Option<bool>>("hidden")?.unwrap_or(false);
                dirs = opts.get::<Option<bool>>("dirs")?.unwrap_or(false);
                all = opts.get::<Option<bool>>("all")?.unwrap_or(false);
            }
            let mut found = Vec::new();
            let mut stack = vec![root_path.clone()];
            while let Some(directory) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&directory) else {
                    continue;
                };
                for entry in entries.filter_map(|entry| entry.ok()) {
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !hidden && name.starts_with('.') {
                        continue;
                    }
                    let is_dir = path.is_dir();
                    if is_dir {
                        if !all
                            && matches!(
                                name.as_str(),
                                "node_modules" | "target" | "__pycache__" | ".git" | ".hg"
                            )
                        {
                            continue;
                        }
                        if dirs {
                            if let Ok(relative) = path.strip_prefix(&root_path) {
                                found.push(format!(
                                    "{}/",
                                    relative.to_string_lossy().replace('\\', "/")
                                ));
                            }
                        }
                        stack.push(path);
                    } else if let Ok(relative) = path.strip_prefix(&root_path) {
                        found.push(relative.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
            found.sort();
            found.truncate(limit);
            let list = lua.create_table()?;
            for (index, path) in found.into_iter().enumerate() {
                list.set(index + 1, path)?;
            }
            Ok(list)
        })?,
    )?;

    table.set(
        "cwd",
        lua.create_function(|_, ()| {
            Ok(std::env::current_dir()
                .map(|path| path.to_string_lossy().to_string())
                .unwrap_or_default())
        })?,
    )?;

    table.set(
        "chdir",
        lua.create_function(|_, path: String| {
            std::env::set_current_dir(&path)
                .map(|_| true)
                .map_err(|error| runtime_error(format!("{path}: {error}")))
        })?,
    )?;

    table.set(
        "mkdir",
        lua.create_function(|_, path: String| {
            std::fs::create_dir_all(&path)
                .map(|_| true)
                .map_err(|error| runtime_error(format!("{path}: {error}")))
        })?,
    )?;

    table.set(
        "abs",
        lua.create_function(|_, path: String| {
            let path = PathBuf::from(path);
            let absolute = if path.is_absolute() {
                path
            } else {
                std::env::current_dir()
                    .unwrap_or_else(|_| PathBuf::from("."))
                    .join(path)
            };
            Ok(absolute.to_string_lossy().to_string())
        })?,
    )?;

    guard_fs_api(
        lua,
        &table,
        Capability::FsRead,
        FsScopeKind::Read,
        &["read"],
    )?;
    guard_fs_api(
        lua,
        &table,
        Capability::FsWrite,
        FsScopeKind::Write,
        &["write", "mkdir"],
    )?;
    guard_fs_api(
        lua,
        &table,
        Capability::FsList,
        FsScopeKind::List,
        &["exists", "is_dir", "list", "walk"],
    )?;
    guard_api(lua, &table, Capability::FsCwd, &["cwd", "chdir", "abs"])?;

    Ok(table)
}

// ----------------------------------------------------------------------- key

fn key_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    let s = shared.clone();
    table.set(
        "bind",
        lua.create_function(
            move |lua, (map, lhs, rhs, args): (String, String, Value, Option<Table>)| {
                let args = match args {
                    Some(args) => {
                        let mut values = Vec::new();
                        for item in args.sequence_values::<Value>() {
                            values.push(expect_string(item?, "argument")?);
                        }
                        values
                    }
                    None => Vec::new(),
                };
                let action = match rhs {
                    Value::String(name) => {
                        Action::with_args(name.to_string_lossy().to_string(), args)
                    }
                    Value::Function(function) => {
                        Action::with_args(add_command(lua, function)?, args)
                    }
                    other => {
                        return Err(runtime_error(format!(
                            "binding target must be a command name or function, got {}",
                            other.type_name()
                        )))
                    }
                };
                Ok(s.keymaps.borrow_mut().bind(&map, &lhs, action))
            },
        )?,
    )?;

    let s = shared.clone();
    table.set(
        "unbind",
        lua.create_function(move |_, (map, lhs): (String, String)| {
            Ok(s.keymaps.borrow_mut().unbind(&map, &lhs))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "use",
        lua.create_function(move |_, map: String| {
            s.keymaps.borrow_mut().use_map(&map);
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "current",
        lua.create_function(move |_, ()| Ok(s.keymaps.borrow().active().to_string()))?,
    )?;

    let s = shared.clone();
    table.set(
        "pending",
        lua.create_function(move |_, ()| Ok(s.keymaps.borrow().pending()))?,
    )?;

    let s = shared.clone();
    table.set(
        "reset",
        lua.create_function(move |_, ()| {
            s.keymaps.borrow_mut().clear_pending();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "clear",
        lua.create_function(move |_, map: Option<String>| {
            let mut keymaps = s.keymaps.borrow_mut();
            match map {
                Some(map) => keymaps.clear_map(&map),
                None => keymaps.clear_all(),
            }
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "is_bound",
        lua.create_function(move |_, (map, lhs): (String, String)| {
            Ok(s.keymaps.borrow().is_bound(&map, &lhs))
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "maps",
        lua.create_function(move |lua, ()| {
            let keymaps = s.keymaps.borrow();
            let result = lua.create_table()?;
            for (map, bindings) in keymaps.maps() {
                let entries = lua.create_table()?;
                for (lhs, action) in bindings {
                    entries.set(lhs, action.name)?;
                }
                result.set(map, entries)?;
            }
            Ok(result)
        })?,
    )?;

    Ok(table)
}

// ----------------------------------------------------------------------- cmd

fn cmd_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    table.set(
        "register",
        lua.create_function(
            |lua, (name, function, opts): (String, Function, Option<Table>)| {
                require_capability(lua, Capability::CommandRegister)?;
                let arang: Table = lua.globals().get("__arang")?;
                let register: Function = arang.get("register_command")?;
                let descriptor = command_descriptor_from_opts(lua, &name, opts)?;
                let meta = descriptor_to_lua(lua, &descriptor)?;
                register.call::<()>((name, function, meta, Value::Nil))?;
                Ok(true)
            },
        )?,
    )?;

    table.set("run", {
        let shared = shared.clone();
        lua.create_function(move |lua, (name, args): (String, Variadic<Value>)| {
            let values: Vec<Value> = args.into_iter().collect();
            let core_args = values
                .iter()
                .cloned()
                .map(core_value)
                .collect::<Result<Vec<CoreValue>>>()?;

            // The core registry is authoritative for schemas and
            // capability requirements. Empty schemas skip validation so
            // legacy commands with extra arguments keep working.
            {
                let registry = shared.command_registry.borrow();
                if let Some(descriptor) = registry.get(&name) {
                    if !descriptor.args_schema.args.is_empty() {
                        registry
                            .validate_args(&name, &core_args)
                            .map_err(core_err)?;
                    }
                    let owner = current_owner(lua)?;
                    let grants = capability_set_for_owner(lua, &owner)?;
                    registry
                        .authorize(&name, &owner, &grants)
                        .map_err(core_err)?;
                }
            }

            let arang: Table = lua.globals().get("__arang")?;
            let dispatch: Function = arang.get("dispatch")?;
            let table = lua.create_table()?;
            for (index, value) in values.into_iter().enumerate() {
                table.set(index + 1, value)?;
            }
            dispatch.call::<bool>((name, table))
        })?
    })?;

    table.set(
        "exists",
        lua.create_function(|lua, name: String| {
            let arang: Table = lua.globals().get("__arang")?;
            let commands: Table = arang.get("commands")?;
            Ok(matches!(commands.get::<Value>(name)?, Value::Function(_)))
        })?,
    )?;

    table.set(
        "remove",
        lua.create_function(|lua, name: String| {
            let arang: Table = lua.globals().get("__arang")?;
            let remove: Function = arang.get("remove_command")?;
            remove.call::<()>(name)?;
            Ok(())
        })?,
    )?;

    table.set(
        "list",
        lua.create_function(|lua, ()| {
            let arang: Table = lua.globals().get("__arang")?;
            let commands: Table = arang.get("commands")?;
            let list = lua.create_table()?;
            let mut names = Vec::new();
            for pair in commands.pairs::<String, Value>() {
                let (name, value) = pair?;
                if matches!(value, Value::Function(_)) {
                    names.push(name);
                }
            }
            names.sort();
            for (index, name) in names.into_iter().enumerate() {
                list.set(index + 1, name)?;
            }
            Ok(list)
        })?,
    )?;

    table.set(
        "describe",
        lua.create_function(|lua, name: String| {
            let bridge: Table = lua.globals().get("__arang_cmd_bridge")?;
            let get: Function = bridge.get("get")?;
            get.call::<Option<Table>>(name)
        })?,
    )?;

    table.set(
        "list_descriptors",
        lua.create_function(|lua, ()| {
            let bridge: Table = lua.globals().get("__arang_cmd_bridge")?;
            let list: Function = bridge.get("list")?;
            list.call::<Vec<Table>>(())
        })?,
    )?;

    Ok(table)
}

// ------------------------------------------------------------------------ ui

fn ui_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    macro_rules! hook_setter {
        ($name:literal) => {{
            let function = lua.create_function(move |lua, value: Value| {
                let arang: Table = lua.globals().get("__arang")?;
                let ui: Table = arang.get("ui")?;
                match value {
                    Value::Function(function) => ui.set($name, function),
                    Value::Nil => ui.set($name, Value::Nil),
                    other => Err(runtime_error(format!(
                        "{} hook must be a function or nil, got {}",
                        $name,
                        other.type_name()
                    ))),
                }
            })?;
            table.set($name, function)?;
        }};
    }

    hook_setter!("statusline");
    hook_setter!("gutter");
    hook_setter!("cmdline");
    hook_setter!("highlight");

    table.set(
        "overlay",
        lua.create_function(|lua, function: Function| {
            require_capability(lua, Capability::UiOverlay)?;
            let arang: Table = lua.globals().get("__arang")?;
            let add: Function = arang.get("add_overlay")?;
            add.call::<i64>((function, Value::Nil))
        })?,
    )?;

    table.set(
        "remove_overlay",
        lua.create_function(|lua, id: i64| {
            let arang: Table = lua.globals().get("__arang")?;
            let remove: Function = arang.get("remove_overlay")?;
            remove.call::<()>(id)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "prompt",
        lua.create_function(move |lua, opts: Option<Table>| {
            let opts = match opts {
                Some(opts) => opts,
                None => lua.create_table()?,
            };
            let arang: Table = lua.globals().get("__arang")?;
            let next: Function = arang.get("next")?;
            let number: i64 = next.call(())?;
            let tag = format!("prompt_{number}");
            let prompts: Table = arang.get("prompts")?;
            let callbacks = lua.create_table()?;
            for key in ["on_submit", "on_cancel", "on_change"] {
                if let Value::Function(function) = opts.get::<Value>(key)? {
                    callbacks.set(key, function)?;
                }
            }
            prompts.set(tag.clone(), callbacks)?;
            let label = opts
                .get::<Option<String>>("label")?
                .unwrap_or_else(|| "> ".to_string());
            let initial = opts.get::<Option<String>>("initial")?.unwrap_or_default();
            s.editor
                .borrow_mut()
                .start_prompt(tag.clone(), label, initial);
            Ok(tag)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "prompt_info",
        lua.create_function(move |lua, ()| {
            let editor = s.editor.borrow();
            match editor.prompt() {
                Some(prompt) => {
                    let table = lua.create_table()?;
                    table.set("tag", prompt.tag.clone())?;
                    table.set("label", prompt.label.clone())?;
                    table.set("input", prompt.input.clone())?;
                    table.set("cursor", prompt.cursor as i64 + 1)?;
                    Ok(Value::Table(table))
                }
                None => Ok(Value::Nil),
            }
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "cancel_prompt",
        lua.create_function(move |_, ()| {
            s.editor.borrow_mut().cancel_prompt();
            Ok(())
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "size",
        lua.create_function(move |lua, ()| {
            let (width, height) = s.size.get();
            let table = lua.create_table()?;
            table.set("width", width)?;
            table.set("height", height)?;
            Ok(table)
        })?,
    )?;

    let s = shared.clone();
    table.set(
        "redraw",
        lua.create_function(move |_, ()| {
            s.editor.borrow_mut().touch();
            Ok(())
        })?,
    )?;

    Ok(table)
}

// ----------------------------------------------------------------------- log

fn log_api(lua: &Lua, shared: &Rc<Shared>) -> Result<Table> {
    let table = lua.create_table()?;

    macro_rules! log_fn {
        ($name:literal) => {{
            let s = shared.clone();
            let function = lua.create_function(move |_, args: Variadic<Value>| {
                let mut parts = Vec::new();
                for value in args {
                    match value {
                        Value::String(text) => parts.push(text.to_string_lossy().to_string()),
                        Value::Integer(number) => parts.push(number.to_string()),
                        Value::Number(number) => parts.push(number.to_string()),
                        Value::Boolean(boolean) => parts.push(boolean.to_string()),
                        Value::Nil => parts.push("nil".to_string()),
                        other => parts.push(format!("<{}>", other.type_name())),
                    }
                }
                s.log($name, &parts.join(" "));
                Ok(())
            })?;
            table.set($name, function)?;
        }};
    }

    log_fn!("info");
    log_fn!("warn");
    log_fn!("error");
    log_fn!("debug");

    let s = shared.clone();
    table.set(
        "file",
        lua.create_function(move |_, ()| {
            Ok(s.log_path
                .borrow()
                .as_ref()
                .map(|path| path.to_string_lossy().to_string()))
        })?,
    )?;

    Ok(table)
}

// Keep these imports used even when the Lua API is compiled without the
// renderer (headless builds still parse styles through other modules).
#[allow(dead_code)]
fn _unused(value: Value) -> Result<()> {
    let _ = style(value);
    let _ = segments(Value::Nil);
    let _ = spans(Value::Nil);
    let _: Option<CoreValue> = None;
    Ok(())
}

// ------------------------------------------------------- command descriptor

fn string_list(table: &Table, key: &str) -> Result<Vec<String>> {
    match table.get::<Value>(key)? {
        Value::Nil => Ok(Vec::new()),
        Value::Table(list) => {
            let mut out = Vec::new();
            for item in list.sequence_values::<Value>() {
                out.push(expect_string(item?, key)?);
            }
            Ok(out)
        }
        other => Err(runtime_error(format!(
            "{key} must be a list of strings, got {}",
            other.type_name()
        ))),
    }
}

fn capability_from_value(value: Value) -> Result<Capability> {
    match value {
        Value::String(name) => Capability::parse(&name.to_string_lossy()).map_err(core_err),
        other => Err(runtime_error(format!(
            "capability name must be a string, got {}",
            other.type_name()
        ))),
    }
}

fn capability_list_from_value(value: Value) -> Result<Vec<Capability>> {
    match value {
        Value::Nil => Ok(Vec::new()),
        Value::String(_) => Ok(vec![capability_from_value(value)?]),
        Value::Table(list) => {
            let mut out = Vec::new();
            for item in list.sequence_values::<Value>() {
                out.push(capability_from_value(item?)?);
            }
            Ok(out)
        }
        other => Err(runtime_error(format!(
            "capabilities must be a list of strings, got {}",
            other.type_name()
        ))),
    }
}

/// Capability requirement from Lua:
/// nil -> none; "cap" -> all[cap]; {..caps} -> all; {mode=,capabilities=}.
fn capability_requirement_from_value(value: Value) -> Result<CapabilityRequirement> {
    match value {
        Value::Nil => Ok(CapabilityRequirement::None),
        Value::String(_) => Ok(CapabilityRequirement::All(vec![capability_from_value(
            value,
        )?])),
        Value::Table(table) => {
            let mode = table.get::<Option<String>>("mode")?.unwrap_or_default();
            // array form: { "cap", ... }
            let seq_len = table.raw_len();
            if seq_len > 0 {
                let caps = capability_list_from_value(Value::Table(table.clone()))?;
                return Ok(CapabilityRequirement::All(caps));
            }
            let caps = match table.get::<Value>("capabilities")? {
                Value::Nil => capability_list_from_value(Value::Table(table.clone()))?,
                value => capability_list_from_value(value)?,
            };
            Ok(match mode.as_str() {
                "any" => CapabilityRequirement::Any(caps),
                "all" => CapabilityRequirement::All(caps),
                "none" => CapabilityRequirement::None,
                "" => CapabilityRequirement::All(caps),
                other => {
                    return Err(runtime_error(format!(
                        "unknown capability mode '{other}' (any|all|none)"
                    )))
                }
            })
        }
        other => Err(runtime_error(format!(
            "capability must be a name or table, got {}",
            other.type_name()
        ))),
    }
}

fn capability_requirement_to_lua(lua: &Lua, req: &CapabilityRequirement) -> Result<Table> {
    let table = lua.create_table()?;
    table.set("mode", req.mode())?;
    let caps = lua.create_table()?;
    for (index, cap) in req.capabilities().iter().enumerate() {
        caps.set(index + 1, cap.name())?;
    }
    table.set("capabilities", caps)?;
    Ok(table)
}

fn arg_spec_from_value(value: Value) -> Result<arang_core::ArgSpec> {
    let table = match value {
        Value::Table(table) => table,
        other => {
            return Err(runtime_error(format!(
                "args_schema entries must be tables, got {}",
                other.type_name()
            )))
        }
    };
    let name = table
        .get::<Option<String>>("name")?
        .ok_or_else(|| runtime_error("arg spec requires 'name'"))?;
    let type_name = table
        .get::<Option<String>>("type")?
        .or(table.get::<Option<String>>("arg_type")?)
        .unwrap_or_else(|| "value".to_string());
    let arg_type = arang_core::ArgType::parse(&type_name).map_err(core_err)?;
    let required = table.get::<Option<bool>>("required")?.unwrap_or(true);
    let default = match table.get::<Value>("default")? {
        Value::Nil => None,
        value => Some(core_value(value)?),
    };
    let description = table.get::<Option<String>>("description")?;
    let enum_values = match table.get::<Value>("enum_values")? {
        Value::Nil => None,
        Value::Table(list) => {
            let mut out = Vec::new();
            for item in list.sequence_values::<Value>() {
                out.push(core_value(item?)?);
            }
            Some(out)
        }
        other => {
            return Err(runtime_error(format!(
                "enum_values must be a list, got {}",
                other.type_name()
            )))
        }
    };
    Ok(arang_core::ArgSpec {
        name,
        arg_type,
        required,
        default,
        description,
        enum_values,
    })
}

fn arg_schema_from_value(value: Value) -> Result<arang_core::ArgSchema> {
    match value {
        Value::Nil => Ok(arang_core::ArgSchema::new()),
        Value::Table(list) => {
            let mut args = Vec::new();
            for item in list.sequence_values::<Value>() {
                args.push(arg_spec_from_value(item?)?);
            }
            Ok(arang_core::ArgSchema::from(args))
        }
        other => Err(runtime_error(format!(
            "args_schema must be a list, got {}",
            other.type_name()
        ))),
    }
}

fn command_descriptor_from_opts(
    _lua: &Lua,
    name: &str,
    opts: Option<Table>,
) -> Result<CommandDescriptor> {
    let mut descriptor = CommandDescriptor::synthetic(name, "__lua");
    descriptor.hidden = false;
    let Some(opts) = opts else {
        return Ok(descriptor);
    };
    if let Some(title) = opts.get::<Option<String>>("title")? {
        descriptor.title = title;
    }
    descriptor.description = opts.get::<Option<String>>("description")?;
    descriptor.category = opts.get::<Option<String>>("category")?;
    descriptor.aliases = string_list(&opts, "aliases")?;
    descriptor.keywords = string_list(&opts, "keywords")?;
    if !matches!(opts.get::<Value>("args_schema")?, Value::Nil) {
        descriptor.args_schema = arg_schema_from_value(opts.get::<Value>("args_schema")?)?;
    }
    // also accept `args` alias
    if !matches!(opts.get::<Value>("args")?, Value::Nil) {
        descriptor.args_schema = arg_schema_from_value(opts.get::<Value>("args")?)?;
    }
    descriptor.capability = capability_requirement_from_value(opts.get::<Value>("capability")?)?;
    descriptor.when = opts.get::<Option<String>>("when")?;
    descriptor.hidden = opts.get::<Option<bool>>("hidden")?.unwrap_or(false);
    if let Some(source) = opts.get::<Option<String>>("source")? {
        descriptor.source = source;
    }
    Ok(descriptor)
}

fn arg_spec_to_lua(lua: &Lua, spec: &arang_core::ArgSpec) -> Result<Table> {
    let table = lua.create_table()?;
    table.set("name", spec.name.clone())?;
    table.set("type", spec.arg_type.name())?;
    table.set("required", spec.required)?;
    if let Some(default) = &spec.default {
        table.set("default", to_lua(lua, default)?)?;
    }
    if let Some(description) = &spec.description {
        table.set("description", description.clone())?;
    }
    if let Some(enum_values) = &spec.enum_values {
        let values = lua.create_table()?;
        for (index, value) in enum_values.iter().enumerate() {
            values.set(index + 1, to_lua(lua, value)?)?;
        }
        table.set("enum_values", values)?;
    }
    Ok(table)
}

/// Convert a core [`CommandDescriptor`] into a normalized Lua table.
pub(crate) fn descriptor_to_lua(lua: &Lua, descriptor: &CommandDescriptor) -> Result<Table> {
    let table = lua.create_table()?;
    table.set("id", descriptor.id.clone())?;
    table.set("title", descriptor.title.clone())?;
    if let Some(description) = &descriptor.description {
        table.set("description", description.clone())?;
    }
    if let Some(category) = &descriptor.category {
        table.set("category", category.clone())?;
    }
    let aliases = lua.create_table()?;
    for (index, alias) in descriptor.aliases.iter().enumerate() {
        aliases.set(index + 1, alias.clone())?;
    }
    table.set("aliases", aliases)?;
    let keywords = lua.create_table()?;
    for (index, keyword) in descriptor.keywords.iter().enumerate() {
        keywords.set(index + 1, keyword.clone())?;
    }
    table.set("keywords", keywords)?;
    let args_schema = lua.create_table()?;
    for (index, spec) in descriptor.args_schema.args.iter().enumerate() {
        args_schema.set(index + 1, arg_spec_to_lua(lua, spec)?)?;
    }
    table.set("args_schema", args_schema)?;
    table.set(
        "capability",
        capability_requirement_to_lua(lua, &descriptor.capability)?,
    )?;
    if let Some(when) = &descriptor.when {
        table.set("when", when.clone())?;
    }
    table.set("source", descriptor.source.clone())?;
    table.set("hidden", descriptor.hidden)?;
    Ok(table)
}

// --------------------------------------------------------- typed event bridge

/// Convert a typed core [`arang_core::Event`] into a normalized Lua table.
pub(crate) fn event_to_lua(lua: &Lua, event: &arang_core::Event) -> Result<Table> {
    let table = lua.create_table()?;
    table.set("name", event.canonical_name())?;
    table.set("event", event.canonical_name())?;
    match event {
        arang_core::Event::BufferChanged { id, version } => {
            table.set("id", *id as i64)?;
            table.set("version", *version as i64)?;
        }
        arang_core::Event::CursorMoved { id } => {
            table.set("id", *id as i64)?;
        }
        arang_core::Event::BufferOpened { id } => {
            table.set("id", *id as i64)?;
        }
        arang_core::Event::BufferClosed { id } => {
            table.set("id", *id as i64)?;
        }
        arang_core::Event::ModeChanged { from, to } => {
            match from {
                Some(from) => table.set("from", from.clone())?,
                None => table.set("from", Value::Nil)?,
            }
            table.set("to", to.clone())?;
        }
        arang_core::Event::CommandExecuted { id } => {
            table.set("id", id.clone())?;
        }
        arang_core::Event::Custom { payload, .. } => {
            let payload_table = lua.create_table()?;
            for (index, value) in payload.iter().enumerate() {
                payload_table.set(index + 1, to_lua(lua, value)?)?;
            }
            table.set("payload", payload_table)?;
        }
    }
    Ok(table)
}

/// Emit a typed event on the `__arang.emit_typed` channel. Called by the host
/// (Rust); Lua plugins cannot inject into the typed channel directly.
pub(crate) fn emit_event_typed(lua: &Lua, event: &arang_core::Event) -> Result<()> {
    let arang: Table = lua.globals().get("__arang")?;
    let helper: Function = arang.get("emit_typed")?;
    let payload = event_to_lua(lua, event)?;
    let origin = if event.is_core() { "core" } else { "custom" };
    payload.set("origin", origin)?;
    helper.call::<()>((event.canonical_name(), payload, origin))
}
