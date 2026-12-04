#![no_std]

//! Canonical event-versioning convention for on-chain events (issue #1057).
//!
//! `version-interface` standardizes how a *contract* reports its own
//! deployed semantic version. This crate is its event-level counterpart: it
//! standardizes how an individual **event schema** signals its version to
//! off-chain consumers (indexers, the backend event pipeline, analytics),
//! independent of the contract's own version.
//!
//! # The convention
//!
//! Every `#[contractevent]` struct that is part of a contract's public event
//! surface:
//!
//! 1. Declares a `#[topic] pub version: u32` field as its **first** field
//!    (i.e. the first topic after the event-name topic the `#[contractevent]`
//!    macro derives automatically from the struct name).
//! 2. Implements [`VersionedEvent`] for that version number, most easily via
//!    the [`versioned_event!`] macro.
//! 3. Sets `version: <Type>::EVENT_VERSION` in the publish helper that
//!    constructs and publishes the event — never a literal, so the topic and
//!    the declared constant can't drift apart.
//!
//! Putting the version on the topic list (rather than only in the data
//! payload) means consumers can detect and route schema changes — including
//! discarding an event version they don't understand yet — without first
//! decoding the data payload, and can subscribe to a specific
//! `(event_name, version)` pair using the same topic-filtering RPC calls
//! they already use to filter by event name.
//!
//! # When to bump `EVENT_VERSION`
//!
//! Bump the version when a change to the event is not transparently
//! decodable by an existing consumer: a field is added, removed, reordered,
//! renamed, or its type or unit changes (e.g. a timestamp switching from
//! seconds to milliseconds). Do **not** bump it for changes that don't
//! affect the emitted schema, such as renaming a local variable or Rust-side
//! doc comments.
//!
//! When a schema does change, prefer keeping the old struct (and its
//! `EVENT_VERSION`) around under a `V1`-suffixed name and introducing a new
//! struct at the bumped version, rather than mutating the existing struct in
//! place — this lets consumers that still expect the old shape keep working
//! against historical events while new events carry the new shape.
//!
//! # Example
//!
//! ```ignore
//! use event_versioning::versioned_event;
//! use soroban_sdk::{contractevent, Address, Env};
//!
//! #[contractevent]
//! #[derive(Clone, Debug, Eq, PartialEq)]
//! pub struct WidgetCreatedEvent {
//!     #[topic]
//!     pub version: u32,
//!     #[topic]
//!     pub owner: Address,
//!     pub amount: i128,
//! }
//!
//! versioned_event!(WidgetCreatedEvent, 1);
//!
//! pub fn publish_widget_created(env: &Env, owner: Address, amount: i128) {
//!     WidgetCreatedEvent {
//!         version: WidgetCreatedEvent::EVENT_VERSION,
//!         owner,
//!         amount,
//!     }
//!     .publish(env);
//! }
//! ```

/// Implemented by every `#[contractevent]` struct that follows the canonical
/// versioning convention described at the crate root.
pub trait VersionedEvent {
    /// The schema version this event type currently publishes at. Starts at
    /// `1` and is bumped whenever the emitted topics or data payload change
    /// in a way an existing consumer can't decode transparently.
    const EVENT_VERSION: u32;
}

/// Implements [`VersionedEvent`] for `$ty` at schema version `$version`.
///
/// ```ignore
/// versioned_event!(WidgetCreatedEvent, 1);
/// ```
#[macro_export]
macro_rules! versioned_event {
    ($ty:ty, $version:expr) => {
        impl $crate::VersionedEvent for $ty {
            const EVENT_VERSION: u32 = $version;
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── Helpers ───────────────────────────────────────────────────────────────
    //
    // The test suite uses plain Rust structs with a `version: u32` field that
    // mirrors the `#[topic] pub version: u32` field every real contract event
    // carries.  We don't pull in `soroban-sdk` here because the crate itself
    // is `#![no_std]` and the versioning logic is pure Rust — the SDK is only
    // needed in the contracts that *publish* events.

    #[derive(Debug, Eq, PartialEq)]
    struct MockEvent {
        version: u32,
    }
    versioned_event!(MockEvent, 1);

    // A second event type at version 1, used for the "each type tracks its own
    // constant" assertions.
    #[derive(Debug, Eq, PartialEq)]
    struct AnotherEvent {
        version: u32,
    }
    versioned_event!(AnotherEvent, 1);

    // A pair of event types that model a schema-breaking change: the original
    // shape is kept under a `V1`-suffixed name, and the new shape is declared
    // at the bumped version.  This is the pattern mandated by the crate docs
    // ("prefer keeping the old struct … under a `V1`-suffixed name").
    #[derive(Debug, Eq, PartialEq)]
    struct WidgetCreatedEventV1 {
        version: u32,
        amount: i128,
    }
    versioned_event!(WidgetCreatedEventV1, 1);

    #[derive(Debug, Eq, PartialEq)]
    struct WidgetCreatedEvent {
        version: u32,
        amount: i128,
        label: u32, // new field — schema-breaking → version bump
    }
    versioned_event!(WidgetCreatedEvent, 2);

    // A helper that constructs an event whose `version` field is set from the
    // associated constant.  If the constant and the field ever drift the
    // arithmetic tests below fail.
    fn make_mock(version_override: u32) -> MockEvent {
        MockEvent {
            version: version_override,
        }
    }

    // ── 1. Every event type carries a version ─────────────────────────────────

    #[test]
    fn event_version_constant_is_reachable() {
        assert_eq!(MockEvent::EVENT_VERSION, 1);
    }

    #[test]
    fn version_field_matches_declared_constant() {
        let event = make_mock(MockEvent::EVENT_VERSION);
        assert_eq!(event.version, MockEvent::EVENT_VERSION);
        assert_eq!(event.version, 1);
    }

    #[test]
    fn another_event_carries_its_own_version() {
        // Two independent types at the same version must each be reachable
        // through their own constant — they should not share state.
        assert_eq!(AnotherEvent::EVENT_VERSION, 1);
        let event = AnotherEvent {
            version: AnotherEvent::EVENT_VERSION,
        };
        assert_eq!(event.version, 1);
    }

    // ── 2. Versions increase monotonically across event generations ───────────

    #[test]
    fn bumped_event_version_is_strictly_greater_than_original() {
        // The V1 shape stays at version 1; the new shape starts at version 2.
        // Use const assertions so the compiler verifies the relationship at
        // compile time and clippy doesn't flag them as always-true runtime checks.
        const _: () = assert!(
            WidgetCreatedEvent::EVENT_VERSION > WidgetCreatedEventV1::EVENT_VERSION,
            "each schema generation must carry a strictly higher EVENT_VERSION than its predecessor"
        );
        assert_eq!(WidgetCreatedEventV1::EVENT_VERSION, 1);
        assert_eq!(WidgetCreatedEvent::EVENT_VERSION, 2);
    }

    #[test]
    fn version_sequence_is_contiguous() {
        // Versions must not skip integers (1 → 3 without a 2 is a gap that
        // breaks range-based filtering on the indexer).
        let v1 = WidgetCreatedEventV1::EVENT_VERSION;
        let v2 = WidgetCreatedEvent::EVENT_VERSION;
        assert_eq!(
            v2,
            v1 + 1,
            "consecutive schema versions must differ by exactly 1; \
             got v{v1} then v{v2}"
        );
    }

    // ── 3. Decoding an unknown future version fails loudly ────────────────────
    //
    // The convention: a consumer that knows only up to version N must reject
    // an event at version N+1 rather than silently decode it into the wrong
    // shape.  We model the consumer as a decode function that returns
    // `Err(unknown_version)` for anything above its highest supported version.

    /// Simulates an indexer that can decode up to `MAX_KNOWN_VERSION` of some
    /// event.  Returns `Ok(payload)` for a supported version and
    /// `Err(actual_version)` for an unsupported future version.
    fn decode_widget_event(version: u32, amount: i128) -> Result<i128, u32> {
        const MAX_KNOWN_VERSION: u32 = WidgetCreatedEventV1::EVENT_VERSION; // 1
        if version > MAX_KNOWN_VERSION {
            return Err(version);
        }
        // For the known version the payload is just `amount`.
        Ok(amount)
    }

    #[test]
    fn decoding_known_version_succeeds() {
        let result = decode_widget_event(WidgetCreatedEventV1::EVENT_VERSION, 42);
        assert_eq!(result, Ok(42));
    }

    #[test]
    fn decoding_unknown_future_version_returns_explicit_error() {
        let future_version = WidgetCreatedEvent::EVENT_VERSION; // 2
        let result = decode_widget_event(future_version, 99);
        assert!(
            result.is_err(),
            "a consumer that knows only v1 must not silently decode a v2 event"
        );
        assert_eq!(
            result.unwrap_err(),
            future_version,
            "the error must carry the actual version so the consumer can log it"
        );
    }

    #[test]
    fn decoding_far_future_version_also_fails_loudly() {
        // A large jump (e.g. v99) must still produce an explicit error, not
        // undefined behaviour.
        let result = decode_widget_event(99, 0);
        assert_eq!(result.unwrap_err(), 99);
    }

    // ── 4. Backward compatibility across two versions of one event ────────────
    //
    // When a schema change is made the old shape (V1) must remain decodable
    // by a consumer that still runs against the old code path, while the new
    // shape (V2) must be decodable by a consumer that handles both.

    /// Simulates an indexer that handles both V1 and V2 of `WidgetCreatedEvent`.
    fn decode_widget_v1_or_v2(
        version: u32,
        amount: i128,
        label: Option<u32>,
    ) -> Result<(i128, Option<u32>), u32> {
        match version {
            v if v == WidgetCreatedEventV1::EVENT_VERSION => Ok((amount, None)),
            v if v == WidgetCreatedEvent::EVENT_VERSION => Ok((amount, label)),
            unknown => Err(unknown),
        }
    }

    #[test]
    fn v1_event_is_still_decodable_after_schema_bump() {
        let event_v1 = WidgetCreatedEventV1 {
            version: WidgetCreatedEventV1::EVENT_VERSION,
            amount: 100,
        };
        let result = decode_widget_v1_or_v2(event_v1.version, event_v1.amount, None);
        assert_eq!(
            result,
            Ok((100, None)),
            "a V1 event must still decode correctly after V2 is introduced"
        );
    }

    #[test]
    fn v2_event_carries_new_field_and_decodes_correctly() {
        let event_v2 = WidgetCreatedEvent {
            version: WidgetCreatedEvent::EVENT_VERSION,
            amount: 200,
            label: 7,
        };
        let result =
            decode_widget_v1_or_v2(event_v2.version, event_v2.amount, Some(event_v2.label));
        assert_eq!(
            result,
            Ok((200, Some(7))),
            "a V2 event must decode correctly and expose the new field"
        );
    }

    #[test]
    fn v1_and_v2_events_are_distinguishable_by_version_topic() {
        // On-chain, the indexer routes events by (event_name, version) topics
        // before touching the payload.  Confirm the version constants make
        // the two shapes distinguishable at the topic layer.
        let v1_version = WidgetCreatedEventV1::EVENT_VERSION;
        let v2_version = WidgetCreatedEvent::EVENT_VERSION;
        assert_ne!(
            v1_version, v2_version,
            "V1 and V2 must carry different version topics so the indexer can \
             route them independently without decoding the payload"
        );
    }

    // ── 5. Event version matches what soroban-event-mapper.ts expects ─────────
    //
    // The backend mapper key is the snake_case struct name (e.g.
    // `widget_created_event`), and it assumes version ≥ 1.  These tests pin
    // the version constants that the mapper's golden fixture tests will also
    // assert against, ensuring the two sides don't drift silently.

    #[test]
    fn all_initial_event_versions_start_at_one() {
        // Every event introduced at the start of a contract's lifecycle must
        // start at version 1.  A version-0 event is invalid: `EVENT_VERSION`
        // is documented as starting at 1 and the indexer rejects 0.
        assert_eq!(MockEvent::EVENT_VERSION, 1);
        assert_eq!(AnotherEvent::EVENT_VERSION, 1);
        assert_eq!(WidgetCreatedEventV1::EVENT_VERSION, 1);
    }

    #[test]
    fn event_version_is_nonzero() {
        // Guard against a future macro change that accidentally sets
        // `EVENT_VERSION = 0`.  Use const assertions so clippy doesn't flag
        // them as always-true runtime checks.
        const _: () = assert!(MockEvent::EVENT_VERSION > 0, "EVENT_VERSION must be >= 1");
        const _: () = assert!(
            AnotherEvent::EVENT_VERSION > 0,
            "EVENT_VERSION must be >= 1"
        );
        const _: () = assert!(
            WidgetCreatedEventV1::EVENT_VERSION > 0,
            "EVENT_VERSION must be >= 1"
        );
        const _: () = assert!(
            WidgetCreatedEvent::EVENT_VERSION > 0,
            "EVENT_VERSION must be >= 1"
        );
    }

    #[test]
    fn version_field_set_from_constant_matches_constant() {
        // Publishing helpers set `version: SomeEvent::EVENT_VERSION` rather
        // than a literal.  Assert the round-trip: constructing with the
        // constant and reading back the field produces the same value.
        let event = WidgetCreatedEvent {
            version: WidgetCreatedEvent::EVENT_VERSION,
            amount: 0,
            label: 0,
        };
        assert_eq!(event.version, WidgetCreatedEvent::EVENT_VERSION);
    }

    // ── 6. The versioned_event! macro compiles for concrete types ─────────────
    //
    // These tests verify that the macro expansion produces valid Rust for
    // several representative shapes so a future refactor of the macro body
    // doesn't silently break any of them.

    #[derive(Debug)]
    struct MinimalEvent;
    versioned_event!(MinimalEvent, 1);

    #[test]
    fn macro_works_for_unit_struct() {
        assert_eq!(MinimalEvent::EVENT_VERSION, 1);
    }

    #[derive(Debug)]
    struct HighVersionEvent {
        version: u32,
    }
    versioned_event!(HighVersionEvent, 42);

    #[test]
    fn macro_works_for_arbitrary_version_number() {
        assert_eq!(HighVersionEvent::EVENT_VERSION, 42);
        let e = HighVersionEvent { version: 42 };
        assert_eq!(e.version, HighVersionEvent::EVENT_VERSION);
    }
}
