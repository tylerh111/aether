//! Integration tests for [`aether::variable::SharedVar`] /
//! [`aether::variable::Access`], exercised entirely through the public
//! API.

use std::thread;

use aether::variable::{Access, SharedVar};

#[test]
fn get_set_round_trips_safe() {
    let v = SharedVar::new(5, Access::Safe);
    assert_eq!(v.get(), 5);
    v.set(10);
    assert_eq!(v.get(), 10);
}

#[test]
fn get_set_round_trips_unsafe() {
    let v = SharedVar::new(5, Access::Unsafe);
    assert_eq!(v.get(), 5);
    v.set(10);
    assert_eq!(v.get(), 10);
}

#[test]
fn get_set_round_trips_f32() {
    let v = SharedVar::new(1.5f32, Access::Unsafe);
    assert_eq!(v.get(), 1.5);
    v.set(-2.5);
    assert_eq!(v.get(), -2.5);
}

#[test]
fn get_set_round_trips_bool() {
    let v = SharedVar::new(false, Access::Unsafe);
    assert!(!v.get());
    v.set(true);
    assert!(v.get());
}

#[test]
fn string_has_no_atomic_form_so_only_safe_is_offered() {
    // SharedVar::new/unsafe_atomic simply aren't callable for String (no
    // AtomicBacked impl); SharedVar::safe works for any type.
    let v: SharedVar<String> = SharedVar::safe("hello".to_string());
    assert_eq!(v.get(), "hello");
    v.set("world".to_string());
    assert_eq!(v.get(), "world");
}

#[test]
fn clones_share_the_same_underlying_value() {
    let a = SharedVar::new(1, Access::Safe);
    let b = a.clone();
    b.set(42);
    assert_eq!(a.get(), 42);
}

#[test]
fn concurrent_writers_never_produce_a_torn_or_garbage_read_safe() {
    assert_sound_under_concurrent_writes(Access::Safe);
}

#[test]
fn concurrent_writers_never_produce_a_torn_or_garbage_read_unsafe() {
    assert_sound_under_concurrent_writes(Access::Unsafe);
}

/// Proves `SharedVar` is race-free under real concurrent access for both
/// backings. Deliberately avoids the classic "N threads increment a
/// shared counter" pattern: `SharedVar` doesn't offer a compound
/// read-modify-write (see its doc comment), and a naive load-then-store
/// increment would lose updates under contention -- a real bug, but a
/// *logical* one, not the soundness question this test is actually
/// asking. Instead, each writer repeatedly writes only its own distinct
/// id, so any read that isn't the initial value must be exactly one
/// writer's id -- torn or garbage reads are the only way this could ever
/// fail.
fn assert_sound_under_concurrent_writes(access: Access) {
    const WRITERS: i32 = 8;
    const ITERATIONS: usize = 20_000;

    let shared = SharedVar::new(0, access);
    let reader_shared = shared.clone();

    let writers: Vec<_> = (1..=WRITERS)
        .map(|id| {
            let shared = shared.clone();
            thread::spawn(move || {
                for _ in 0..ITERATIONS {
                    shared.set(id);
                }
            })
        })
        .collect();

    let reader = thread::spawn(move || {
        for _ in 0..ITERATIONS {
            let value = reader_shared.get();
            assert!(
                value == 0 || (1..=WRITERS).contains(&value),
                "torn or garbage read: {value}"
            );
        }
    });

    for writer in writers {
        writer.join().unwrap();
    }
    reader.join().unwrap();
}
