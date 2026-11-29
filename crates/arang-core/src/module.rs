//! Module lifecycle contract for the developer ecosystem.
//!
//! This module is intentionally free of Lua, TOML, and filesystem access. It
//! owns manifest metadata, validation rules, and the state machine
//! `load -> activate -> suspend -> resume -> unload`. The Lua host and any
//! alternative loader can implement parsing/hooks around this contract.
//!
//! The manifest is a declaration, not a sandbox and not a grant: the host
//! decides which requested capabilities are actually granted.

use std::collections::{HashMap, HashSet};
use std::path::{Component, PathBuf};

use crate::{BuildProfile, Error, Result};

pub const MODULE_MANIFEST_SCHEMA: &str = "arang/module-manifest/v0";
pub const MODULE_API_CONTRACT_V0: &str = "lua-api-v0";
pub const MODULE_LUA_VERSION: &str = "5.4";

/// Capability bases recognised by manifest v0. Scoped names such as
/// `fs.read:/tmp` and event names such as `event.subscribe:plugin.foo:tick`
/// are accepted by checking the part before the first `:`.
pub const KNOWN_CAPABILITIES: [&str; 12] = [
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
    "event.emit",
    "event.subscribe",
];

pub const COMPATIBILITY_PROFILES: [&str; 5] =
    ["full", "minimal", "lightweight", "embedded", "development"];
pub const COMPATIBILITY_PLATFORMS: [&str; 4] = ["linux", "macos", "windows", "embedded"];

/// Owner tag used for commands, hooks, overlays, and capability grants.
pub fn module_owner(id: &str) -> String {
    format!("module.{id}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleKind {
    Plugin,
    Runtime,
    Component,
    Theme,
    Language,
}

impl ModuleKind {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            "plugin" => Ok(Self::Plugin),
            "runtime" => Ok(Self::Runtime),
            "component" => Ok(Self::Component),
            "theme" => Ok(Self::Theme),
            "language" => Ok(Self::Language),
            other => Err(Error::invalid(format!("unknown module kind: {other}"))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plugin => "plugin",
            Self::Runtime => "runtime",
            Self::Component => "component",
            Self::Theme => "theme",
            Self::Language => "language",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleState {
    Loaded,
    Active,
    Suspended,
    Unloaded,
}

impl ModuleState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Loaded => "loaded",
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::Unloaded => "unloaded",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleDependency {
    pub id: String,
    pub version: String,
    pub optional: bool,
    pub purpose: Option<String>,
}

/// Command metadata declared under `provides.commands`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvidedCommand {
    pub id: String,
    pub args: Vec<String>,
    pub capability: Option<String>,
}

impl ProvidedCommand {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            args: Vec::new(),
            capability: None,
        }
    }
}

/// Event metadata declared under `provides.events`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProvidedEvent {
    pub name: String,
    pub args: Vec<String>,
}

impl ProvidedEvent {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            args: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleManifest {
    pub schema: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: ModuleKind,
    pub entry: PathBuf,
    pub description: Option<String>,
    pub authors: Vec<String>,
    pub license: String,
    pub homepage: Option<String>,
    pub repository: Option<String>,
    /// Set by the host for bundled official modules. Community loaders must
    /// leave this false; the `arang.*` id prefix is reserved otherwise.
    pub official: bool,
    pub api_contract: String,
    pub min_host: String,
    pub max_host: String,
    pub lua: Option<String>,
    pub dependencies: Vec<ModuleDependency>,
    pub capabilities: Vec<String>,
    pub capability_scopes: HashMap<String, Vec<String>>,
    pub compatibility_profiles: Vec<String>,
    pub compatibility_platforms: Vec<String>,
    pub replaces: Vec<String>,
    pub conflicts: Vec<String>,
    pub lifecycle: HashMap<String, String>,
    pub provides_commands: Vec<ProvidedCommand>,
    pub provides_events: Vec<ProvidedEvent>,
}

impl ModuleManifest {
    /// Build a manifest with the Phase 0 defaults for API contract, host
    /// range, and Lua version. Callers fill in descriptive fields afterwards.
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        version: impl Into<String>,
        kind: ModuleKind,
        entry: impl Into<PathBuf>,
        license: impl Into<String>,
    ) -> Self {
        Self {
            schema: MODULE_MANIFEST_SCHEMA.to_string(),
            id: id.into(),
            name: name.into(),
            version: version.into(),
            kind,
            entry: entry.into(),
            description: None,
            authors: Vec::new(),
            license: license.into(),
            homepage: None,
            repository: None,
            official: false,
            api_contract: MODULE_API_CONTRACT_V0.to_string(),
            min_host: "0.1.0".to_string(),
            max_host: "<0.2.0".to_string(),
            lua: Some(MODULE_LUA_VERSION.to_string()),
            dependencies: Vec::new(),
            capabilities: Vec::new(),
            capability_scopes: HashMap::new(),
            compatibility_profiles: Vec::new(),
            compatibility_platforms: Vec::new(),
            replaces: Vec::new(),
            conflicts: Vec::new(),
            lifecycle: HashMap::new(),
            provides_commands: Vec::new(),
            provides_events: Vec::new(),
        }
    }

    /// Validate metadata and host compatibility without touching the
    /// filesystem. `available` contains module ids that are already loaded.
    pub fn validate(&self, host_version: &str, available: &HashSet<String>) -> Result<()> {
        if self.schema != MODULE_MANIFEST_SCHEMA {
            return Err(Error::invalid(format!(
                "schema: expected {MODULE_MANIFEST_SCHEMA}, got {}",
                self.schema
            )));
        }
        if !valid_module_id(&self.id) {
            return Err(Error::invalid(format!("module.id: invalid id {}", self.id)));
        }
        if self.id.starts_with("arang.") && !self.official {
            return Err(Error::invalid(format!(
                "module.id: prefix arang. is reserved for official modules ({})",
                self.id
            )));
        }
        if self.name.is_empty() || self.name.chars().count() > 80 {
            return Err(Error::invalid("module.name: must be 1..80 characters"));
        }
        if parse_semver(&self.version).is_none() {
            return Err(Error::invalid(format!(
                "module.version: invalid SemVer {}",
                self.version
            )));
        }
        if self.license.is_empty() {
            return Err(Error::invalid("module.license: must be an SPDX identifier"));
        }
        if self.entry.as_os_str().is_empty()
            || self.entry.is_absolute()
            || self.entry.components().any(|part| {
                matches!(
                    part,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(Error::invalid(format!(
                "module.entry: must stay inside the module directory: {}",
                self.entry.display()
            )));
        }
        if self.api_contract != MODULE_API_CONTRACT_V0 {
            return Err(Error::invalid(format!(
                "api.contract: unsupported contract {}",
                self.api_contract
            )));
        }
        if let Some(lua) = &self.lua {
            if lua != MODULE_LUA_VERSION {
                return Err(Error::invalid(format!(
                    "api.lua: host has {MODULE_LUA_VERSION}, module requests {lua}"
                )));
            }
        }
        if !self.accepts_host(host_version)? {
            return Err(Error::invalid(format!(
                "api: host {host_version} outside [{} - {})",
                self.min_host, self.max_host
            )));
        }

        for dependency in &self.dependencies {
            if !valid_module_id(&dependency.id) {
                return Err(Error::invalid(format!(
                    "dependencies.{}.id: invalid id",
                    dependency.id
                )));
            }
            if dependency.id == self.id {
                return Err(Error::invalid(
                    "dependencies: module cannot depend on itself",
                ));
            }
            if !valid_version_requirement(&dependency.version) {
                return Err(Error::invalid(format!(
                    "dependencies.{}.version: invalid requirement {}",
                    dependency.id, dependency.version
                )));
            }
            if !available.contains(&dependency.id) && !dependency.optional {
                return Err(Error::invalid(format!(
                    "dependencies.{}: required module is not loaded",
                    dependency.id
                )));
            }
        }

        for capability in &self.capabilities {
            if capability.is_empty() {
                return Err(Error::invalid("capabilities.requested: empty capability"));
            }
            let base = capability.split(':').next().unwrap_or("");
            if !KNOWN_CAPABILITIES.contains(&base) {
                return Err(Error::invalid(format!(
                    "capabilities.requested: unknown capability {capability}"
                )));
            }
        }
        for name in self.capability_scopes.keys() {
            if !KNOWN_CAPABILITIES.contains(&name.as_str()) {
                return Err(Error::invalid(format!(
                    "capabilities.scopes.{name}: unknown capability"
                )));
            }
        }

        for profile in &self.compatibility_profiles {
            if !COMPATIBILITY_PROFILES.contains(&profile.as_str()) {
                return Err(Error::invalid(format!(
                    "compatibility.profiles: unknown profile {profile}"
                )));
            }
        }
        for platform in &self.compatibility_platforms {
            if !COMPATIBILITY_PLATFORMS.contains(&platform.as_str()) {
                return Err(Error::invalid(format!(
                    "compatibility.platforms: unknown platform {platform}"
                )));
            }
        }
        for other in self.replaces.iter().chain(self.conflicts.iter()) {
            if !valid_module_id(other) || *other == self.id {
                return Err(Error::invalid(format!(
                    "compatibility: invalid module id {other}"
                )));
            }
        }

        for (hook, target) in &self.lifecycle {
            if !matches!(
                hook.as_str(),
                "on_load" | "on_activate" | "on_suspend" | "on_resume" | "on_unload"
            ) {
                return Err(Error::invalid(format!("lifecycle.{hook}: unknown hook")));
            }
            if target.is_empty() {
                return Err(Error::invalid(format!(
                    "lifecycle.{hook}: empty hook target"
                )));
            }
        }
        for command in &self.provides_commands {
            if command.id.is_empty() || command.id.starts_with('.') || command.id.ends_with('.') {
                return Err(Error::invalid(format!(
                    "provides.commands: invalid command id {}",
                    command.id
                )));
            }
        }
        for event in &self.provides_events {
            if event.name.is_empty() {
                return Err(Error::invalid("provides.events: empty event name"));
            }
        }
        Ok(())
    }

    /// A module with no `compatibility.profiles` declaration supports every
    /// profile. Otherwise the active profile must be listed explicitly.
    pub fn supports_profile(&self, profile: BuildProfile) -> bool {
        self.compatibility_profiles.is_empty()
            || self
                .compatibility_profiles
                .iter()
                .any(|name| name == profile.name())
    }

    /// Check whether `host_version` satisfies `[min_host, max_host)`.
    pub fn accepts_host(&self, host_version: &str) -> Result<bool> {
        let host = parse_semver(host_version)
            .ok_or_else(|| Error::invalid(format!("invalid host version {host_version}")))?;
        let min = parse_semver(&self.min_host)
            .ok_or_else(|| Error::invalid(format!("api.min_host: invalid {}", self.min_host)))?;
        if host < min {
            return Ok(false);
        }
        let raw_max = self.max_host.trim();
        let (inclusive, value) = if let Some(value) = raw_max.strip_prefix("<=") {
            (true, value.trim())
        } else if let Some(value) = raw_max.strip_prefix('<') {
            (false, value.trim())
        } else {
            (false, raw_max)
        };
        let max = parse_semver(value)
            .ok_or_else(|| Error::invalid(format!("api.max_host: invalid {}", self.max_host)))?;
        Ok(if inclusive { host <= max } else { host < max })
    }
}

#[derive(Clone, Debug)]
struct RegisteredModule {
    manifest: ModuleManifest,
    state: ModuleState,
    loaded_once: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleInfo {
    pub id: String,
    pub name: String,
    pub kind: ModuleKind,
    pub state: ModuleState,
}

/// Owns loaded modules and enforces the lifecycle transitions. No Lua
/// callbacks are stored here; the host remains responsible for calling hooks.
#[derive(Default)]
pub struct ModuleRegistry {
    modules: HashMap<String, RegisteredModule>,
    order: Vec<String>,
    profile: BuildProfile,
}

impl ModuleRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn profile(&self) -> BuildProfile {
        self.profile
    }

    /// Select the active build profile. Modules already loaded are not
    /// revalidated; the host should set this before loading any module.
    pub fn set_profile(&mut self, profile: BuildProfile) {
        self.profile = profile;
    }

    /// Validate and record a module in the `Loaded` state.
    pub fn load(&mut self, manifest: ModuleManifest, host_version: &str) -> Result<()> {
        let available: HashSet<String> = self
            .modules
            .keys()
            .filter(|id| self.modules[*id].state != ModuleState::Unloaded)
            .cloned()
            .collect();
        manifest.validate(host_version, &available)?;
        if !manifest.supports_profile(self.profile) {
            return Err(Error::invalid(format!(
                "compatibility.profiles: module {} does not support profile {}",
                manifest.id,
                self.profile.name()
            )));
        }
        if let Some(existing) = self.modules.get(&manifest.id) {
            if existing.state != ModuleState::Unloaded {
                return Err(Error::invalid(format!(
                    "duplicate module id {}",
                    manifest.id
                )));
            }
        }
        for (id, registered) in &self.modules {
            if registered.state == ModuleState::Unloaded {
                continue;
            }
            if registered.manifest.conflicts.contains(&manifest.id)
                || manifest.conflicts.contains(id)
            {
                return Err(Error::invalid(format!(
                    "compatibility.conflicts: {} conflicts with {id}",
                    manifest.id
                )));
            }
        }
        for command in &manifest.provides_commands {
            for (id, registered) in &self.modules {
                if registered.state == ModuleState::Unloaded || manifest.replaces.contains(id) {
                    continue;
                }
                if registered
                    .manifest
                    .provides_commands
                    .iter()
                    .any(|other| other.id == command.id)
                {
                    return Err(Error::invalid(format!(
                        "provides.commands.{}: conflicts with module {id}",
                        command.id
                    )));
                }
            }
        }
        if !self.modules.contains_key(&manifest.id) {
            self.order.push(manifest.id.clone());
        }
        self.modules.insert(
            manifest.id.clone(),
            RegisteredModule {
                manifest,
                state: ModuleState::Loaded,
                loaded_once: false,
            },
        );
        Ok(())
    }

    pub fn activate(&mut self, id: &str) -> Result<()> {
        self.require_state(id, ModuleState::Loaded, ModuleState::Active)?;
        let registered = self.modules.get(id).expect("state checked");
        for dependency in &registered.manifest.dependencies {
            if dependency.optional {
                continue;
            }
            match self.modules.get(&dependency.id).map(|module| module.state) {
                Some(ModuleState::Active) => {}
                Some(state) => {
                    return Err(Error::invalid(format!(
                        "dependencies.{}: expected active, got {}",
                        dependency.id,
                        state.as_str()
                    )))
                }
                None => {
                    return Err(Error::invalid(format!(
                        "dependencies.{}: module is not loaded",
                        dependency.id
                    )))
                }
            }
        }
        self.set_state(id, ModuleState::Active);
        Ok(())
    }

    pub fn suspend(&mut self, id: &str) -> Result<()> {
        self.require_state(id, ModuleState::Active, ModuleState::Suspended)?;
        self.set_state(id, ModuleState::Suspended);
        Ok(())
    }

    pub fn resume(&mut self, id: &str) -> Result<()> {
        self.require_state(id, ModuleState::Suspended, ModuleState::Active)?;
        self.set_state(id, ModuleState::Active);
        Ok(())
    }

    /// Unload is terminal: a module must be loaded again to become active.
    pub fn unload(&mut self, id: &str) -> Result<()> {
        match self.state(id) {
            Some(ModuleState::Loaded | ModuleState::Active | ModuleState::Suspended) => {
                self.set_state(id, ModuleState::Unloaded);
                Ok(())
            }
            Some(ModuleState::Unloaded) => {
                Err(Error::invalid(format!("module {id} is already unloaded")))
            }
            None => Err(Error::not_found(format!("no module with id {id}"))),
        }
    }

    /// Mark `on_load` as executed. The reference Lua host calls this once,
    /// immediately before `on_activate`.
    pub fn mark_loaded(&mut self, id: &str) -> Result<bool> {
        let module = self
            .modules
            .get_mut(id)
            .ok_or_else(|| Error::not_found(format!("no module with id {id}")))?;
        if module.loaded_once {
            return Ok(false);
        }
        module.loaded_once = true;
        Ok(true)
    }

    /// Roll back a failed activation. The host cleans up owner-tagged Lua
    /// resources before calling this.
    pub fn fail_activation(&mut self, id: &str) {
        self.set_state(id, ModuleState::Unloaded);
    }

    pub fn state(&self, id: &str) -> Option<ModuleState> {
        self.modules.get(id).map(|module| module.state)
    }

    pub fn manifest(&self, id: &str) -> Option<&ModuleManifest> {
        self.modules.get(id).map(|module| &module.manifest)
    }

    pub fn list(&self) -> Vec<ModuleInfo> {
        self.order
            .iter()
            .filter_map(|id| self.modules.get(id))
            .map(|registered| ModuleInfo {
                id: registered.manifest.id.clone(),
                name: registered.manifest.name.clone(),
                kind: registered.manifest.kind,
                state: registered.state,
            })
            .collect()
    }

    fn require_state(&self, id: &str, expected: ModuleState, _next: ModuleState) -> Result<()> {
        match self.state(id) {
            Some(actual) if actual == expected => Ok(()),
            Some(actual) => Err(Error::invalid(format!(
                "module {id}: expected {}, got {}",
                expected.as_str(),
                actual.as_str()
            ))),
            None => Err(Error::not_found(format!("no module with id {id}"))),
        }
    }

    fn set_state(&mut self, id: &str, state: ModuleState) {
        if let Some(module) = self.modules.get_mut(id) {
            module.state = state;
        }
    }
}

fn valid_module_id(id: &str) -> bool {
    if id.is_empty() || id.len() > 128 {
        return false;
    }
    let mut segments = id.split('.');
    let first = segments.next().unwrap_or("");
    if !valid_id_segment(first) {
        return false;
    }
    let mut count = 0usize;
    for segment in segments {
        if !valid_id_segment(segment) {
            return false;
        }
        count += 1;
    }
    count >= 1
}

fn valid_id_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn parse_semver(value: &str) -> Option<(u64, u64, u64)> {
    let without_build = value.split_once('+').map(|(left, _)| left).unwrap_or(value);
    let core = without_build
        .split_once('-')
        .map(|(left, _)| left)
        .unwrap_or(without_build);
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut numbers = [0u64; 3];
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        numbers[index] = part.parse().ok()?;
    }
    Some((numbers[0], numbers[1], numbers[2]))
}

fn valid_version_requirement(value: &str) -> bool {
    value.split(',').all(|part| {
        parse_semver(part.trim().trim_start_matches(['<', '>', '=', '^', '~'])).is_some()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(id: &str) -> ModuleManifest {
        ModuleManifest::new(
            id,
            "Test Module",
            "1.0.0",
            ModuleKind::Plugin,
            "init.lua",
            "MIT",
        )
    }

    #[test]
    fn minimal_manifest_lifecycle() {
        let mut registry = ModuleRegistry::new();
        registry
            .load(manifest("com.example.clock"), "0.1.19")
            .unwrap();
        assert_eq!(
            registry.state("com.example.clock"),
            Some(ModuleState::Loaded)
        );
        assert!(registry.mark_loaded("com.example.clock").unwrap());
        assert!(!registry.mark_loaded("com.example.clock").unwrap());
        registry.activate("com.example.clock").unwrap();
        assert_eq!(
            registry.state("com.example.clock"),
            Some(ModuleState::Active)
        );
        registry.suspend("com.example.clock").unwrap();
        registry.resume("com.example.clock").unwrap();
        registry.unload("com.example.clock").unwrap();
        assert_eq!(
            registry.state("com.example.clock"),
            Some(ModuleState::Unloaded)
        );
        assert!(registry.unload("com.example.clock").is_err());
    }

    #[test]
    fn failed_activation_can_roll_back() {
        let mut registry = ModuleRegistry::new();
        registry
            .load(manifest("com.example.clock"), "0.1.19")
            .unwrap();
        registry.activate("com.example.clock").unwrap();
        registry.fail_activation("com.example.clock");
        assert_eq!(
            registry.state("com.example.clock"),
            Some(ModuleState::Unloaded)
        );
        registry
            .load(manifest("com.example.clock"), "0.1.19")
            .unwrap();
    }

    #[test]
    fn duplicate_id_is_rejected_until_unloaded() {
        let mut registry = ModuleRegistry::new();
        registry
            .load(manifest("com.example.clock"), "0.1.19")
            .unwrap();
        let error = registry
            .load(manifest("com.example.clock"), "0.1.19")
            .unwrap_err();
        assert!(error.to_string().contains("duplicate"), "{error}");

        registry.unload("com.example.clock").unwrap();
        registry
            .load(manifest("com.example.clock"), "0.1.19")
            .unwrap();
    }

    #[test]
    fn invalid_entry_and_host_range_are_rejected() {
        let mut outside = manifest("com.example.clock");
        outside.entry = PathBuf::from("../init.lua");
        let error = outside.validate("0.1.19", &HashSet::new()).unwrap_err();
        assert!(error.to_string().contains("module.entry"), "{error}");

        let mut future = manifest("com.example.clock");
        future.max_host = "<0.1.19".to_string();
        let error = future.validate("0.1.19", &HashSet::new()).unwrap_err();
        assert!(error.to_string().contains("outside"), "{error}");
    }

    #[test]
    fn official_prefix_and_unknown_declarations_are_checked() {
        let reserved = manifest("arang.syntax");
        let error = reserved.validate("0.1.19", &HashSet::new()).unwrap_err();
        assert!(error.to_string().contains("reserved"), "{error}");

        let mut official = manifest("arang.syntax");
        official.official = true;
        official
            .validate("0.1.19", &HashSet::new())
            .expect("official module");

        let mut bad_profile = manifest("com.example.clock");
        bad_profile
            .compatibility_profiles
            .push("unknown".to_string());
        let error = bad_profile.validate("0.1.19", &HashSet::new()).unwrap_err();
        assert!(
            error.to_string().contains("compatibility.profiles"),
            "{error}"
        );

        let mut bad_cap = manifest("com.example.clock");
        bad_cap.capabilities.push("event.emit:*".to_string());
        bad_cap.validate("0.1.19", &HashSet::new()).unwrap();
        bad_cap.capabilities.push(" mystery".to_string());
        let error = bad_cap.validate("0.1.19", &HashSet::new()).unwrap_err();
        assert!(
            error.to_string().contains("capabilities.requested"),
            "{error}"
        );
    }

    #[test]
    fn dependency_must_be_active_before_activation() {
        let mut registry = ModuleRegistry::new();
        let mut dependent = manifest("com.example.dependent");
        dependent.dependencies.push(ModuleDependency {
            id: "com.example.base".to_string(),
            version: ">=0.1.0".to_string(),
            optional: false,
            purpose: None,
        });
        registry
            .load(manifest("com.example.base"), "0.1.19")
            .unwrap();
        registry.load(dependent, "0.1.19").unwrap();

        let error = registry.activate("com.example.dependent").unwrap_err();
        assert!(error.to_string().contains("expected active"), "{error}");
        registry.activate("com.example.base").unwrap();
        registry.activate("com.example.dependent").unwrap();
    }

    #[test]
    fn command_conflict_is_rejected_but_replaces_is_allowed() {
        let mut registry = ModuleRegistry::new();
        let mut first = manifest("com.example.first");
        first
            .provides_commands
            .push(ProvidedCommand::new("notes.toggle"));
        let mut second = manifest("com.example.second");
        second
            .provides_commands
            .push(ProvidedCommand::new("notes.toggle"));

        registry.load(first, "0.1.19").unwrap();
        let error = registry.load(second.clone(), "0.1.19").unwrap_err();
        assert!(error.to_string().contains("conflicts"), "{error}");

        second.replaces.push("com.example.first".to_string());
        registry.load(second, "0.1.19").unwrap();
    }

    #[test]
    fn incompatible_profile_is_rejected() {
        let mut registry = ModuleRegistry::new();
        registry.set_profile(BuildProfile::Embedded);
        let mut narrow = manifest("com.example.light");
        narrow
            .compatibility_profiles
            .push(BuildProfile::Embedded.name().to_string());
        registry.load(narrow, "0.1.20").unwrap();

        let mut heavy = manifest("com.example.heavy");
        heavy
            .compatibility_profiles
            .push(BuildProfile::Full.name().to_string());
        let error = registry
            .load(heavy.clone(), "0.1.20")
            .expect_err("full-only module missing from embedded profile");
        assert!(error.to_string().contains("profile embedded"), "{error}");

        registry.set_profile(BuildProfile::Full);
        registry.load(heavy, "0.1.20").unwrap();
    }

    #[test]
    fn dependency_cycle_cannot_be_loaded_sequentially() {
        let mut registry = ModuleRegistry::new();
        let mut first = manifest("com.example.first");
        first.dependencies.push(ModuleDependency {
            id: "com.example.second".to_string(),
            version: ">=0.1.0".to_string(),
            optional: false,
            purpose: None,
        });
        let mut second = manifest("com.example.second");
        second.dependencies.push(ModuleDependency {
            id: "com.example.first".to_string(),
            version: ">=0.1.0".to_string(),
            optional: false,
            purpose: None,
        });
        let error = registry.load(first, "0.1.19").unwrap_err();
        assert!(error.to_string().contains("not loaded"), "{error}");
    }
}
