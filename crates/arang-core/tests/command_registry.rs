//! Command registry + scoped filesystem capability contract (P2B).

use arang_core::command::{
    ArgSchema, ArgSpec, ArgType, Capability, CapabilityRequirement, CapabilitySet,
    CommandDescriptor, CommandRegistry, COMMAND_SOURCE_CORE, COMMAND_SOURCE_LUA,
};
use arang_core::{Error, Value};

fn descriptor(id: &str, source: &str) -> CommandDescriptor {
    CommandDescriptor::new(id, id, source).expect("namespaced id")
}

#[test]
fn register_list_and_get() {
    let mut registry = CommandRegistry::new();
    registry
        .register(descriptor("arang.buffer.save", COMMAND_SOURCE_CORE))
        .unwrap();
    registry
        .register(descriptor("arang.buffer.open", COMMAND_SOURCE_CORE))
        .unwrap();

    assert_eq!(
        registry.get("arang.buffer.save").unwrap().id,
        "arang.buffer.save"
    );
    assert!(registry.get("arang.buffer.close").is_none());

    let ids: Vec<String> = registry.list().into_iter().map(|d| d.id).collect();
    assert_eq!(ids, vec!["arang.buffer.open", "arang.buffer.save"]);

    assert!(registry.remove("arang.buffer.open"));
    assert!(!registry.remove("arang.buffer.open"));
    assert_eq!(registry.list().len(), 1);
}

#[test]
fn duplicate_registration_is_rejected() {
    let mut registry = CommandRegistry::new();
    registry
        .register(descriptor("arquivo.write", "plugin.arquivo"))
        .unwrap();

    let err = registry
        .register(descriptor("arquivo.write", "plugin.arquivo"))
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "got {err:?}");
    assert_eq!(registry.list().len(), 1);
}

#[test]
fn un_namespaced_ids_need_synthetic_registration() {
    let mut registry = CommandRegistry::new();

    let err = registry
        .register(CommandDescriptor::synthetic("save", COMMAND_SOURCE_LUA))
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "got {err:?}");

    registry
        .register_synthetic(CommandDescriptor::synthetic("save", COMMAND_SOURCE_LUA))
        .unwrap();
    registry
        .register_synthetic(CommandDescriptor::synthetic("__fn_3", "__keymap"))
        .unwrap();
    registry
        .register_synthetic(CommandDescriptor::synthetic(
            "editor.save",
            COMMAND_SOURCE_LUA,
        ))
        .unwrap();

    assert_eq!(registry.get("save").unwrap().id, "save");
    assert!(registry.get("__fn_3").is_some());
    assert_eq!(registry.list().len(), 3);
}

#[test]
fn community_owner_cannot_take_over_arang_namespace() {
    let mut registry = CommandRegistry::new();
    registry
        .register(descriptor("arang.buffer.save", COMMAND_SOURCE_CORE))
        .unwrap();

    // Existing core id: no shadowing.
    let err = registry
        .register(descriptor("arang.buffer.save", "plugin.foo"))
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "got {err:?}");

    // New arang.* id: reserved even when free.
    let err = registry
        .register(descriptor("arang.buffer.reload", "plugin.foo"))
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "got {err:?}");

    // Same reservation through the synthetic path.
    let err = registry
        .register_synthetic(CommandDescriptor::synthetic("arang.save", "plugin.foo"))
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "got {err:?}");

    assert_eq!(registry.list().len(), 1);
}

#[test]
fn validate_args_checks_required_count_and_types() {
    let mut registry = CommandRegistry::new();
    let mut command = descriptor("plugin.arquivo.open", "plugin.arquivo");
    command.args_schema = ArgSchema::new()
        .with(ArgSpec::new("path", ArgType::Str))
        .with(ArgSpec::new("line", ArgType::Int).optional());
    registry.register(command).unwrap();

    registry
        .validate_args("plugin.arquivo.open", &[Value::from("/tmp/a.txt")])
        .unwrap();
    registry
        .validate_args(
            "plugin.arquivo.open",
            &[Value::from("/tmp/a.txt"), Value::from(42i64)],
        )
        .unwrap();

    // Missing required argument.
    let err = registry
        .validate_args("plugin.arquivo.open", &[])
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "got {err:?}");

    // Wrong type for the required argument.
    let err = registry
        .validate_args("plugin.arquivo.open", &[Value::from(7i64)])
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "got {err:?}");

    // Wrong type for the optional argument.
    let err = registry
        .validate_args(
            "plugin.arquivo.open",
            &[Value::from("/tmp/a.txt"), Value::from(true)],
        )
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "got {err:?}");

    // More arguments than the schema declares.
    let err = registry
        .validate_args(
            "plugin.arquivo.open",
            &[
                Value::from("/tmp/a.txt"),
                Value::from(1i64),
                Value::from("extra"),
            ],
        )
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "got {err:?}");

    // Unknown id.
    let err = registry.validate_args("plugin.nope.open", &[]).unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "got {err:?}");
}

#[test]
fn authorize_uses_grants_and_reports_unknown_ids() {
    let mut registry = CommandRegistry::new();
    let mut command = descriptor("plugin.arquivo.write", "plugin.arquivo");
    command.capability = CapabilityRequirement::All(vec![Capability::FsWrite]);
    registry.register(command).unwrap();

    let mut grants = CapabilitySet::new();
    assert!(grants.grant(Capability::FsWrite));

    registry
        .authorize("plugin.arquivo.write", "plugin.arquivo", &grants)
        .unwrap();
    // Trusted owners bypass explicit grants.
    registry
        .authorize(
            "plugin.arquivo.write",
            COMMAND_SOURCE_CORE,
            &CapabilitySet::new(),
        )
        .unwrap();

    let err = registry
        .authorize(
            "plugin.arquivo.write",
            "plugin.arquivo",
            &CapabilitySet::new(),
        )
        .unwrap_err();
    assert!(matches!(err, Error::Invalid(_)), "got {err:?}");

    let err = registry
        .authorize("plugin.ghost.run", "plugin.ghost", &grants)
        .unwrap_err();
    assert!(matches!(err, Error::NotFound(_)), "got {err:?}");
}

#[test]
fn scoped_capabilities_roundtrip_and_reject_empty_scope() {
    let cases = [
        (
            Capability::FsReadScope("~/proyek".into()),
            "fs.read:~/proyek",
        ),
        (Capability::FsWriteScope("/tmp".into()), "fs.write:/tmp"),
        (
            Capability::FsListScope("plugin.catatan".into()),
            "fs.list:plugin.catatan",
        ),
    ];
    for (cap, name) in &cases {
        assert_eq!(cap.name(), *name);
        assert_eq!(&Capability::parse(name).unwrap(), cap);
    }
    for name in ["fs.read:", "fs.write:", "fs.list:"] {
        let err = Capability::parse(name).unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{name}: got {err:?}");
    }

    // Unscoped names keep parsing to the old variants.
    assert_eq!(Capability::parse("fs.read").unwrap(), Capability::FsRead);
    assert_eq!(Capability::parse("fs.write").unwrap(), Capability::FsWrite);
    assert_eq!(Capability::parse("fs.list").unwrap(), Capability::FsList);
}
