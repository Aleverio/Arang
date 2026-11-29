//! State shared between the Rust host and the Lua API closures.

use std::cell::{Cell, RefCell};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use arang_core::pal::{StdClock, StdFs};
use arang_core::{CommandRegistry, Editor, EventBus, Keymaps, ModuleRegistry};

pub struct Shared {
    pub editor: Rc<RefCell<Editor>>,
    /// Typed-event subscription metadata owned by the core. Lua handlers stay
    /// in `__arang.typed_hooks`; this bus is the single source of truth for
    /// matching, lifecycle state, and ownership.
    pub event_bus: Rc<RefCell<EventBus>>,
    /// Command metadata owned by the core. Lua functions stay in
    /// `__arang.commands`; this registry is authoritative for discovery,
    /// duplicate ids, argument validation, and capability authorization.
    pub command_registry: Rc<RefCell<CommandRegistry>>,
    /// Manifest-backed module metadata and lifecycle state (Phase 4). Lua
    /// callbacks stay in the host; this registry is authoritative for state.
    pub module_registry: Rc<RefCell<ModuleRegistry>>,
    pub keymaps: Rc<RefCell<Keymaps>>,
    /// Last known terminal size, updated by the frontend.
    pub size: Cell<(u16, u16)>,
    pub log_path: RefCell<Option<PathBuf>>,
    pub config_dir: Option<PathBuf>,
    pub config_file: Option<PathBuf>,
    pub runtime_dir: PathBuf,
}

impl Shared {
    pub fn new(
        runtime_dir: PathBuf,
        config_dir: Option<PathBuf>,
        config_file: Option<PathBuf>,
        log_path: Option<PathBuf>,
    ) -> Rc<Self> {
        Rc::new(Self {
            editor: Rc::new(RefCell::new(Editor::with(
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
                Box::new(StdFs),
                Box::new(StdClock::default()),
            ))),
            keymaps: Rc::new(RefCell::new(Keymaps::new())),
            event_bus: Rc::new(RefCell::new(EventBus::new())),
            command_registry: Rc::new(RefCell::new(CommandRegistry::new())),
            module_registry: Rc::new(RefCell::new(ModuleRegistry::new())),
            size: Cell::new((80, 24)),
            log_path: RefCell::new(log_path),
            config_dir,
            config_file,
            runtime_dir,
        })
    }

    pub fn log(&self, level: &str, message: &str) {
        let Some(path) = self.log_path.borrow().clone() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs())
                .unwrap_or(0);
            let _ = writeln!(file, "[{stamp}] {level}: {message}");
        }
    }
}
