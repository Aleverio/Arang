//! Subscription lifecycle and dispatch behaviour of [`EventBus`].

use std::cell::Cell;

use arang_core::event::{
    Event, EventBus, EventFilter, EventOwner, SubscriptionId, SubscriptionState,
    EVENT_RECURSION_LIMIT,
};

fn cursor_event() -> Event {
    Event::CursorMoved { id: 7 }
}

fn delivered_ids(bus: &mut EventBus, event: &Event) -> Vec<SubscriptionId> {
    let mut ids = Vec::new();
    bus.dispatch(event, |subscription| ids.push(subscription.id))
        .expect("dispatch succeeds");
    ids
}

#[test]
fn matching_returns_only_active_subscriptions() {
    let mut bus = EventBus::new();
    let active = bus.subscribe(
        EventFilter::Any,
        EventOwner::Global,
        SubscriptionState::Active,
    );
    let suspended = bus.subscribe(
        EventFilter::Any,
        EventOwner::Global,
        SubscriptionState::Suspended,
    );
    let removed = bus.subscribe(
        EventFilter::Any,
        EventOwner::Global,
        SubscriptionState::Removed,
    );

    // subscribe stores the given state verbatim.
    assert_eq!(bus.get(active).unwrap().state, SubscriptionState::Active);
    assert_eq!(
        bus.get(suspended).unwrap().state,
        SubscriptionState::Suspended
    );
    assert_eq!(bus.get(removed).unwrap().state, SubscriptionState::Removed);

    // Only the Active subscription matches or receives the event.
    assert_eq!(bus.matching(&cursor_event()), vec![active]);
    assert_eq!(delivered_ids(&mut bus, &cursor_event()), vec![active]);

    // list() is ordered by id.
    let listed: Vec<SubscriptionId> = bus.list().iter().map(|sub| sub.id).collect();
    assert_eq!(listed, vec![active, suspended, removed]);
}

#[test]
fn suspend_and_resume_gate_delivery() {
    let mut bus = EventBus::new();
    let id = bus.subscribe(
        EventFilter::Any,
        EventOwner::Global,
        SubscriptionState::Active,
    );

    assert_eq!(delivered_ids(&mut bus, &cursor_event()), vec![id]);

    assert!(bus.suspend(id));
    assert_eq!(bus.get(id).unwrap().state, SubscriptionState::Suspended);
    assert!(bus.matching(&cursor_event()).is_empty());
    assert!(delivered_ids(&mut bus, &cursor_event()).is_empty());

    assert!(bus.resume(id));
    assert_eq!(bus.get(id).unwrap().state, SubscriptionState::Active);
    assert_eq!(delivered_ids(&mut bus, &cursor_event()), vec![id]);

    // Acting on a foreign id changes nothing.
    assert!(!bus.suspend(SubscriptionId(9_999)));
    assert!(!bus.resume(SubscriptionId(9_999)));
}

#[test]
fn unsubscribe_foreign_id_returns_false_and_keeps_others() {
    let mut bus = EventBus::new();
    let first = bus.subscribe(
        EventFilter::Any,
        EventOwner::Global,
        SubscriptionState::Active,
    );
    let second = bus.subscribe(
        EventFilter::Any,
        EventOwner::Global,
        SubscriptionState::Active,
    );

    assert!(!bus.unsubscribe(SubscriptionId(9_999)));
    assert_eq!(bus.list().len(), 2);

    assert!(bus.unsubscribe(first));
    assert!(bus.get(first).is_none());
    assert!(bus.get(second).is_some());
    assert_eq!(
        bus.list().iter().map(|sub| sub.id).collect::<Vec<_>>(),
        vec![second]
    );

    // Removing the same id twice is a no-op, not a panic or a shift of ids.
    assert!(!bus.unsubscribe(first));
    assert_eq!(bus.matching(&cursor_event()), vec![second]);
}

#[test]
fn clear_owner_removes_only_that_owner() {
    let mut bus = EventBus::new();
    let alpha = bus.subscribe(
        EventFilter::Any,
        EventOwner::module("alpha"),
        SubscriptionState::Active,
    );
    let alpha_removed = bus.subscribe(
        EventFilter::Any,
        EventOwner::module("alpha"),
        SubscriptionState::Removed,
    );
    let beta = bus.subscribe(
        EventFilter::Any,
        EventOwner::module("beta"),
        SubscriptionState::Suspended,
    );
    let global = bus.subscribe(
        EventFilter::Any,
        EventOwner::Global,
        SubscriptionState::Active,
    );
    let buffer = bus.subscribe(
        EventFilter::Any,
        EventOwner::Buffer(3),
        SubscriptionState::Active,
    );

    assert_eq!(bus.clear_owner(&EventOwner::module("alpha")), 2);
    assert!(bus.get(alpha).is_none());
    assert!(bus.get(alpha_removed).is_none());
    assert_eq!(bus.list().len(), 3);

    // Nothing left for that owner, and other owners are untouched.
    assert_eq!(bus.clear_owner(&EventOwner::module("alpha")), 0);
    assert!(bus.get(beta).is_some());
    assert!(bus.get(buffer).is_some());

    assert_eq!(bus.clear_owner(&EventOwner::Global), 1);
    assert!(bus.get(global).is_none());
    assert_eq!(bus.list().len(), 2);
}

#[test]
fn filters_follow_matches() {
    let mut bus = EventBus::new();
    let any = bus.subscribe(
        EventFilter::Any,
        EventOwner::Global,
        SubscriptionState::Active,
    );
    let by_name = bus.subscribe(
        EventFilter::Name("buffer:change".to_string()),
        EventOwner::Global,
        SubscriptionState::Active,
    );
    let by_prefix = bus.subscribe(
        EventFilter::CustomPrefix("plugin.x".to_string()),
        EventOwner::Global,
        SubscriptionState::Active,
    );

    let changed = Event::BufferChanged { id: 1, version: 2 };
    assert_eq!(bus.matching(&changed), vec![any, by_name]);

    let custom = Event::custom("plugin.x.lint", Vec::new()).unwrap();
    assert_eq!(bus.matching(&custom), vec![any, by_prefix]);

    let other_custom = Event::custom("plugin.y.tick", Vec::new()).unwrap();
    assert_eq!(bus.matching(&other_custom), vec![any]);

    // Filter replacement takes effect for the next match.
    assert!(bus.set_filter(by_name, EventFilter::Name("cursor:move".to_string())));
    assert_eq!(bus.matching(&changed), vec![any]);
    assert_eq!(bus.matching(&cursor_event()), vec![any, by_name]);
}

fn nested_dispatch(event: &Event, depth: u32, deepest: &Cell<u32>) -> arang_core::Result<()> {
    let mut bus = EventBus::new();
    bus.subscribe(
        EventFilter::Any,
        EventOwner::Global,
        SubscriptionState::Active,
    );
    let mut nested = None;
    let result = bus.dispatch(event, |_| {
        deepest.set(deepest.get().max(depth));
        nested = Some(nested_dispatch(event, depth + 1, deepest));
    });
    result?;
    nested.expect("deliver runs for the matching subscription")
}

#[test]
fn recursive_dispatch_stops_at_recursion_limit() {
    let deepest = Cell::new(0);
    let error = nested_dispatch(&cursor_event(), 1, &deepest)
        .expect_err("nested dispatch must hit the recursion limit");
    assert_eq!(error.to_string(), "event recursion limit");
    assert_eq!(deepest.get(), EVENT_RECURSION_LIMIT);

    // The depth counter is restored on unwind: dispatching still works.
    let mut bus = EventBus::new();
    bus.subscribe(
        EventFilter::Any,
        EventOwner::Global,
        SubscriptionState::Active,
    );
    let mut delivered = 0;
    bus.dispatch(&cursor_event(), |_| delivered += 1)
        .expect("dispatch after the recursion error");
    assert_eq!(delivered, 1);
}
