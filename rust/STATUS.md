# Rust port status (2026-12-20, after the switchover)

## Where it stands

All 95 C files of Kiwi Calendar were ported to Rust in `rust/`. The C sources and C tests were
removed after the switchover; the C reference is commit `6a2f230`. Meson builds only the Rust app. `python3 -I rust/tools/check-port.py` reports 95 of 95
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

Meson: `meson setup <dir>` builds and installs the app (same 88-file set as the C build did);
`meson test` runs the cargo suite (passes).

## What changed outside `rust/`

- `src/`, the C files in `tests/` and `.clang-format` removed (`tests/calendar.ics` stays).
- `meson.build`: C compiler, `config.h` and C dependency checks removed; checks the libraries cargo
  links; builds `rust/`. `meson_options.txt`: only `profile` remains.
- `data/meson.build`: installs the static enums XML from `rust/kiwi-calendar/data`.
- `po/POTFILES.in` generated from the Rust sources; `po/meson.build` adds `--keyword=gettext_noop`.
- `README.md`: notes the port (dated, as the GPL asks) and the build requirements.

## Decisions

Recorded in `rust/PORTING.md` (layout, bindings generator, conventions, threading, tests,
signal re-entrancy, Meson). Notable: EDS/libical/geoclue bindings come from our own generator
`rust/eds/tools/gen.py`; C bugs are kept for parity unless the C behaviour was undefined or would
make Rust panic (listed as deliberate differences).

## Open items

1. Flaky window-drawing timing in `tests/eds.rs` seen twice in full release runs
   (`t3_recurring_event_in_the_editor`, then `t9_screenshots`); both pass alone, in sequence and
   in later full runs. Select tests with `KIWI_TEST_EDS_ONLY=eds::t0_isolation,eds::t3_...`.
2. User decisions on the C bugs kept for parity (list in PORTING.md). Most visible: "Only This
   Event" edits do not appear until the view reloads; timed events shift by the UTC offset when the
   local zone name is a path libical does not know (inside the toolbox); the week grid
   `debug_assert!` that aborts debug builds for UTC events near local midnight at week edges
   (suggested: warn and clamp); the workday off-by-one; the timer seconds/microseconds mix-up.
3. One unexplained `range_tree` test-binary failure during an early full run (passed every rerun).
4. Optional clean-ups: three private copies of a `set_date_time` helper, `gcal_template_handler_id`
   could move to utils, `glib::SignalGroup` could replace manual handler bookkeeping, `.gitignore`
   still lists old `src/` tag files.
