# Porting Kiwi Calendar from C to Rust

## Decisions (2026-12-19)

Layout: the Rust version is built in `rust/` next to the untouched C tree (`src/`, `tests/`).
The C code is the reference until the Rust version reaches parity, then it is removed (after
the user confirms). Ruled out: a hybrid C/Rust static library (glue code thrown away later) and
an in-place rewrite (no git, Nextcloud-synced folder, nothing recoverable).

Bindings: gtk4 0.11, libadwaita 0.9 and libgweather 4.8 crates are used (all on glib 0.22).
Evolution Data Server, libical-glib and geoclue have no usable crates, so `rust/eds` holds
bindings produced by `rust/eds/tools/gen.py` from the system GIR files, limited to the symbols
the app uses. Ruled out: the upstream `gir` tool (building downloaded code was blocked in this
environment) and replacing EDS with a pure-Rust store (loses online accounts and sync).

UI: the `.blp` blueprints, CSS and icons are copied unchanged next to the Rust modules.
Rust GObject types keep the C GType names (`GcalWindow`, ...), and template callbacks keep their
C names, so templates work as they are.

Build: `cargo` builds the app; `build.rs` compiles blueprints and gresources. Meson stays the
installer (data, po, schema) and will call cargo. Build output must stay out of Nextcloud:
use `CARGO_TARGET_DIR=$HOME/.cache/kiwi-calendar-rust/target`. Build inside the toolbox:
`toolbox run -c fedora-toolbox-45 ...`.

Meson: `meson setup <builddir> -Dimplementation=rust` builds the Rust port through
`rust/meson.build` (cargo via `rust/tools/cargo-build.sh`, config passed as `KIWI_*` variables read by
`config.rs`, translated metainfo passed in `KIWI_METAINFO`), installs the same files as the C build,
and `meson test` runs the cargo test suite. The default stays `c` until the switchover; then
`po/POTFILES.in` must list the `.rs` and Rust-side `.blp` files instead of the C ones: generate it
with `python3 -I rust/tools/potfiles.py > po/POTFILES.in`. Checked with xgettext 1.0: the Rust POT
has every C msgid (the window's appear once it is ported) plus 4 the C POTFILES never listed
("%B %e", "%e %B %Y", "Recurring", "%s • Recurring" from date-chooser-day, month-cell and
search-hit-event), so existing translations keep working. Set
`CARGO_TARGET_DIR` (or use a build dir outside Nextcloud) to keep cargo output out of the sync.

## Conventions every ported file follows

Files: `src/<dir>/gcal-foo-bar.c` becomes `rust/kiwi-calendar/src/<dir>/foo_bar.rs` (dashes in
directory names become underscores: `gui/event_editor`, `gui/calendar_management`), module
`crate::<dir>::foo_bar`. `src/gcal-enums.h` becomes `src/enums.rs`. Keep the original copyright
header as a `//` comment at the top of each file.

Types: Rust type name = C type name (`GcalEvent`, `GcalRange`, `GcalWindowView`).
GType name = C type name.

Methods: `gcal_foo_bar_do_thing (self, ...)` becomes `GcalFooBar::do_thing(&self, ...)`.
A leading `get_` is dropped (`gcal_event_get_summary` becomes `summary()`), `set_` is kept.
`gcal_foo_new*` become associated constructors `GcalFoo::new*`.
Free functions that are not methods of a type (mostly in utils) keep their full C name
(`gcal_date_time_compare_date`).

Argument and return types: `GDateTime*` is `glib::DateTime` (`Option<...>` when it may be
NULL), strings are `&str` in and `glib::GString` or `String` out, `GError**` becomes
`Result<T, glib::Error>`, GAsyncReadyCallback/finish pairs become `async fn`.
Signal and property names stay identical to C.

GObject classes use `glib::subclass` with `#[derive(glib::Properties)]` and
`#[derive(gtk::CompositeTemplate)]`. C interfaces (`GcalView`, `GcalTimelineSubscriber`,
`GcalEventEditorSection`, `GcalCalendarManagementPage`) become GObject interfaces with an
`...Impl` trait for implementers and an `...Ext` trait for callers.

EDS/libical calls go through the `eds` crate. Its methods keep the GIR names including `get_`
(`source.get_display_name()`), constants and enum values keep their C names.

i18n: `use crate::i18n::{gettext, ngettext, pgettext};`. Logging: glib logging macros with the
file's original `G_LOG_DOMAIN`. Tracing macros (`GCAL_ENTRY`, `GCAL_RETURN`, ...) are dropped.

A module counts as done when it compiles, its ported test from `tests/` passes, and it has no
`todo!()` or `unimplemented!()`.

Boxed types (`GcalRange`, `GcalRangeTree`, `GcalRecurrence`) become `#[derive(glib::Boxed)]`
types around an `Arc`, since the calendar monitor thread uses ranges.

Signals: the type that defines a signal also provides a typed `connect_<signal_name>` method
(dashes become underscores). Other code uses those helpers, not raw signal names.
Interfaces and derivable classes (`GcalCalendar`, `GcalSearchHit`, `GcalOverflowBin`,
`GcalEventEditorSection`) expose `...Impl` traits with the C vfuncs as methods and
`IsImplementable`/`IsSubclassable` impls.

Threads: `glib` objects are used from one thread at a time, as in C. The calendar monitor keeps
its worker thread with its own `glib::MainContext`. `g_task_run_in_thread` becomes
`gio::spawn_blocking`. Objects handed to another thread that becomes their only user travel in
`eds::Handoff<T>`; state shared between threads uses `std::sync::Mutex`.

Formatting translated strings: keep the C msgid byte-identical (including `%s`, `%d`) and fill
it with `crate::i18n::c_format(&gettext("..."), &[&a, &b])`.

## Stubs and placeholders

A file starting with `// Not yet ported:` is an empty placeholder. A file starting with
`// STUB: <C file>` has the final public API (types, methods, `connect_*` helpers) with
`todo!()` bodies, so other modules compile against it. Porting a module means replacing the
whole file and removing the marker.

## Tests

`tests/test-foo.c` becomes `rust/kiwi-calendar/tests/foo.rs`. Call
`kiwi_calendar::testing::init()` (or `init_gtk()` for widgets) first. Run with
`cargo test -p kiwi-calendar -- --test-threads=1`.

Widget tests use `#[gtk::test]` (one GTK thread shared by all tests; needs the toolbox display)
and call `kiwi_calendar::testing::init_gtk()` first. Every GUI batch adds `tests/widgets_<batch>.rs`
that instantiates each ported widget (so templates, template children and callbacks load) with
`glib::log_set_always_fatal(glib::LogLevels::LEVEL_CRITICAL)` set, and exercises what it can
without EDS (setting events built from ICS text, signal emission, activate key bindings).

Widgets that read `gcal_default_application().context()` need a default application: tests use a
`with_application(f)` helper (see `tests/widgets_g1.rs`) that pushes its own MainContext and sets an
unregistered `GcalApplication` as default; its context never starts up, so the manager has no
calendars, timeline or search engine. Tests that need a started application run on a private D-Bus
session bus with no services (`tests/application.rs`, `private_session_bus` and `PRIVATE_BUS_TESTS`),
so they never touch the user's calendars. Never run the app or tests against the user's real data.

Real flows against evolution-data-server run in `tests/eds.rs`: a child process with temporary
HOME/XDG dirs, `GSETTINGS_BACKEND=memory`, `TZ=Europe/Riga`, no system bus, and a `gio::TestDBus`
whose only service dir holds copies of the four EDS service files; every inner test aborts unless
it sees exactly that environment. It covers startup, create/edit/remove (with every recurrence
choice), delete and undo, calendars, moves, import, and renders screenshots when
`KIWI_TEST_SCREENSHOTS_DIR` is set. `KIWI_TEST_EDS_ONLY=eds::t0_isolation,eds::t5_...` runs a subset.

## Checking progress

`python3 -I rust/tools/check-port.py [filter]` lists, per C file, whether the Rust module is
ported, a stub or a placeholder, whether the copyright lines were carried over, which
translatable strings are missing, and leftover `todo!()`.

## Agent workflow

Porting agents work in a private copy of `rust/` and own a fixed list of files. They do not
edit `rust/eds`, `Cargo.toml`, `lib.rs`, `mod.rs` files, `resources.rs` or this file; they report
missing bindings or API changes instead. Each returns its list of C functions not ported and why.

## API notes from the first wave (read before porting)

- `GcalRange::new`/`new_take`/`union` return `Option` (NULL in C on invalid input); `calculate_overlap`
  returns `(GcalRangeOverlap, GcalRangePosition)`. `GcalRangeTree<T: Clone + PartialEq>` is generic,
  shares its tree on `clone()` and mutates through `&self`; store `GcalEvent`s directly, and wrap
  shared plain structs (week grid) in a type that compares with `Rc::ptr_eq`. `GcalTimer` is a plain
  struct. `gcal_is_main_thread()` is false under `cargo test` (tests run off the main thread).
- Known C bug kept for parity: `gcal_timer_set_default_duration` compares seconds with microseconds
  (marked in `core/timer.rs`). Decide with the user before fixing.
- Derivable classes keep their regular methods in Ext traits: `GcalCalendarExt`, `GcalSearchHitExt`,
  `GcalOverflowBinExt`, `GcalEventEditorSectionExt` (import them). `GcalEventEditorSectionImpl::event_set_cb`
  is required.
- `GcalView` installs "active-date" and "time-direction"; implementers override both
  (`#[property(override_interface = GcalView)]`). `GcalViewExt` holds the vfunc wrappers, the
  gcal-view-private.h emitters (`create_event`, `create_event_detailed`, `event_activated`) and their
  `connect_*` helpers. `GcalCalendarManagementPageExt::activate` clashes with `WidgetExt::activate`:
  call it fully qualified. `GcalTimelineSubscriberImpl` needs `range()`; `set_model` is optional.
- Async APIs take no cancellable; dropping the future cancels (`GcalCalendar::new`,
  `GcalSearchEngine::search`, `GcalSearchModel::wait_for_hits`, `gcal_discover_sources_from_uri`).
- `GcalRecurrence` is a Boxed plain struct with public fields (`frequency`, `limit_type`, `limit`).
  `GcalRecurrenceModType` values equal `eds::ffi::E_CAL_OBJ_MOD_*`.
- `GDesktopWeekday` lives in `core/context.rs`. `gcal_util_create_activate_signal_and_shortcuts`
  (utils.rs) is called from `class_init` and registers "activate" itself; it has not run yet, so
  the first widget using it (multi_choice, month_cell, event_widget) must test it.

## API notes from the GUI stub pass

- GcalView implementers and GcalEventWidget ("orientation") override interface properties with
  `#[derive(glib::Properties)]`, `PhantomData` fields and custom get/set marked `override_interface`.
- "activate" users (GcalEventWidget, GcalMonthCell, GcalMultiChoice) call
  `gcal_util_create_activate_signal_and_shortcuts(klass)` in `class_init` and expose `connect_activate`;
  the first porter of one of them must test emission and the key bindings.
- Signal argument types: "remove-event" `(&GcalEvent, GcalRecurrenceModType)`; "file-loaded"
  `&[eds::ICalComponent]` (NULL becomes empty); "join-meeting" `&str`; every "event-activated"
  `&GcalEventWidget`; GcalMonthCell "show-overflow" `&gtk::Widget`, GcalMonthViewRow "show-overflow" and
  "cell-activated" `&GcalMonthCell`.
- Crate features: glib/gio `v2_80` (`glib::SignalGroup` is available) and gtk `v4_22`
  (`gtk::PopoverBin` etc.); the system has GLib 2.90 and GTK 4.24.
- Rust types used in a template must be registered first: call `T::ensure_type()` in `class_init`
  (GtkBuilder cannot find Rust types through a `*_get_type` symbol).
- GcalDateChooser's show-*/split-month-year setters come from the Properties derive and notify even
  when the value is unchanged (C returns early); harmless, noted for parity.
- The quick-add blueprint's `$gtk_widget_grab_focus` handler is a Rust template callback of that name.
- Renames: `gcal_event_widget_clone` is `clone_widget()`. `GcalEventEditorDialog::emit_validation_requested()`
  exists for the summary section. GcalEventSchedule is a plain `Clone` struct whose `set_*` return a copy.
- Widgets reach the context via `gcal_default_application().context()` and the window via `root()` or
  `win.*` actions; nothing outside the application downcasts to GcalWindow.
- GcalMeetingRow is a GtkListBoxRow (the .c and .blp say so, the .h says AdwActionRow).
- Internal tests (`gcal-tests.c`, `test-internals.c`): port them as `#[cfg(test)]` unit tests inside
  `event_schedule.rs` and `schedule_section.rs`; `gui/tests.rs` then only notes that.

## API notes from the core port

- `GcalCalendarExt::client()` returns `Option<eds::ECalClient>` (a stub calendar has none); real
  calendars from the manager always have one. GcalCalendar "id" is read-only.
- Construct-only properties keep the C names: GcalCalendarMonitor "calendar", "complete",
  "expand-recurrences"; GcalTimeline "complete", "expand-recurrences", "filter".
- Thread design (see the module comments in `core/calendar.rs` and `core/calendar_monitor.rs`): the
  monitor's worker thread owns the ECalClientView and builds events; results reach the main thread
  through `MainContext::invoke_with_priority` with `eds::Handoff`. Main-thread checks compare against
  the `ThreadId` that built the object, so they work under `cargo test`.
- `core::calendar::tests::stub_calendar(uid)` gives unit tests a calendar without EDS.

## Signal blocking and re-entrancy

`g_signal_handlers_block_by_func` must not become a bool guard when the guarded code sets the same
property (or emits the same signal) from inside that signal's own handler. "notify" and
GtkAdjustment "value-changed" are G_SIGNAL_NO_RECURSE: a nested emission restarts the outer one,
so the handler runs again once the guard is cleared, and loops. glib-rs installs a class `notify`
handler on every Rust subclass, so on Rust objects a nested notify restarts the emission even when
the handler is really blocked. Block handlers for real (`gcal_template_handler_id` in
`gui/event_editor/date_time_chooser.rs` finds template handler ids), and make re-entrant handlers
return early when the new value equals the current one. A guard is fine when the programmatic
update happens outside the handler (weather settings).

## Properties

`#[derive(glib::Properties)]` is preferred, but a type may write `properties()`/`property()` by hand
when the derive's generated accessors would clash with the public API from the header (GcalEvent).

## Testing trap

A `GcalClock` (and so any `GcalContext`) built on the default main context schedules thread-guarded
D-Bus callbacks; a later test iterating that context from another test thread aborts the binary
(SIGABRT). Tests that build a clock or context push their own `glib::MainContext::new()` as thread
default (see the test in `core/clock.rs`).

## C bugs found during the port (kept for parity; the user decides)

- `gcal_timer_set_default_duration` compares seconds with microseconds (`core/timer.rs`).
- The source discoverer reports "Unknown error" with GIOChannel's `G_IO_ERROR_UNKNOWN` (3) in the
  `G_IO_ERROR` domain, where 3 means `G_IO_ERROR_IS_DIRECTORY` (`utils/source_discoverer.rs`).
- The weather service connects `notify::location` on a GClueLocation, which has no such property,
  so the handler never fires (`weather/weather_service.rs`).

- The search engine adds a new model to the timeline for every search and never removes it, so past
  searches stay subscribed (`search/search_engine.rs`).
- The search range spans minus 8 to plus 6 months because it uses `GCAL_N_WEEKDAYS` as a month count.

- GUI basic widgets: the calendar combo row prepends a new GcalCalendarRow on every bind and never
  removes it; it notifies "calendar" even when nothing matched. The meeting row puts the URL into
  markup unescaped (`&` breaks it). The navigation button's "active" starts FALSE though its default
  is TRUE. The overflow bin layout carries one child's grown size to the next. The drop overlay never
  disconnects the previous drop target. The calendar list's checked state only updates on activation
  and labels do not follow renames. The stack label asserts in `size_allocate` if the shown label is
  wider than the computed width.

- Event widget and popovers: the search button never creates its cancellable; the event popover sets
  description and location as unescaped markup (`<`, `&` break it); quick-add at the end of a month
  yields no end date (the event ends a day after it starts) and `bind_model` stacks notify handlers on
  every call. The quick-add "range" property is a boxed GcalRange (C declares it G_TYPE_DATE_TIME).

- Event editor part A: 12h time parsing accepts "13:15 AM" (as 13:15) and "0:30 PM" (as 12:30)
  because an invalid hour falls through; the schedule section keeps a stray `g_print`, leaves the
  event's GcalRecurrence stale after "No Repeat", and may assert when the repeat combo is set to
  OTHER (unverified).
- Calendar management and importer: the import button stays enabled with no writable calendar (then
  asserts); the online page's Add stays sensitive after a click; the edit page keeps a stale "Calendar
  URL" title for file sources; export ignores object-list and write errors; the UTF-32 BOM check needs
  more than 4 bytes; `set_up_files_list` crashes in C on an empty list (Rust does not).
- Week header: an event hidden by overflow stays hidden after the overflow goes away; `get_today_column`
  uses `>` for `>=`; the RTL column is 7 at x = 0 and the drop highlight is not mirrored; weather is
  collected but never drawn; weekday titles are not refreshed on "day-changed".
- Month view row: the event gap is multiplied by the weekday index instead of the event count; the first
  event gets spacing -2; in RTL `focus_underlying_cell` uses the right edge (picks the wrong cell); an
  event listed twice loses its old widgets instead of returning them to the pool.
- Week grid and agenda: the now-line check uses `days_diff > 7` (drawn in an 8th column the day after
  the week); an event's weekday uses its own zone while y uses local time, so a UTC event near local
  midnight at the week edges gives column -1 or 7 (C asserts in debug builds; Rust `debug_assert!`
  aborts debug builds, release draws outside the grid; suggested fix: warn and clamp); a second press
  without `clear_marks` asserts; a grid narrower than 7 px divides by zero; RTL upward drags give one
  30-minute cell; the agenda only shows days to the end of the current week.
- Month view: rows added on zoom out never get the model (the timeline calls `set_model` once), so they
  show no events; `measure` seeds row sizes only at the always-hidden row 0; shuffling overshoots one row
  on fast kinetic scrolls; `overflow.row` is never cleared; drop/hover cell lookup ignores `row_offset`;
  a click on the overflow button itself starts a selection.
- Date chooser: the day-changed handler is an empty FIXME, so "today" does not move at midnight.

Deliberate differences (C behaviour was undefined or crashing): `GcalEvent::compare()` returns the
sign of the 64-bit duration difference (C truncates it to 32 bits, which gives an inconsistent order
that makes Rust's sort panic); the gclue `notify::active` handler
used the pspec as `self` (Rust calls `update_location(None)`); `set_location` now holds a reference;
`set_time_zone` without weather info no longer triggers a GWeather critical; an invalid timedate1
zone falls back to the local zone instead of NULL. Date chooser: the month list no longer reads
`month_item[-1]` for January, a dropped date no longer dereferences NULL `self`, and the indicator idle
is removed in dispose.
- `gcal_util_is_workday` tests `1 << day` while MONDAY is `1 << 0`, so by default Friday and Saturday
  are non-workdays and Sunday is a workday (`utils/utils.rs`).
- `gcal_util_get_alarm_trigger_minutes` negates the unsigned trigger seconds and ignores the sign
  (-P1DT1H5M10S gives -71581283 instead of 1505).
- `gcal_util_extract_meeting_url` passes byte offsets where `g_utf8_substring` expects characters, and
  its Google URL search length goes negative or empty for long prefixes.
- The recurrence dialog sets default/close response "cancel", which does not exist (it adds "close").
- GcalManager never creates its cancellable. `add_source` loads a source twice (verified in
  tests/eds.rs: listed twice, two monitors, events shown twice); nothing calls it, the GUI uses
  `save_source`.
- "Only This Event" edits do not show until the monitor reloads: EDS reports the detached instance
  through objects-added, its id is already known, and the monitor drops it (C does the same).
- `gcal_timezone_to_icaltimezone` falls back to UTC for zone names libical does not know; inside the
  toolbox the local zone is `/run/host/usr/share/zoneinfo/Europe/Riga`, so timed events saved there
  shift by the UTC offset (C does the same; may affect other containers and Flatpak).
- `GcalContext::week_start_day()` stays `Default` until `startup()` reads the portal (weeks then start
  on Sunday), as in C.
