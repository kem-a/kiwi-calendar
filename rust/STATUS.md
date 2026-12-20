# Rust port status (2026-12-20)

## Where it stands

All 95 C files of Kiwi Calendar are ported to Rust in `rust/`; the C tree in `src/` and `tests/`
is untouched and still the default build. `python3 -I rust/tools/check-port.py` reports 95 of 95
ported, every copyright header carried over, every translatable string present, no `todo!()`.

Tests (`cargo test -p kiwi-calendar -- --test-threads=1` in the toolbox): 247 passed, 0 failed in
debug. In release, all test files pass except the flaky pair in open item 2 (which passed on the
next full run of the EDS harness). Many tests
marked "ignored" run inside child processes on private buses (application, window, and the 13
evolution-data-server flows in `tests/eds.rs`).

Real flows: `tests/eds.rs` drives the app against an isolated evolution-data-server (private bus that
can only start EDS, temporary HOME/XDG dirs, in-memory settings): startup and calendar loading,
create/edit/remove including every recurrence choice, delete and undo, adding/removing calendars,
moving events, importing `tests/calendar.ics`. All pass; no Rust-only bug was found. Screenshots of
the month, week, agenda (narrow) views and the editor render correctly
(`KIWI_TEST_SCREENSHOTS_DIR=<dir> cargo test -p kiwi-calendar --test eds`).

Translations: xgettext over the Rust sources yields all 361 C msgids plus 4 the C POTFILES never
listed, so the existing `.po` files keep working.

Meson: `meson setup <dir> -Dimplementation=rust` builds, installs (same file set as the C build)
and tests the Rust port. Default is still `c`.

## What changed outside `rust/`

- `meson_options.txt`: new `implementation` option (`c` default, `rust`).
- `meson.build`: builds `rust/` instead of `src/` + `tests/` when `implementation=rust`;
  `gsettings-desktop-schemas` and `fribidi` are required only for the C build.
- `data/meson.build`: in Rust mode installs the static enums XML from `rust/kiwi-calendar/data`.
The C configuration has not been re-run after these edits (the toolbox lacks the
`gsettings-desktop-schemas` devel package), so "the C build is unchanged" is unverified.

## Decisions

Recorded in `rust/PORTING.md` (layout, bindings generator, conventions, threading, tests,
signal re-entrancy, Meson). Notable: EDS/libical/geoclue bindings come from our own generator
`rust/eds/tools/gen.py`; C bugs are kept for parity unless the C behaviour was undefined or would
make Rust panic (listed as deliberate differences).

## Open items

1. Done: isolated EDS harness, screenshots, release profile, Meson `buildtype=release` build/install.
2. Flaky: twice in full release runs, `t3_recurring_event_in_the_editor` timed out waiting for a
   widget and `t9_screenshots` then failed; both pass alone, in sequence, and in a later full run
   (window/frame timing; select tests with `KIWI_TEST_EDS_ONLY=eds::t0_isolation,eds::t3_...`).
3. `git init` and a baseline commit of C + Rust before the switchover edits (user's call).
4. Switchover: regenerate `po/POTFILES.in` with `rust/tools/potfiles.py`, make `rust` the Meson
   default, then (after the user confirms) remove `src/` and the C `tests/`.
5. User decisions on the C bugs kept for parity (list in PORTING.md). The most visible ones from the
   EDS run: "Only This Event" edits do not appear until the view reloads; timed events shift by the
   UTC offset when the local zone name is a path libical does not know (inside the toolbox). Also the week grid
   `debug_assert!` that aborts debug builds for UTC events near local midnight at week edges
   (suggested: warn and clamp), the workday off-by-one and the timer seconds/microseconds mix-up.
6. One unexplained `range_tree` test-binary failure during a full run (passed in every rerun;
   possibly memory pressure).
7. Optional clean-ups: three private copies of a `set_date_time` helper, `gcal_template_handler_id`
   could move to utils, gtk-rs `glib::SignalGroup` could replace manual handler bookkeeping.
