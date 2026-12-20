# Porting Kiwi Calendar from C to Rust

How the C to Rust port was done and the conventions the code follows. Decisions are in
`decisions.md`, kept C bugs and open items in `known-issues.md`, building and packaging in
`build-and-release.md`.

## Conventions every ported file follows

Files: the C file `src/<dir>/gcal-foo-bar.c` became `src/<dir>/foo_bar.rs` (dashes in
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

`tests/test-foo.c` became `tests/foo.rs`. Call
`kiwi_calendar::testing::init()` (or `init_gtk()` for widgets) first. Run with
`cargo test -- --test-threads=1`.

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

## Agent workflow

Porting agents worked in a private copy of the Rust tree and owned a fixed list of files. They did
not edit `eds`, `Cargo.toml`, `lib.rs`, `mod.rs` files, `resources.rs` or this file; they reported
missing bindings or API changes instead, and listed the C functions they did not port and why. A
checker script (removed with the C tree) compared each Rust file with its C file: copyright lines,
translatable strings and leftover `todo!()`.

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

