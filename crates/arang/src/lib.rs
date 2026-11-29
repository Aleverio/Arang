//! The `ar` binary: CLI, embedded runtime extraction, and the TUI entry point.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Context, Result};
use arang_core::{BuildProfile, PROFILE_ENV};
use arang_lua::{Host, HostOptions};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/runtime_files.rs"));
}

mod update;

const HELP: &str = r#"ar — a terminal editor with a Lua heart

USAGE:
    ar [OPTIONS] [FILES...]
    arg [OPTIONS] [FILES...]
    arang [OPTIONS] [FILES...]

OPTIONS:
    -c, --cmd <LUA>        Run a Lua snippet after config, before files
        --runtime <DIR>    Use this runtime directory instead of the embedded one
        --config <FILE>    Use this init file instead of the default one
        --no-config        Do not load the user config
        --project-config   Also load ./.arang/init.lua
        --no-plugins       Do not auto-load <config>/plugins/*.lua
        --no-log           Disable the log file
        --log <FILE>       Write logs to this file
        --profile <NAME>   full|minimal|lightweight|embedded|development (ARANG_PROFILE)
        --check            Load runtime and config, report errors, then exit
        --headless         Load everything without starting the TUI
        --init             Create a starter user config and exit
        --dump-runtime [DIR]  Write the embedded runtime to DIR and exit
        --update           Check and install the latest release from GitHub
        --check-update     Check for updates without installing
    -h, --help             Print this help
    -v, --version          Print the version

FILES may be preceded by +LINE to jump to a line in the first file.
"#;

#[derive(Default)]
struct Args {
    runtime: Option<PathBuf>,
    config: Option<PathBuf>,
    no_config: bool,
    project_config: bool,
    no_plugins: bool,
    no_log: bool,
    log: Option<PathBuf>,
    profile: Option<BuildProfile>,
    commands: Vec<String>,
    files: Vec<PathBuf>,
    line: Option<usize>,
    check: bool,
    headless: bool,
    init: bool,
    dump_runtime: Option<PathBuf>,
    update: bool,
    check_update: bool,
    help: bool,
    version: bool,
}

pub fn entry() -> ! {
    let code = match run(env::args().skip(1)) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("ar: {error:#}");
            1
        }
    };
    std::process::exit(code);
}

fn run(args: impl Iterator<Item = String>) -> Result<i32> {
    let args = parse(args)?;

    if args.help {
        print!("{HELP}");
        return Ok(0);
    }
    if args.version {
        println!("arang {}", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }

    if args.check_update {
        return update::check_command();
    }
    if args.update {
        return update::update_command();
    }

    let cache = cache_home()
        .map(|dir| dir.join("arang"))
        .unwrap_or_else(|| env::temp_dir().join("arang"));

    if let Some(directory) = &args.dump_runtime {
        write_runtime(directory)?;
        println!("wrote runtime to {}", directory.display());
        return Ok(0);
    }

    if args.init {
        let path = write_starter_config()?;
        println!("{}", path.display());
        return Ok(0);
    }

    let runtime_dir = match args.runtime.clone() {
        Some(directory) => {
            if !directory.join("init.lua").exists() {
                bail!("runtime at {} has no init.lua", directory.display());
            }
            directory
        }
        None => extract_runtime(&cache)?,
    };

    let config_dir = args
        .config
        .as_ref()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .or_else(config_home_dir);
    let plugin_dir = if args.no_plugins {
        None
    } else {
        config_dir
            .as_ref()
            .map(|dir| dir.join("plugins"))
            .filter(|dir| dir.is_dir())
    };
    let log_path = if args.no_log {
        None
    } else {
        args.log.clone().or_else(|| Some(cache.join("arang.log")))
    };

    let env_profile = env::var(PROFILE_ENV).ok();
    let profile = match args.profile {
        Some(profile) => profile,
        None => BuildProfile::resolve(env_profile.as_deref())?,
    };

    let mut options = HostOptions::new(runtime_dir);
    options.profile = profile;
    options.config_dir = config_dir;
    options.config_file = if args.no_config {
        None
    } else {
        args.config.clone()
    };
    options.load_user_config = !args.no_config;
    options.project_config = args.project_config && !args.no_config;
    options.plugin_dir = plugin_dir;
    options.log_path = log_path;
    options.commands = args.commands.clone();
    options.files = args.files.clone();

    let host = Host::new(options)?;

    if let Some(line) = args.line {
        host.editor()
            .borrow_mut()
            .set_cursor_line_col(None, line.saturating_sub(1), 0)?;
    }

    if args.check {
        let errors = host.load_errors().to_vec();
        if errors.is_empty() {
            println!(
                "arang: ok — runtime {} — {} config file(s) — profile {}",
                host.runtime_dir().display(),
                host.config_files().len(),
                host.profile().name()
            );
            return Ok(0);
        }
        for error in &errors {
            eprintln!("arang: {error}");
        }
        return Ok(1);
    }

    if args.headless {
        for error in host.load_errors() {
            eprintln!("arang: {error}");
        }
        let code = host.exit_code();
        return Ok(if host.load_errors().is_empty() {
            code
        } else {
            1
        });
    }

    arang_tui::run(host)
}

fn parse(args: impl Iterator<Item = String>) -> Result<Args> {
    let mut parsed = Args::default();
    let mut iter = args.peekable();

    while let Some(arg) = iter.next() {
        if arg == "--" {
            parsed.files.extend(iter.by_ref().map(PathBuf::from));
            break;
        } else if arg == "-h" || arg == "--help" {
            parsed.help = true;
        } else if arg == "-v" || arg == "--version" {
            parsed.version = true;
        } else if arg == "-c" || arg == "--cmd" {
            parsed.commands.push(
                iter.next()
                    .ok_or_else(|| anyhow!("{arg} needs a Lua snippet"))?,
            );
        } else if let Some(value) = arg.strip_prefix("--cmd=") {
            parsed.commands.push(value.to_string());
        } else if arg.starts_with("-c") && arg.len() > 2 {
            parsed.commands.push(arg[2..].to_string());
        } else if arg == "--runtime" {
            parsed.runtime = Some(PathBuf::from(
                iter.next()
                    .ok_or_else(|| anyhow!("--runtime needs a directory"))?,
            ));
        } else if let Some(value) = arg.strip_prefix("--runtime=") {
            parsed.runtime = Some(PathBuf::from(value));
        } else if arg == "--config" {
            parsed.config = Some(PathBuf::from(
                iter.next()
                    .ok_or_else(|| anyhow!("--config needs a file"))?,
            ));
        } else if let Some(value) = arg.strip_prefix("--config=") {
            parsed.config = Some(PathBuf::from(value));
        } else if arg == "--log" {
            parsed.log = Some(PathBuf::from(
                iter.next().ok_or_else(|| anyhow!("--log needs a file"))?,
            ));
        } else if let Some(value) = arg.strip_prefix("--log=") {
            parsed.log = Some(PathBuf::from(value));
        } else if arg == "--profile" {
            let value = iter
                .next()
                .ok_or_else(|| anyhow!("--profile needs a profile name"))?;
            parsed.profile = Some(BuildProfile::parse(&value)?);
        } else if let Some(value) = arg.strip_prefix("--profile=") {
            parsed.profile = Some(BuildProfile::parse(value)?);
        } else if arg == "--dump-runtime" {
            parsed.dump_runtime = Some(match iter.peek() {
                Some(next) if !next.starts_with('-') => PathBuf::from(iter.next().unwrap()),
                _ => PathBuf::from("arang-runtime"),
            });
        } else if let Some(value) = arg.strip_prefix("--dump-runtime=") {
            parsed.dump_runtime = Some(PathBuf::from(value));
        } else if arg == "--no-config" {
            parsed.no_config = true;
        } else if arg == "--project-config" {
            parsed.project_config = true;
        } else if arg == "--no-plugins" {
            parsed.no_plugins = true;
        } else if arg == "--no-log" {
            parsed.no_log = true;
        } else if arg == "--check" {
            parsed.check = true;
        } else if arg == "--headless" {
            parsed.headless = true;
        } else if arg == "--init" {
            parsed.init = true;
        } else if arg == "--update" || arg == "update" {
            parsed.update = true;
        } else if arg == "--check-update" {
            parsed.check_update = true;
        } else if let Some(value) = arg.strip_prefix('+') {
            let line = value
                .parse::<usize>()
                .with_context(|| format!("bad line number: {arg}"))?;
            parsed.line = Some(line.max(1));
        } else if arg.starts_with('-') && arg != "-" {
            bail!("unknown option: {arg} (try --help)");
        } else {
            parsed.files.push(PathBuf::from(arg));
        }
    }

    Ok(parsed)
}

// ------------------------------------------------------------------ runtime

fn runtime_hash() -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (name, bytes) in embedded::FILES {
        for byte in name.as_bytes().iter().chain(bytes.iter()) {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn extract_runtime(cache: &Path) -> Result<PathBuf> {
    if embedded::FILES.is_empty() {
        bail!("this build has no embedded runtime");
    }
    let hash = runtime_hash();
    let target = cache.join("runtime").join(format!("{hash:016x}"));
    if target.join(".complete").exists() && target.join("init.lua").exists() {
        return Ok(target);
    }

    match write_runtime(&target) {
        Ok(()) => Ok(target),
        Err(_) => {
            let fallback = env::temp_dir().join(format!("arang-runtime-{hash:016x}"));
            if fallback.join(".complete").exists() && fallback.join("init.lua").exists() {
                return Ok(fallback);
            }
            write_runtime(&fallback)?;
            Ok(fallback)
        }
    }
}

fn write_runtime(directory: &Path) -> Result<()> {
    if embedded::FILES.is_empty() {
        bail!("this build has no embedded runtime");
    }
    fs::create_dir_all(directory)
        .with_context(|| format!("cannot create {}", directory.display()))?;
    for (name, bytes) in embedded::FILES {
        let path = directory.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))?;
    }
    fs::write(directory.join(".complete"), b"arang")?;
    Ok(())
}

// ------------------------------------------------------------------- config

fn config_home_dir() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir).join("arang"));
    }
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(|home| PathBuf::from(home).join(".config").join("arang"))
}

fn cache_home() -> Option<PathBuf> {
    if let Some(dir) = env::var_os("XDG_CACHE_HOME").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(|home| PathBuf::from(home).join(".cache"))
}

fn write_starter_config() -> Result<PathBuf> {
    let directory = config_home_dir()
        .ok_or_else(|| anyhow!("cannot determine the config directory (set HOME)"))?;
    fs::create_dir_all(&directory)?;
    let path = directory.join("init.lua");
    if path.exists() {
        return Ok(path);
    }
    fs::write(&path, STARTER_CONFIG)?;
    Ok(path)
}

const STARTER_CONFIG: &str = r##"-- ~/.config/arang/init.lua
-- Loaded after Arang's default runtime. Everything here is optional.

-- Change a default
-- arang.editor.option("tab_width", 2)
-- arang.editor.option("relative_numbers", true)

-- Add a command
-- arang.cmd.register("hello", function()
--   arang.editor.message("hello from Lua", "info")
-- end)
-- arang.key.bind("normal", "Space h", "hello")

-- Replace the statusline (return a string or a list of segments)
-- arang.ui.statusline(function(ctx)
--   return ctx.name .. "  " .. ctx.line .. ":" .. ctx.col
-- end)

-- Add your own filetype highlighter
-- require("arang.syntax").add_rule("mylang", "TODO", { fg = "#ff0000", bold = true })
"##;
