//! Phase 5: runtime profiles must be visible to Lua and enforced at module load.

use std::path::PathBuf;

use arang_core::BuildProfile;
use arang_lua::{Host, HostOptions};

fn runtime_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runtime")
}

fn host(profile: BuildProfile) -> Host {
    let mut options = HostOptions::new(runtime_dir());
    options.load_user_config = false;
    options.plugin_dir = None;
    options.log_path = None;
    options.profile = profile;
    Host::new(options).expect("runtime loads")
}

const MANIFEST: &str = r#"
function __profile_manifest(profiles)
  return {
    schema = "arang/module-manifest/v0",
    module = { id = "com.example.profile", name = "Profile", version = "1.0.0",
               kind = "plugin", entry = "init.lua", license = "MIT" },
    api = { contract = "lua-api-v0", min_host = "0.1.0", max_host = "<0.2.0", lua = "5.4" },
    compatibility = { profiles = profiles },
  }
end
"#;

#[test]
fn profile_and_budget_are_available_to_lua() {
    let mut lua_host = host(BuildProfile::Lightweight);
    assert_eq!(lua_host.profile(), BuildProfile::Lightweight);
    lua_host
        .eval(
            r#"
            assert(arang.editor.profile() == "lightweight")
            assert(arang.module.profile() == "lightweight")
            local budget = arang.editor.budget()
            assert(budget.max_buffers == 8, "buffer budget")
            assert(budget.history_limit == 500, "history budget")
            assert(budget.max_line_bytes == 262144, "advisory line budget")
            assert(budget.max_render_cols == 120, "advisory render budget")
            "#,
        )
        .expect("profile API");
    assert!(
        lua_host.load_errors().is_empty(),
        "{:?}",
        lua_host.load_errors()
    );
}

#[test]
fn full_profile_keeps_unlimited_budget() {
    let mut lua_host = host(BuildProfile::Full);
    lua_host
        .eval(
            r#"
            assert(arang.editor.profile() == "full")
            assert(arang.editor.budget().max_buffers > 1000000)
            "#,
        )
        .expect("full profile API");
}

#[test]
fn module_profile_compatibility_is_enforced() {
    let mut lua_host = host(BuildProfile::Lightweight);
    lua_host.eval(MANIFEST).expect("manifest helper");

    let error = lua_host
        .eval(r#"arang.module.load(__profile_manifest({"full"}))"#)
        .expect_err("full-only module is rejected");
    assert!(error.to_string().contains("profile lightweight"), "{error}");

    lua_host
        .eval(r#"arang.module.load(__profile_manifest({"lightweight"}))"#)
        .expect("compatible module loads");
    lua_host
        .eval(r#"assert(arang.module.state("com.example.profile") == "loaded")"#)
        .expect("module state");
}
