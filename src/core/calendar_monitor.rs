// gcal-calendar-monitor.c
//
// Copyright 2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: GPL-3.0-or-later

//! Thread ownership:
//!
//! - The thread that builds the monitor ("main thread") owns the monitor, its event list
//!   and the map of cached `GcalEvent`s. Only it changes them.
//! - Each monitor runs one worker thread with its own `glib::MainContext`, pushed as thread
//!   default. The worker creates the `ECalClientView`, connects its signals and builds the
//!   events. The view and the worker state (`MonitorThread`) never leave that thread.
//! - The main thread sends `MonitorThreadEvent`s through `MessageQueue`. The worker answers
//!   with closures invoked on the main context; events travel in `eds::Handoff`, and the
//!   monitor is reached through a weak reference that is only upgraded there.
//! - The range, the filter and the ids of the cached events are behind a `RwLock`; the worker
//!   only reads them. As in C, the worker also uses the `GcalCalendar`, but only reads its
//!   id, name, client and visibility.
//! - Dispose cancels the running view, queues `Quit` and joins the worker.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::poll_fn;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::task::{Poll, Waker};
use std::thread::ThreadId;

use eds::prelude::*;
use gio::prelude::*;
use gio::subclass::prelude::*;

use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::core::event::GcalEvent;
use crate::core::range::{GcalRange, GcalRangeOverlap};

const G_LOG_DOMAIN: &str = "GcalCalendarMonitor";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MonitorThreadEvent {
    CreateView,
    RemoveView,
    RangeUpdated,
    FilterUpdated,
    Quit,
}

/// The C `GAsyncQueue` plus `g_main_context_wakeup()`: the main thread pushes, the worker
/// awaits the next message on its main context.
#[derive(Default)]
struct MessageQueue {
    state: Mutex<MessageQueueState>,
}

#[derive(Default)]
struct MessageQueueState {
    messages: VecDeque<MonitorThreadEvent>,
    waker: Option<Waker>,
}

impl MessageQueue {
    fn push(&self, event: MonitorThreadEvent) {
        let waker = {
            let mut state = self.state.lock().unwrap();
            state.messages.push_back(event);
            state.waker.take()
        };

        if let Some(waker) = waker {
            waker.wake();
        }
    }

    async fn pop(&self) -> MonitorThreadEvent {
        poll_fn(|cx| {
            let mut state = self.state.lock().unwrap();

            match state.messages.pop_front() {
                Some(event) => Poll::Ready(event),
                None => {
                    state.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await
    }
}

/// Runs `context` as the thread default and passes every message, in order, to the handler
/// built by `make_handler`. Returns once `Quit` was handled.
fn run_message_loop<H: FnMut(MonitorThreadEvent) + 'static>(
    context: &glib::MainContext,
    messages: Arc<MessageQueue>,
    make_handler: impl FnOnce() -> H,
) {
    let mainloop = glib::MainLoop::new(Some(context), false);

    context
        .with_thread_default(|| {
            let mut handler = make_handler();
            let quit_mainloop = mainloop.clone();

            context.spawn_local(async move {
                loop {
                    let event = messages.pop().await;
                    handler(event);

                    if event == MonitorThreadEvent::Quit {
                        quit_mainloop.quit();
                        break;
                    }
                }
            });

            mainloop.run();
        })
        .expect("the monitor thread owns its main context");
}

/// Shared between the main thread and the worker; the worker only reads.
#[derive(Default)]
struct Shared {
    /// Keys of the main thread's event map.
    event_ids: HashSet<String>,
    range: Option<GcalRange>,
    filter: Option<String>,
}

/*
 * Threads
 *
 * These methods must *never* be executed in the main thread.
 */

fn format_utc(datetime: &glib::DateTime) -> String {
    datetime
        .to_utc()
        .and_then(|utc| utc.format("%Y%m%dT%H%M%SZ"))
        .map(String::from)
        .unwrap_or_default()
}

fn build_subscriber_filter(range: &GcalRange, filter: Option<&str>) -> String {
    // XXX: E-D-S ISO8601 parser is incomplete and doesn't accept the output of
    // g_date_time_format_iso8601().

    let start_str = format_utc(&range.start());
    let inclusive_range_end = range.end().add_seconds(-1.0).expect("range end is a valid date");
    let end_str = format_utc(&inclusive_range_end);

    match filter {
        Some(filter) => {
            format!("(and (occur-in-time-range? (make-time \"{start_str}\") (make-time \"{end_str}\")) {filter})")
        }
        None => format!("(occur-in-time-range? (make-time \"{start_str}\") (make-time \"{end_str}\"))"),
    }
}

/// Cached ids that start with `event_id` (C `g_str_has_prefix`), `event_id` itself only
/// when `include_exact` is set. These are the expanded instances of a recurring event.
fn event_ids_with_prefix<'a>(
    event_ids: impl IntoIterator<Item = &'a String>,
    event_id: &str,
    include_exact: bool,
) -> Vec<String> {
    event_ids
        .into_iter()
        .filter(|id| id.starts_with(event_id) && (include_exact || id.as_str() != event_id))
        .cloned()
        .collect()
}

/// Everything the worker needs from the monitor.
struct MonitorThreadData {
    /// Only upgraded in closures invoked on the main context.
    monitor: Arc<glib::SendWeakRef<GcalCalendarMonitor>>,
    calendar: eds::Handoff<GcalCalendar>,
    calendar_id: String,
    expand_recurrences: bool,
    shared: Arc<RwLock<Shared>>,
    messages: Arc<MessageQueue>,
    cancellable: Arc<Mutex<Option<gio::Cancellable>>>,
    thread_context: glib::MainContext,
    main_context: glib::MainContext,
}

/// The worker side of the monitor; lives on the worker thread only.
struct MonitorThread {
    monitor: Arc<glib::SendWeakRef<GcalCalendarMonitor>>,
    calendar: GcalCalendar,
    calendar_id: String,
    expand_recurrences: bool,
    shared: Arc<RwLock<Shared>>,
    cancellable: Arc<Mutex<Option<gio::Cancellable>>>,
    main_context: glib::MainContext,

    populated: Cell<bool>,
    events_to_add: RefCell<Option<Vec<GcalEvent>>>,
    view: RefCell<Option<eds::ECalClientView>>,
}

fn calendar_view_thread_func(data: MonitorThreadData) {
    let MonitorThreadData {
        monitor,
        calendar,
        calendar_id,
        expand_recurrences,
        shared,
        messages,
        cancellable,
        thread_context,
        main_context,
    } = data;

    run_message_loop(&thread_context, messages, move || {
        let thread = Rc::new(MonitorThread {
            monitor,
            calendar: calendar.into_inner(),
            calendar_id,
            expand_recurrences,
            shared,
            cancellable,
            main_context,
            populated: Cell::new(false),
            events_to_add: RefCell::new(None),
            view: RefCell::new(None),
        });

        move |event| thread.dispatch(event)
    });
}

impl MonitorThread {
    fn dispatch(self: &Rc<Self>, event: MonitorThreadEvent) {
        match event {
            MonitorThreadEvent::FilterUpdated | MonitorThreadEvent::RangeUpdated => {
                self.remove_view();
                self.create_view();
            }
            MonitorThreadEvent::CreateView => self.create_view(),
            MonitorThreadEvent::RemoveView => self.remove_view(),
            MonitorThreadEvent::Quit => self.remove_view(),
        }
    }

    fn cancellable(&self) -> Option<gio::Cancellable> {
        self.cancellable.lock().unwrap().clone()
    }

    fn is_cancelled(&self) -> bool {
        self.cancellable().is_some_and(|cancellable| cancellable.is_cancelled())
    }

    fn maybe_init_event_arrays(&self) {
        if self.populated.get() {
            return;
        }

        self.events_to_add.borrow_mut().get_or_insert_with(Vec::new);
    }

    /// Adds `events` to the pending initial load, or to `events_to_add` once populated.
    fn collect_events(&self, events: Vec<GcalEvent>, events_to_add: &mut Vec<GcalEvent>) {
        if !self.populated.get() {
            self.events_to_add.borrow_mut().get_or_insert_with(Vec::new).extend(events);
        } else {
            events_to_add.extend(events);
        }
    }

    /// Drops the pending events of `objects` from the initial load: the object's own event, and
    /// for a component without a recurrence id also its expanded instances.
    fn remove_pending_events(&self, objects: &[eds::ICalComponent]) {
        let mut pending = self.events_to_add.borrow_mut();
        let Some(pending) = pending.as_mut() else {
            return;
        };

        for icomponent in objects {
            let Some(id) = Self::new_component(icomponent).and_then(|ecomponent| ecomponent.get_id()) else {
                continue;
            };

            let base_id = format!("{}:{}", self.calendar_id, id.get_uid().unwrap_or_default());

            match id.get_rid().filter(|rid| !rid.is_empty()) {
                Some(rid) => {
                    let event_id = format!("{base_id}:{rid}");
                    pending.retain(|event| event.uid() != event_id);
                }
                None => {
                    let instance_prefix = format!("{base_id}:");
                    pending.retain(|event| event.uid() != base_id && !event.uid().starts_with(&instance_prefix));
                }
            }
        }
    }

    fn event_from_component(&self, ecomponent: &eds::ECalComponent) -> Result<GcalEvent, glib::Error> {
        GcalEvent::new(Some(&self.calendar), ecomponent)
    }

    /// `e_cal_component_new_from_icalcomponent (i_cal_component_clone (icomponent))`
    fn new_component(icomponent: &eds::ICalComponent) -> Option<eds::ECalComponent> {
        eds::ECalComponent::new_from_icalcomponent(icomponent.clone_()?)
    }

    /// `e_cal_client_generate_instances_for_object_sync()` with `client_instance_generated_cb`.
    fn generate_instances(
        &self,
        client: &eds::ECalClient,
        icomponent: &eds::ICalComponent,
        range_start_time: i64,
        range_end_time: i64,
    ) -> Vec<GcalEvent> {
        let cancellable = self.cancellable();
        let mut expanded_events = Vec::new();

        client.generate_instances_for_object_sync(
            icomponent,
            range_start_time,
            range_end_time,
            cancellable.as_ref(),
            |icomponent, _instance_start, _instance_end| {
                if cancellable.as_ref().is_some_and(|cancellable| cancellable.is_cancelled()) {
                    return false;
                }

                // C hands creation errors to the generator, which drops them
                if let Some(ecomponent) = Self::new_component(icomponent)
                    && let Ok(event) = self.event_from_component(&ecomponent)
                {
                    expanded_events.push(event);
                }

                true
            },
        );

        expanded_events
    }

    fn range_times(range: &GcalRange) -> (i64, i64) {
        (range.start().to_unix(), range.end().to_unix() - 1)
    }

    fn on_client_view_objects_added(&self, objects: &[eds::ICalComponent]) {
        let range = self.shared.read().unwrap().range.clone();

        self.maybe_init_event_arrays();

        let mut components_to_expand = Vec::new();
        let mut events_to_add = Vec::new();

        for icomponent in objects {
            if self.is_cancelled() {
                return;
            }

            if icomponent.get_uid().is_none() {
                continue;
            }

            if self.expand_recurrences {
                // Recurrent events will be processed later
                if eds::e_cal_util_component_has_recurrences(icomponent)
                    && !eds::e_cal_util_component_is_instance(icomponent)
                {
                    components_to_expand.push(icomponent.clone());
                    continue;
                }
            } else if eds::e_cal_util_component_is_instance(icomponent) {
                // When recurrence expansion is disabled, ignore detached recurrence instances
                // (components with a RECURRENCE-ID) returned by EDS so only the master
                // recurring component is processed.
                continue;
            }

            let Some(ecomponent) = Self::new_component(icomponent) else {
                continue;
            };

            match self.event_from_component(&ecomponent) {
                Ok(event) => self.collect_events(vec![event], &mut events_to_add),
                Err(error) => {
                    glib::g_warning!(G_LOG_DOMAIN, "Error creating event: {}", error.message());
                    continue;
                }
            }
        }

        // Recurrent events
        if !components_to_expand.is_empty()
            && let Some(range) = range
            && let Some(client) = self.calendar.client()
        {
            let (range_start_time, range_end_time) = Self::range_times(&range);

            // Generate the instances
            for icomponent in &components_to_expand {
                if self.is_cancelled() {
                    return;
                }

                let expanded_events = self.generate_instances(&client, icomponent, range_start_time, range_end_time);
                self.collect_events(expanded_events, &mut events_to_add);
            }
        }

        if !events_to_add.is_empty() {
            self.add_events_in_idle(events_to_add, true);
        }
    }

    fn on_client_view_objects_modified(&self, objects: &[eds::ICalComponent]) {
        // Before the initial load completed, a modified object replaces its pending events;
        // the events the timeline has from an earlier range are updated below
        if !self.populated.get() {
            self.remove_pending_events(objects);
            self.on_client_view_objects_added(objects);
        }

        let range = self.shared.read().unwrap().range.clone();
        let mut events_to_remove: HashSet<String> = HashSet::new();
        let mut components_to_expand = Vec::new();
        let mut events_to_update = Vec::new();

        for icomponent in objects {
            if icomponent.get_uid().is_none() {
                continue;
            }

            // Ignore modified detached recurrence instances when expansion is disabled
            if !self.expand_recurrences && eds::e_cal_util_component_is_instance(icomponent) {
                continue;
            }

            let Some(ecomponent) = Self::new_component(icomponent) else {
                continue;
            };

            let recurrence_main = self.expand_recurrences
                && eds::e_cal_util_component_has_recurrences(icomponent)
                && !eds::e_cal_util_component_is_instance(icomponent);

            // If the event has no recurrence id, it is either a main event, or a regular
            // non-recurring event. If we're receiving the 'objects-modified' signal because
            // this event went from recurring to non-recurring, the instances of the old
            // recurrency are still here. They need to be removed.
            if let Some(component_id) = ecomponent.get_id()
                && component_id.get_rid().is_none()
            {
                let event_id = format!("{}:{}", self.calendar_id, component_id.get_uid().unwrap_or_default());
                let shared = self.shared.read().unwrap();

                events_to_remove.extend(event_ids_with_prefix(&shared.event_ids, &event_id, recurrence_main));
            }

            // Recurrent events will be processed later
            if recurrence_main {
                components_to_expand.push(icomponent.clone());
                continue;
            }

            match self.event_from_component(&ecomponent) {
                Ok(event) => events_to_update.push(event),
                Err(error) => {
                    glib::g_warning!(G_LOG_DOMAIN, "Error creating event: {}", error.message());
                    continue;
                }
            }
        }

        // Recurrent events
        if !components_to_expand.is_empty()
            && let Some(range) = range
            && let Some(client) = self.calendar.client()
        {
            let (range_start_time, range_end_time) = Self::range_times(&range);
            let mut expanded_events = Vec::new();
            let mut events_to_add = Vec::new();

            // Generate the instances
            for icomponent in &components_to_expand {
                if self.is_cancelled() {
                    return;
                }

                expanded_events.extend(self.generate_instances(&client, icomponent, range_start_time, range_end_time));
            }

            {
                let shared = self.shared.read().unwrap();

                for event in expanded_events {
                    if self.is_cancelled() {
                        return;
                    }

                    let uid = event.uid();

                    if shared.event_ids.contains(uid.as_str()) {
                        events_to_remove.remove(uid.as_str());
                        events_to_update.push(event);
                    } else {
                        events_to_add.push(event);
                    }
                }
            }

            if !events_to_add.is_empty() {
                self.add_events_in_idle(events_to_add, true);
            }
        }

        if !events_to_update.is_empty() {
            self.update_events_in_idle(events_to_update);
        }

        // Now remove lingering events
        let event_ids_to_remove: Vec<String> = events_to_remove.into_iter().collect();
        if !event_ids_to_remove.is_empty() {
            self.remove_events_in_idle(event_ids_to_remove);
        }
    }

    fn on_client_view_objects_removed(&self, objects: &[eds::ECalComponentId]) {
        let mut event_ids = Vec::new();

        for component_id in objects {
            if self.is_cancelled() {
                return;
            }

            let uid = component_id.get_uid().unwrap_or_default();

            let event_id = match component_id.get_rid() {
                Some(rid) => format!("{}:{}:{}", self.calendar_id, uid, rid),
                None => {
                    let event_id = format!("{}:{}", self.calendar_id, uid);

                    // If this is the main component, remove the expanded recurrency instances
                    // as well.
                    let shared = self.shared.read().unwrap();
                    event_ids.extend(event_ids_with_prefix(&shared.event_ids, &event_id, false));

                    event_id
                }
            };

            event_ids.push(event_id);
        }

        if !event_ids.is_empty() {
            self.remove_events_in_idle(event_ids);
        }
    }

    fn on_client_view_complete(&self) {
        debug_assert!(!self.populated.get());

        let events_to_add = self.events_to_add.take();

        if let Some(events_to_add) = events_to_add {
            self.add_events_in_idle(events_to_add, false);
        }

        self.populated.set(true);

        self.set_complete_in_idle(true);

        glib::g_debug!(
            G_LOG_DOMAIN,
            "Finished initial loading of calendar '{}'",
            self.calendar.name().unwrap_or_default()
        );
    }

    fn create_view(self: &Rc<Self>) {
        let filter = {
            let shared = self.shared.read().unwrap();

            {
                let mut cancellable = self.cancellable.lock().unwrap();
                debug_assert!(cancellable.is_none());
                *cancellable = Some(gio::Cancellable::new());
            }

            let Some(range) = shared.range.as_ref() else {
                return;
            };

            build_subscriber_filter(range, shared.filter.as_deref())
        };

        if !self.calendar.visible() {
            return;
        }

        // Calendars that never connected (the tests' stub calendar) have no client
        let Some(client) = self.calendar.client() else {
            return;
        };

        let view = match client.get_view_sync(&filter, self.cancellable().as_ref()) {
            Ok(view) => view,
            Err(error) => {
                if !error.matches(gio::IOErrorEnum::Cancelled) {
                    glib::g_warning!(G_LOG_DOMAIN, "Error creating view: {}", error.message());
                }
                return;
            }
        };

        let weak = Rc::downgrade(self);
        view.connect_objects_added(move |_, objects| {
            if let Some(thread) = weak.upgrade() {
                thread.on_client_view_objects_added(objects);
            }
        });

        let weak = Rc::downgrade(self);
        view.connect_objects_modified(move |_, objects| {
            if let Some(thread) = weak.upgrade() {
                thread.on_client_view_objects_modified(objects);
            }
        });

        let weak = Rc::downgrade(self);
        view.connect_objects_removed(move |_, objects| {
            if let Some(thread) = weak.upgrade() {
                thread.on_client_view_objects_removed(objects);
            }
        });

        let weak = Rc::downgrade(self);
        view.connect_complete(move |_, _error| {
            if let Some(thread) = weak.upgrade() {
                thread.on_client_view_complete();
            }
        });

        if self.is_cancelled() {
            return;
        }

        glib::g_debug!(
            G_LOG_DOMAIN,
            "Starting ECalClientView for calendar '{}'",
            self.calendar.name().unwrap_or_default()
        );

        if let Err(error) = view.start() {
            glib::g_warning!(G_LOG_DOMAIN, "Error starting up view: {}", error.message());
            return;
        }

        self.view.replace(Some(view));

        self.set_complete_in_idle(false);
    }

    fn remove_view(&self) {
        self.cancellable.lock().unwrap().take();

        let Some(view) = self.view.borrow().clone() else {
            return;
        };

        glib::g_debug!(G_LOG_DOMAIN, "Tearing down view for calendar {}", self.calendar_id);

        if let Err(error) = view.stop() {
            glib::g_warning!(G_LOG_DOMAIN, "Error stopping view: {}", error.message());
            return;
        }

        self.view.replace(None);
        self.populated.set(false);
    }

    /// `g_main_context_invoke_full (main_context, G_PRIORITY_DEFAULT_IDLE, ...)`; `f` runs on
    /// the main thread if the monitor is still alive.
    fn invoke_on_main<F: FnOnce(&imp::GcalCalendarMonitor) + 'static>(&self, f: F) {
        let monitor = self.monitor.clone();
        let f = eds::Handoff::new(f);

        self.main_context.invoke_with_priority(glib::Priority::DEFAULT_IDLE, move || {
            let f = f.into_inner();

            if let Some(monitor) = monitor.upgrade() {
                f(monitor.imp());
            }
        });
    }

    /// `replace_known` is false for the initial load, which also brings events the timeline
    /// already has from an earlier range.
    fn add_events_in_idle(&self, events: Vec<GcalEvent>, replace_known: bool) {
        self.invoke_on_main(move |monitor| monitor.add_events_to_timeline_in_idle(events, replace_known));
    }

    fn update_events_in_idle(&self, events: Vec<GcalEvent>) {
        self.invoke_on_main(move |monitor| monitor.update_events_in_idle(events));
    }

    fn remove_events_in_idle(&self, event_ids: Vec<String>) {
        self.invoke_on_main(move |monitor| monitor.remove_events_from_timeline_in_idle(event_ids));
    }

    fn set_complete_in_idle(&self, complete: bool) {
        self.invoke_on_main(move |monitor| monitor.set_complete(complete));
    }
}

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::GcalCalendarMonitor)]
    pub struct GcalCalendarMonitor {
        #[property(get, set, construct_only, explicit_notify)]
        pub(super) calendar: OnceCell<GcalCalendar>,
        calendar_visible_handler: RefCell<Option<glib::SignalHandlerId>>,
        #[property(get, explicit_notify)]
        pub(super) complete: Cell<bool>,
        // Whether to expand recurrences into multiple instances
        #[property(get, set, construct_only, default = true)]
        pub(super) expand_recurrences: Cell<bool>,
        event_list: gio::ListStore,

        /// Main thread only; its keys are mirrored in `shared.event_ids`.
        pub(super) events: RefCell<HashMap<String, GcalEvent>>,
        pub(super) shared: Arc<RwLock<Shared>>,

        messages: Arc<MessageQueue>,
        cancellable: Arc<Mutex<Option<gio::Cancellable>>>,
        pub(super) thread: RefCell<Option<std::thread::JoinHandle<()>>>,
        thread_context: glib::MainContext,
        main_context: OnceCell<glib::MainContext>,
        main_thread: OnceLock<ThreadId>,
    }

    impl Default for GcalCalendarMonitor {
        fn default() -> Self {
            Self {
                calendar: OnceCell::new(),
                calendar_visible_handler: RefCell::new(None),
                complete: Cell::new(false),
                expand_recurrences: Cell::new(true),
                event_list: gio::ListStore::new::<GcalEvent>(),
                events: RefCell::default(),
                shared: Arc::default(),
                messages: Arc::default(),
                cancellable: Arc::default(),
                thread: RefCell::new(None),
                thread_context: glib::MainContext::new(),
                main_context: OnceCell::new(),
                main_thread: OnceLock::new(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalCalendarMonitor {
        const NAME: &'static str = "GcalCalendarMonitor";
        type Type = super::GcalCalendarMonitor;
        type ParentType = glib::Object;
        type Interfaces = (gio::ListModel,);
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalCalendarMonitor {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            let _ = self.main_thread.set(std::thread::current().id());
            let _ = self.main_context.set(glib::MainContext::ref_thread_default());

            self.event_list.connect_items_changed(glib::clone!(
                #[weak]
                obj,
                move |_, position, removed, added| obj.items_changed(position, removed, added)
            ));

            if let Some(calendar) = self.calendar.get() {
                let handler = calendar.connect_notify_local(
                    Some("visible"),
                    glib::clone!(
                        #[weak]
                        obj,
                        move |calendar, _| obj.imp().on_calendar_visible_changed(calendar)
                    ),
                );
                self.calendar_visible_handler.replace(Some(handler));
            }
        }

        fn dispose(&self) {
            self.cancel();
            self.notify_view_thread(MonitorThreadEvent::Quit);

            if let Some(thread) = self.thread.take()
                && thread.join().is_err()
            {
                glib::g_critical!(G_LOG_DOMAIN, "The calendar monitor thread panicked");
            }

            self.remove_all_events();

            self.cancellable.lock().unwrap().take();

            if let (Some(handler), Some(calendar)) = (self.calendar_visible_handler.take(), self.calendar.get()) {
                calendar.disconnect(handler);
            }
        }
    }

    /*
     * GListModel interface
     */

    impl ListModelImpl for GcalCalendarMonitor {
        fn item_type(&self) -> glib::Type {
            GcalEvent::static_type()
        }

        fn n_items(&self) -> u32 {
            self.event_list.n_items()
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            self.event_list.item(position)
        }
    }

    impl GcalCalendarMonitor {
        /// `g_assert (GCAL_IS_MAIN_THREAD ())`. Tests run off the process main thread, so this
        /// checks the thread that built the monitor.
        fn debug_assert_main_thread(&self) {
            debug_assert_eq!(self.main_thread.get(), Some(&std::thread::current().id()));
        }

        /// Removes `events` from the list with a single "items-changed".
        fn remove_from_list(&self, events: &[GcalEvent]) {
            let events: HashSet<&GcalEvent> = events.iter().collect();
            let items: Vec<GcalEvent> = self.event_list.iter::<GcalEvent>().map_while(Result::ok).collect();

            let first = items.iter().position(|event| events.contains(event));
            let last = items.iter().rposition(|event| events.contains(event));

            if let (Some(first), Some(last)) = (first, last) {
                let kept: Vec<GcalEvent> =
                    items[first..=last].iter().filter(|event| !events.contains(event)).cloned().collect();

                self.event_list.splice(first as u32, (last - first + 1) as u32, &kept);
            }
        }

        pub(super) fn calendar(&self) -> &GcalCalendar {
            self.calendar.get().expect("GcalCalendarMonitor needs a calendar")
        }

        /// `g_cancellable_cancel (self->cancellable)`
        pub(super) fn cancel(&self) {
            let cancellable = self.cancellable.lock().unwrap().clone();

            if let Some(cancellable) = cancellable {
                cancellable.cancel();
            }
        }

        /*
         * Auxiliary methods
         */

        pub(super) fn notify_view_thread(&self, event: MonitorThreadEvent) {
            self.debug_assert_main_thread();

            self.messages.push(event);
        }

        pub(super) fn maybe_spawn_view_thread(&self) {
            self.debug_assert_main_thread();

            if self.thread.borrow().is_some() || self.shared.read().unwrap().range.is_none() {
                return;
            }

            let calendar = self.calendar().clone();
            let calendar_id = calendar.id().to_string();
            let thread_name = format!("GcalCalendarMonitor ({calendar_id})");

            let data = MonitorThreadData {
                monitor: Arc::new(self.obj().downgrade().into()),
                calendar: eds::Handoff::new(calendar),
                calendar_id,
                expand_recurrences: self.expand_recurrences.get(),
                shared: self.shared.clone(),
                messages: self.messages.clone(),
                cancellable: self.cancellable.clone(),
                thread_context: self.thread_context.clone(),
                main_context: self.main_context.get().expect("GcalCalendarMonitor was not constructed").clone(),
            };

            let thread = std::thread::Builder::new()
                .name(thread_name.clone())
                .spawn(move || calendar_view_thread_func(data))
                .expect("failed to spawn the calendar monitor thread");

            self.thread.replace(Some(thread));

            glib::g_debug!(G_LOG_DOMAIN, "Spawning thread {}", thread_name);
        }

        pub(super) fn remove_events_outside_range(&self, range: &GcalRange) {
            self.debug_assert_main_thread();

            let expand_recurrences = self.expand_recurrences.get();
            let mut events_to_remove = Vec::new();

            {
                let mut shared = self.shared.write().unwrap();

                self.events.borrow_mut().retain(|event_id, event| {
                    if !expand_recurrences && event.has_recurrence() {
                        return true;
                    }

                    if range.calculate_overlap(&event.range()).0 != GcalRangeOverlap::NoOverlap {
                        return true;
                    }

                    shared.event_ids.remove(event_id);
                    events_to_remove.push(event.clone());
                    false
                });
            }

            self.remove_from_list(&events_to_remove);
        }

        pub(super) fn remove_all_events(&self) {
            self.debug_assert_main_thread();

            let events = {
                let mut shared = self.shared.write().unwrap();
                shared.event_ids.clear();
                self.events.take()
            };

            if self.event_list.n_items() > 0 {
                self.event_list.remove_all();
            }

            drop(events);
        }

        pub(super) fn set_complete(&self, complete: bool) {
            self.debug_assert_main_thread();

            if self.complete.get() == complete {
                return;
            }

            self.complete.set(complete);
            self.obj().notify("complete");
        }

        /*
         * Callbacks
         */

        pub(super) fn add_events_to_timeline_in_idle(&self, events: Vec<GcalEvent>, replace_known: bool) {
            self.debug_assert_main_thread();

            let mut events_to_add: Vec<GcalEvent> = Vec::new();
            let mut old_events = Vec::new();

            {
                let mut shared = self.shared.write().unwrap();
                let mut cached_events = self.events.borrow_mut();

                for event in events {
                    let uid = event.uid().to_string();

                    let Some(cached_event) = cached_events.get_mut(&uid) else {
                        shared.event_ids.insert(uid.clone());
                        cached_events.insert(uid, event.clone());
                        events_to_add.push(event);
                        continue;
                    };

                    // EDS reports a detached instance ("Only This Event") with objects-added
                    // under the id of the generated instance it replaces
                    if !replace_known {
                        continue;
                    }

                    let old_event = std::mem::replace(cached_event, event.clone());
                    match events_to_add.iter().position(|e| e.uid() == uid) {
                        Some(index) => events_to_add[index] = event,
                        None => {
                            old_events.push(old_event);
                            events_to_add.push(event);
                        }
                    }
                }
            }

            self.remove_from_list(&old_events);

            if !events_to_add.is_empty() {
                self.event_list.extend_from_slice(&events_to_add);
            }
        }

        pub(super) fn update_events_in_idle(&self, events: Vec<GcalEvent>) {
            self.debug_assert_main_thread();

            let mut old_events = Vec::new();
            let mut new_events = Vec::new();

            {
                let mut cached_events = self.events.borrow_mut();

                for event in events {
                    let uid = event.uid();
                    let Some(cached_event) = cached_events.get_mut(uid.as_str()) else {
                        continue;
                    };

                    // One batch can bring several versions of an event
                    let old_event = std::mem::replace(cached_event, event.clone());
                    match new_events.iter().position(|e: &GcalEvent| e.uid() == uid) {
                        Some(index) => new_events[index] = event,
                        None => {
                            old_events.push(old_event);
                            new_events.push(event);
                        }
                    }
                }
            }

            if !new_events.is_empty() {
                self.remove_from_list(&old_events);
                self.event_list.extend_from_slice(&new_events);
            }
        }

        pub(super) fn remove_events_from_timeline_in_idle(&self, event_ids: Vec<String>) {
            self.debug_assert_main_thread();

            let mut events_to_remove = Vec::new();

            {
                let mut shared = self.shared.write().unwrap();
                let mut cached_events = self.events.borrow_mut();

                for event_id in &event_ids {
                    // Keep the event alive until the listener process it
                    if let Some(event) = cached_events.remove(event_id) {
                        shared.event_ids.remove(event_id);
                        events_to_remove.push(event);
                    }
                }
            }

            self.remove_from_list(&events_to_remove);
        }

        fn on_calendar_visible_changed(&self, calendar: &GcalCalendar) {
            if calendar.visible() {
                self.notify_view_thread(MonitorThreadEvent::CreateView);
            } else {
                self.remove_all_events();
                self.notify_view_thread(MonitorThreadEvent::RemoveView);
            }
        }
    }
}

glib::wrapper! {
    /// `GListModel` of the `GcalEvent`s of one calendar in the current range.
    pub struct GcalCalendarMonitor(ObjectSubclass<imp::GcalCalendarMonitor>)
        @implements gio::ListModel;
}

impl GcalCalendarMonitor {
    pub fn new(calendar: &GcalCalendar) -> GcalCalendarMonitor {
        glib::Object::builder().property("calendar", calendar).build()
    }

    /// Updates the range of the monitor. This usually will result in the monitor creating a
    /// new view, and gathering the events from the events server. `None` clears the range
    /// (the timeline passes its augmented range, which may be unset).
    pub fn set_range(&self, range: Option<&GcalRange>) {
        let imp = self.imp();

        {
            let mut shared = imp.shared.write().unwrap();

            let range_changed = match (shared.range.as_ref(), range) {
                (Some(current), Some(range)) => current.calculate_overlap(range).0 != GcalRangeOverlap::Equal,
                _ => true,
            };

            if !range_changed {
                return;
            }

            shared.range = range.cloned();
        }

        imp.maybe_spawn_view_thread();

        match range {
            Some(range) => imp.remove_events_outside_range(range),
            None => imp.remove_all_events(),
        }

        imp.cancel();

        if imp.calendar().visible() {
            imp.notify_view_thread(MonitorThreadEvent::RangeUpdated);
        }
    }

    pub fn cached_event(&self, event_id: &str) -> Option<GcalEvent> {
        self.imp().events.borrow().get(event_id).cloned()
    }

    pub fn set_filter(&self, filter: Option<&str>) {
        let imp = self.imp();

        imp.shared.write().unwrap().filter = filter.map(str::to_owned);

        imp.remove_all_events();

        if imp.calendar().visible() {
            imp.notify_view_thread(MonitorThreadEvent::FilterUpdated);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::range::GcalRangeType;
    use std::time::Duration;

    fn date_time(text: &str) -> glib::DateTime {
        glib::DateTime::from_iso8601(text, None).unwrap()
    }

    fn range(start: &str, end: &str) -> GcalRange {
        GcalRange::new(&date_time(start), &date_time(end), GcalRangeType::Default).unwrap()
    }

    #[test]
    fn subscriber_filter_uses_utc_and_an_inclusive_end() {
        crate::testing::init();

        let range = range("2024-01-10T00:00:00+02:00", "2024-01-11T00:00:00+02:00");

        assert_eq!(
            build_subscriber_filter(&range, None),
            "(occur-in-time-range? (make-time \"20240109T220000Z\") (make-time \"20240110T215959Z\"))"
        );
        assert_eq!(
            build_subscriber_filter(&range, Some("(contains? \"summary\" \"kiwi\")")),
            "(and (occur-in-time-range? (make-time \"20240109T220000Z\") (make-time \"20240110T215959Z\")) \
             (contains? \"summary\" \"kiwi\"))"
        );
    }

    #[test]
    fn event_ids_with_prefix_finds_expanded_instances() {
        let ids: HashSet<String> = ["cal:uid", "cal:uid:20240101T000000Z", "cal:other", "other:uid"]
            .into_iter()
            .map(String::from)
            .collect();

        let mut found = event_ids_with_prefix(&ids, "cal:uid", false);
        found.sort();
        assert_eq!(found, ["cal:uid:20240101T000000Z"]);

        let mut found = event_ids_with_prefix(&ids, "cal:uid", true);
        found.sort();
        assert_eq!(found, ["cal:uid", "cal:uid:20240101T000000Z"]);

        // C matches with g_str_has_prefix, so a uid that extends another one matches too
        let ids: HashSet<String> = ["cal:uid2".to_string()].into_iter().collect();
        assert_eq!(event_ids_with_prefix(&ids, "cal:uid", false), ["cal:uid2"]);
    }

    #[test]
    fn message_loop_handles_messages_in_order_until_quit() {
        crate::testing::init();

        let messages = Arc::new(MessageQueue::default());
        let handled = Arc::new(Mutex::new(Vec::new()));

        // Queued before the thread runs, as when the calendar changes before a range is set
        messages.push(MonitorThreadEvent::CreateView);

        let thread = std::thread::spawn({
            let messages = messages.clone();
            let handled = handled.clone();
            move || {
                let context = glib::MainContext::new();
                run_message_loop(&context, messages, move || move |event| handled.lock().unwrap().push(event));
            }
        });

        std::thread::sleep(Duration::from_millis(50));
        messages.push(MonitorThreadEvent::RangeUpdated);
        messages.push(MonitorThreadEvent::RemoveView);
        std::thread::sleep(Duration::from_millis(50));
        messages.push(MonitorThreadEvent::FilterUpdated);
        messages.push(MonitorThreadEvent::Quit);
        // Not handled: the loop stopped at Quit
        messages.push(MonitorThreadEvent::CreateView);

        thread.join().unwrap();

        assert_eq!(
            *handled.lock().unwrap(),
            [
                MonitorThreadEvent::CreateView,
                MonitorThreadEvent::RangeUpdated,
                MonitorThreadEvent::RemoveView,
                MonitorThreadEvent::FilterUpdated,
                MonitorThreadEvent::Quit,
            ]
        );
    }

    fn stub_calendar() -> GcalCalendar {
        crate::core::calendar::tests::stub_calendar("stub")
    }

    // Port of test_calendar_monitor_expand_recurrences (tests/test-search.c)
    #[test]
    fn expand_recurrences() {
        crate::testing::init();

        let calendar = stub_calendar();

        let monitor = GcalCalendarMonitor::new(&calendar);
        assert!(monitor.expand_recurrences());

        let monitor_no_recur: GcalCalendarMonitor = glib::Object::builder()
            .property("calendar", &calendar)
            .property("expand-recurrences", false)
            .build();
        assert!(!monitor_no_recur.expand_recurrences());
    }

    #[test]
    fn list_model_follows_the_events() {
        crate::testing::init();

        let calendar = stub_calendar();
        let monitor = GcalCalendarMonitor::new(&calendar);
        let imp = monitor.imp();

        let changes = std::rc::Rc::new(RefCell::new(Vec::new()));
        monitor.connect_items_changed({
            let changes = changes.clone();
            move |_, position, removed, added| changes.borrow_mut().push((position, removed, added))
        });

        let event = |uid: &str| {
            let component = eds::ECalComponent::new_from_string(&format!(
                "BEGIN:VEVENT\nUID:{uid}\nDTSTART:20260331T000000Z\nDTEND:20260331T030000Z\nEND:VEVENT\n"
            ));
            GcalEvent::new(Some(&calendar), &component.expect("a valid event")).unwrap()
        };
        let items = || monitor.iter::<GcalEvent>().map(Result::unwrap).collect::<Vec<_>>();

        let [a, b, c, d] = ["a", "b", "c", "d"].map(event);
        imp.add_events_to_timeline_in_idle(vec![a.clone(), b.clone(), c.clone(), d.clone()], false);
        assert_eq!(items(), [a.clone(), b.clone(), c.clone(), d.clone()]);
        assert_eq!(changes.take(), [(0, 0, 4)]);

        // A known event is ignored
        imp.add_events_to_timeline_in_idle(vec![event("b")], false);
        assert_eq!(items(), [a.clone(), b.clone(), c.clone(), d.clone()]);
        assert_eq!(changes.take(), []);

        // An updated one moves to the end
        let new_b = event("b");
        imp.update_events_in_idle(vec![new_b.clone()]);
        assert_eq!(items(), [a.clone(), c.clone(), d.clone(), new_b.clone()]);
        assert_eq!(changes.take(), [(1, 1, 0), (3, 0, 1)]);

        // Updated twice at once, only the last version stays
        let newer_b = event("b");
        imp.update_events_in_idle(vec![event("b"), newer_b.clone()]);
        assert_eq!(items(), [a.clone(), c.clone(), d.clone(), newer_b.clone()]);
        assert_eq!(changes.take(), [(3, 1, 0), (3, 0, 1)]);

        // One change, although the event between the removed ones stays
        imp.remove_events_from_timeline_in_idle(vec![d.uid().into(), a.uid().into(), "unknown".into()]);
        assert_eq!(items(), [c.clone(), newer_b.clone()]);
        assert_eq!(changes.take(), [(0, 3, 1)]);

        imp.remove_all_events();
        assert_eq!(monitor.n_items(), 0);
        assert_eq!(changes.take(), [(0, 2, 0)]);

        imp.remove_all_events();
        assert_eq!(changes.take(), []);
    }

    #[test]
    fn set_range_spawns_the_thread_and_dispose_joins_it() {
        crate::testing::init();

        let calendar = stub_calendar();
        let monitor = GcalCalendarMonitor::new(&calendar);

        monitor.set_range(Some(&range("2024-01-01T00:00:00Z", "2024-02-01T00:00:00Z")));
        assert!(monitor.imp().thread.borrow().is_some());

        monitor.set_filter(Some("(contains? \"summary\" \"kiwi\")"));
        monitor.set_range(None);

        assert_eq!(monitor.n_items(), 0);
        assert!(!monitor.complete());
        assert!(monitor.cached_event("stub:uid").is_none());

        // Dispose cancels, sends Quit and joins the thread
        let weak = monitor.downgrade();
        drop(monitor);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    #[ignore = "needs evolution-data-server: runs isolated in tests/eds.rs"]
    fn monitor_completes_on_a_visible_calendar() {
        crate::testing::init();

        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let calendar = context
                    .block_on(async {
                        let registry = eds::ESourceRegistry::new_sync(None).unwrap().unwrap();
                        let source = registry
                            .list_enabled(Some("Calendar"))
                            .into_iter()
                            .find(|source| {
                                source.get_extension::<eds::ESourceSelectable>("Calendar").get_selected()
                            })
                            .expect("a visible calendar");
                        GcalCalendar::new(&source, None).await
                    })
                    .unwrap();

                let monitor = GcalCalendarMonitor::new(&calendar);

                // A day without events, so no GcalEvent is built
                monitor.set_range(Some(&range("1900-01-01T00:00:00Z", "1900-01-02T00:00:00Z")));

                let deadline = std::time::Instant::now() + Duration::from_secs(30);
                while !monitor.complete() && std::time::Instant::now() < deadline {
                    if !context.iteration(false) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
                assert!(monitor.complete());
                assert_eq!(monitor.n_items(), 0);

                // A new range restarts the view
                monitor.set_range(Some(&range("1900-02-01T00:00:00Z", "1900-02-02T00:00:00Z")));
                let deadline = std::time::Instant::now() + Duration::from_secs(30);
                while !monitor.complete() && std::time::Instant::now() < deadline {
                    if !context.iteration(false) {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }

                let weak = monitor.downgrade();
                drop(monitor);
                assert!(weak.upgrade().is_none());
            })
            .unwrap();
    }
}
