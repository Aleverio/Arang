//! P2C1: typed-event bridge tests.
//!
//! `arang.on_typed` must register metadata in the core `EventBus`, and Lua
//! handlers must be dispatched only to core-matching, active subscriptions.

use std::path::PathBuf;

use arang_core::Event;
use arang_lua::{Host, HostOptions};

fn runtime_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../runtime")
}

fn host() -> Host {
    let mut options = HostOptions::new(runtime_dir());
    options.load_user_config = false;
    options.plugin_dir = None;
    options.log_path = None;
    Host::new(options).expect("runtime loads")
}

#[test]
fn typed_subscription_is_recorded_in_core_bus() {
    let mut host = host();
    host.eval(
        r#"
        seen = 0
        typed_id = arang.on_typed("buffer:change", function(ev)
          assert(ev.name == "buffer:change")
          seen = seen + 1
        end)
        assert(arang.bus.list()[1].event == "buffer:change")
        assert(arang.bus.list()[1].state == "active")
        assert(arang.bus.list()[1].lua_id == typed_id)
        "#,
    )
    .expect("register typed hook");
    assert_eq!(host.typed_subscription_count(), 1);

    host.emit_event(&Event::BufferChanged { id: 1, version: 1 })
        .expect("emit typed");
    host.eval("assert(seen == 1, 'typed handler called once')")
        .expect("delivery assertions");

    host.eval("arang.off_typed(typed_id)").expect("off_typed");
    assert_eq!(host.typed_subscription_count(), 0);
    host.emit_event(&Event::BufferChanged { id: 2, version: 2 })
        .expect("emit after off");
    host.eval("assert(seen == 1, 'off_typed removed delivery')")
        .expect("no delivery after off");
}

#[test]
fn suspended_core_subscription_stops_delivery() {
    let mut host = host();
    host.eval(
        r#"
        seen = 0
        typed_id = arang.on_typed("buffer:change", function() seen = seen + 1 end)
        assert(arang.bus.suspend(typed_id) == true)
        assert(arang.bus.list()[1].state == "suspended")
        "#,
    )
    .expect("register and suspend");

    host.emit_event(&Event::BufferChanged { id: 1, version: 1 })
        .expect("emit while suspended");
    host.eval("assert(seen == 0, 'suspended subscription not delivered')")
        .expect("suspended assertions");

    host.eval(
        r#"
        assert(arang.bus.resume(typed_id) == true)
        assert(arang.bus.list()[1].state == "active")
        "#,
    )
    .expect("resume");
    host.emit_event(&Event::BufferChanged { id: 2, version: 2 })
        .expect("emit after resume");
    host.eval("assert(seen == 1, 'resumed subscription delivered')")
        .expect("resumed assertions");
}

#[test]
fn unsubscribe_all_clears_core_subscriptions_for_owner() {
    let mut host = host();
    host.eval(
        r#"
        seen = 0
        arang.on_typed("x.event", function() seen = seen + 1 end, { owner = "plugin.bridge" })
        arang.on_typed("y.event", function() seen = seen + 100 end, { owner = "plugin.other" })
        "#,
    )
    .expect("register owned hooks");
    assert_eq!(host.typed_subscription_count(), 2);

    let removed = host
        .unsubscribe_all("plugin.bridge")
        .expect("unsubscribe owner");
    assert_eq!(removed, 1, "only the owned typed subscription is removed");
    assert_eq!(host.typed_subscription_count(), 1);

    host.emit_event(&Event::custom("x.event", Vec::new()).unwrap())
        .expect("emit cleared event");
    host.emit_event(&Event::custom("y.event", Vec::new()).unwrap())
        .expect("emit surviving event");
    host.eval(
        r#"
        assert(seen == 100, 'only the surviving owner still receives events')
        "#,
    )
    .expect("owned cleanup assertions");
}
