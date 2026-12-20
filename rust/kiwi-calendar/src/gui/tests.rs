// gcal-tests.c
//
// Adds all the tests for the internals of the GUI.
//
// In C, gcal_tests_add_internals() registers the unit tests of gcal-event-schedule.c and
// gcal-schedule-section.c with GTest, so tests/test-internals.c can run them. In Rust those
// tests are `#[cfg(test)]` unit tests inside `event_editor::event_schedule` and
// `event_editor::schedule_section`, run by `cargo test --lib`, so this module is empty.
