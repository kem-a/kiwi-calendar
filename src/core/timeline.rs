// gcal-timeline.c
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

// `gcal_timeline_get_events_at_range` is declared in gcal-timeline.h but never defined in C,
// so it is left out.
//
// The GTK list models are created with `glib::Object` builders instead of their `new()`
// constructors, which assert that GTK was initialized: the timeline needs no display.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

use eds::prelude::*;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::core::calendar_monitor::GcalCalendarMonitor;
use crate::core::event::GcalEvent;
use crate::core::range::{GcalRange, GcalRangeOverlap};
use crate::core::timeline_subscriber::{GcalTimelineSubscriber, GcalTimelineSubscriberExt};

const G_LOG_DOMAIN: &str = "GcalTimeline";

/*
 * SubscriberData
 */

struct SubscriberData {
    range: Rc<RefCell<Option<GcalRange>>>,
    events: gtk::FilterListModel,
    sorted_events: gtk::SortListModel,
    range_changed_handler: Option<glib::SignalHandlerId>,
}

impl Drop for SubscriberData {
    fn drop(&mut self) {
        self.events.set_model(None::<&gio::ListModel>);
    }
}

fn event_in_subscriber_range_func(item: &glib::Object, range: Option<&GcalRange>, expand_recurrences: bool) -> bool {
    let event = item.downcast_ref::<GcalEvent>().expect("GcalTimeline only holds GcalEvents");

    let Some(range) = range else {
        return false;
    };

    if !expand_recurrences && event.has_recurrence() {
        return true;
    }

    event.overlaps(range)
}

fn compare_events_by_length(event_a: &GcalEvent, event_b: &GcalEvent) -> Ordering {
    let length_a = event_a.date_end().to_unix() - event_a.date_start().to_unix();
    let length_b = event_b.date_end().to_unix() - event_b.date_start().to_unix();

    length_b.cmp(&length_a)
}

fn compare_events_cb(event_a: &GcalEvent, event_b: &GcalEvent) -> Ordering {
    event_b
        .is_multiday()
        .cmp(&event_a.is_multiday())
        .then_with(|| event_a.date_start().cmp(&event_b.date_start()))
        .then_with(|| compare_events_by_length(event_a, event_b))
        .then_with(|| {
            let icaltime_a = event_a.component().get_last_modified();
            let icaltime_b = event_b.component().get_last_modified();

            match (icaltime_a, icaltime_b) {
                (Some(icaltime_a), Some(icaltime_b)) => icaltime_b.compare(&icaltime_a).cmp(&0),
                _ => Ordering::Equal,
            }
        })
}

/*
 * Auxiliary methods
 */

/// `G_APPROX_VALUE (a, b, DBL_EPSILON)`
fn approx_value(a: f64, b: f64) -> bool {
    (if a > b { a - b } else { b - a }) < f64::EPSILON
}

/// Grows `range` by half its length times `augmentation_factor` on each side. `None` when
/// the result is out of the supported dates (C gets NULL there).
fn augment_range(range: &GcalRange, augmentation_factor: f64) -> Option<GcalRange> {
    debug_assert!(augmentation_factor >= 1.0 || approx_value(augmentation_factor, 1.0));

    if approx_value(augmentation_factor, 1.0) {
        return Some(range.clone());
    }

    let range_start = range.start();
    let range_end = range.end();

    let timespan = range_end.difference(&range_start).0;
    debug_assert!(timespan > 0);

    let offset = ((timespan / 2) as f64 * augmentation_factor) as i64;

    GcalRange::new_take(
        range_start.add(glib::TimeSpan(-offset)).ok()?,
        range_end.add(glib::TimeSpan(offset)).ok()?,
        range.range_type(),
    )
}

/// The ranges `update_range` settles on.
#[derive(Debug)]
struct RangeUpdate {
    range: Option<GcalRange>,
    augmented_range: Option<GcalRange>,
    /// Whether the calendar monitors need the new augmented range.
    range_changed: bool,
}

/// The decision of `update_range` for the given current ranges and subscriber ranges.
fn next_ranges(
    range: Option<&GcalRange>,
    augmented_range: Option<&GcalRange>,
    subscriber_ranges: &[GcalRange],
    augmentation_factor: f64,
) -> RangeUpdate {
    let unchanged = || RangeUpdate {
        range: range.cloned(),
        augmented_range: augmented_range.cloned(),
        range_changed: false,
    };

    let Some((first, others)) = subscriber_ranges.split_first() else {
        return match range {
            Some(_) => RangeUpdate {
                range: None,
                augmented_range: None,
                range_changed: true,
            },
            None => unchanged(),
        };
    };

    let new_range = others.iter().fold(first.clone(), |new_range, subscriber_range| {
        subscriber_range.union(&new_range).expect("the union of valid ranges is valid")
    });

    if range.is_some_and(|range| range.compare(&new_range) == 0) {
        return unchanged();
    }

    let augmented_range = match augmented_range {
        Some(augmented_range) => match new_range.calculate_overlap(augmented_range).0 {
            GcalRangeOverlap::NoOverlap | GcalRangeOverlap::Intersects | GcalRangeOverlap::Superset => None,
            GcalRangeOverlap::Subset | GcalRangeOverlap::Equal => Some(augmented_range.clone()),
        },
        None => None,
    };

    match augmented_range {
        Some(augmented_range) => RangeUpdate {
            range: Some(new_range),
            augmented_range: Some(augmented_range),
            range_changed: false,
        },
        None => RangeUpdate {
            augmented_range: augment_range(&new_range, augmentation_factor),
            range: Some(new_range),
            range_changed: true,
        },
    }
}

/// How a subscriber's filter changes when its range goes from `old_range` to `new_range`.
fn subscriber_filter_change(new_range: &GcalRange, old_range: &GcalRange) -> Option<gtk::FilterChange> {
    match new_range.calculate_overlap(old_range).0 {
        GcalRangeOverlap::NoOverlap | GcalRangeOverlap::Intersects => Some(gtk::FilterChange::Different),
        GcalRangeOverlap::Subset => Some(gtk::FilterChange::MoreStrict),
        // No need to refilter
        GcalRangeOverlap::Equal => None,
        GcalRangeOverlap::Superset => Some(gtk::FilterChange::LessStrict),
    }
}

mod imp {
    use super::*;

    pub struct GcalTimeline {
        pub(super) augmentation_factor: Cell<f64>,

        update_range_idle: RefCell<Option<glib::JoinHandle<()>>>,
        pub(super) range: RefCell<Option<GcalRange>>,
        pub(super) augmented_range: RefCell<Option<GcalRange>>,

        pub(super) filter: RefCell<Option<String>>,

        pub(super) calendars: RefCell<HashMap<GcalCalendar, GcalCalendarMonitor>>,
        pub(super) complete: Cell<bool>,
        pub(super) expand_recurrences: Cell<bool>,

        pub(super) calendar_monitors: gio::ListStore,
        events_model: gtk::FlattenListModel,

        pub(super) subscribers: RefCell<HashMap<GcalTimelineSubscriber, SubscriberData>>,
    }

    impl Default for GcalTimeline {
        fn default() -> Self {
            let calendar_monitors = gio::ListStore::new::<GcalCalendarMonitor>();
            let events_model = glib::Object::builder().property("model", &calendar_monitors).build();

            Self {
                augmentation_factor: Cell::new(1.0),
                update_range_idle: RefCell::new(None),
                range: RefCell::new(None),
                augmented_range: RefCell::new(None),
                filter: RefCell::new(None),
                calendars: RefCell::default(),
                complete: Cell::new(false),
                expand_recurrences: Cell::new(true),
                calendar_monitors,
                events_model,
                subscribers: RefCell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalTimeline {
        const NAME: &'static str = "GcalTimeline";
        type Type = super::GcalTimeline;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalTimeline {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // Whether all calendars in this timeline are completed.
                    glib::ParamSpecBoolean::builder("complete")
                        .nick("Complete")
                        .blurb("Complete")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    // Whether to expand recurrences into multiple instances.
                    glib::ParamSpecBoolean::builder("expand-recurrences")
                        .nick("Expand recurrences")
                        .blurb("Expand recurrences")
                        .default_value(true)
                        .construct_only()
                        .build(),
                    // The search filter.
                    glib::ParamSpecString::builder("filter")
                        .nick("Filter")
                        .blurb("Filter")
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "complete" => self.complete.get().to_value(),
                "expand-recurrences" => self.expand_recurrences.get().to_value(),
                "filter" => self.filter.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "expand-recurrences" => self.expand_recurrences.set(value.get().unwrap()),
                "filter" => self.obj().set_filter(value.get::<Option<String>>().unwrap().as_deref()),
                _ => unreachable!(),
            }
        }

        fn dispose(&self) {
            if let Some(update_range_idle) = self.update_range_idle.take() {
                update_range_idle.abort();
            }

            for (subscriber, mut data) in self.subscribers.take() {
                if let Some(handler) = data.range_changed_handler.take() {
                    subscriber.disconnect(handler);
                }
            }

            self.calendars.take();
        }
    }

    impl GcalTimeline {
        pub(super) fn subscriber_data_new(&self, subscriber: &GcalTimelineSubscriber) -> SubscriberData {
            let range = Rc::new(RefCell::new(Some(subscriber.range())));
            let expand_recurrences = self.expand_recurrences.get();

            let filter = glib::Object::new::<gtk::CustomFilter>();
            filter.set_filter_func({
                let range = range.clone();
                move |item| event_in_subscriber_range_func(item, range.borrow().as_ref(), expand_recurrences)
            });

            let sorter = glib::Object::new::<gtk::CustomSorter>();
            sorter.set_sort_func(|a, b| {
                let event_a = a.downcast_ref::<GcalEvent>().expect("GcalTimeline only holds GcalEvents");
                let event_b = b.downcast_ref::<GcalEvent>().expect("GcalTimeline only holds GcalEvents");

                compare_events_cb(event_a, event_b).into()
            });

            let events: gtk::FilterListModel = glib::Object::builder()
                .property("model", &self.events_model)
                .property("filter", &filter)
                .build();
            let sorted_events = glib::Object::builder()
                .property("model", &events)
                .property("sorter", &sorter)
                .build();

            SubscriberData {
                range,
                events,
                sorted_events,
                range_changed_handler: None,
            }
        }

        pub(super) fn update_completed_calendars(&self) {
            let was_complete = self.complete.get();
            let is_complete = self
                .calendars
                .borrow()
                .iter()
                .filter(|(calendar, _)| calendar.visible())
                .all(|(_, calendar_monitor)| calendar_monitor.is_complete());

            if was_complete != is_complete {
                self.complete.set(is_complete);
                self.obj().notify("complete");
            }
        }

        pub(super) fn update_range(&self) {
            let subscribers: Vec<GcalTimelineSubscriber> = self.subscribers.borrow().keys().cloned().collect();
            let subscriber_ranges: Vec<GcalRange> = subscribers.iter().map(|subscriber| subscriber.range()).collect();

            let update = next_ranges(
                self.range.borrow().as_ref(),
                self.augmented_range.borrow().as_ref(),
                &subscriber_ranges,
                self.augmentation_factor.get(),
            );

            self.range.replace(update.range);
            self.augmented_range.replace(update.augmented_range.clone());

            if update.range_changed {
                let monitors: Vec<GcalCalendarMonitor> = self.calendars.borrow().values().cloned().collect();

                for monitor in monitors {
                    monitor.set_range(update.augmented_range.as_ref());
                }
            }
        }

        pub(super) fn update_subscriber_range(&self, subscriber: &GcalTimelineSubscriber) {
            let Some((data_range, filter)) = self
                .subscribers
                .borrow()
                .get(subscriber)
                .map(|data| (data.range.clone(), data.events.filter()))
            else {
                return;
            };

            let new_range = subscriber.range();
            let old_range = data_range.replace(Some(new_range.clone())).expect("subscribers always have a range");
            let filter = filter.expect("subscriber models always have a filter");

            if let Some(change) = subscriber_filter_change(&new_range, &old_range) {
                filter.changed(change);
            }
        }

        pub(super) fn update_calendar_monitor_filters(&self) {
            let filter = self.filter.borrow().clone();
            let monitors: Vec<GcalCalendarMonitor> = self.calendars.borrow().values().cloned().collect();

            for monitor in monitors {
                monitor.set_filter(filter.as_deref());
            }
        }

        /*
         * Callbacks
         */

        pub(super) fn on_subscriber_range_changed(&self, subscriber: &GcalTimelineSubscriber) {
            self.update_subscriber_range(subscriber);

            if self.update_range_idle.borrow().is_some() {
                return;
            }

            // g_idle_add(), on the thread-default context so tests can run their own
            let timeline = self.obj().downgrade();
            let update_range_idle = glib::MainContext::ref_thread_default().spawn_local_with_priority(
                glib::Priority::DEFAULT_IDLE,
                async move {
                    if let Some(timeline) = timeline.upgrade() {
                        timeline.imp().update_range();
                        timeline.imp().update_range_idle.take();
                    }
                },
            );

            self.update_range_idle.replace(Some(update_range_idle));
        }
    }
}

glib::wrapper! {
    pub struct GcalTimeline(ObjectSubclass<imp::GcalTimeline>);
}

impl Default for GcalTimeline {
    fn default() -> Self {
        Self::new()
    }
}

impl GcalTimeline {
    pub fn new() -> GcalTimeline {
        glib::Object::new()
    }

    /// Creates a timeline that augments its ranges by `augmentation_factor`.
    pub fn new_augmented(augmentation_factor: f64) -> GcalTimeline {
        let timeline = Self::new();
        timeline.imp().augmentation_factor.set(augmentation_factor);
        timeline
    }

    /// Adds `calendar`, whose events in the range then reach the subscribers.
    pub fn add_calendar(&self, calendar: &GcalCalendar) {
        let imp = self.imp();

        if imp.calendars.borrow().contains_key(calendar) {
            return;
        }

        let monitor: GcalCalendarMonitor = glib::Object::builder()
            .property("calendar", calendar)
            .property("expand-recurrences", imp.expand_recurrences.get())
            .build();
        monitor.connect_notify_local(
            Some("complete"),
            glib::clone!(
                #[weak(rename_to = timeline)]
                self,
                move |_, _| timeline.imp().update_completed_calendars()
            ),
        );
        imp.calendars.borrow_mut().insert(calendar.clone(), monitor.clone());
        imp.calendar_monitors.append(&monitor);

        let augmented_range = imp.augmented_range.borrow().clone();
        if let Some(augmented_range) = augmented_range {
            monitor.set_range(Some(&augmented_range));
        }

        imp.update_completed_calendars();
    }

    pub fn remove_calendar(&self, calendar: &GcalCalendar) {
        let imp = self.imp();

        let calendar_monitor = imp.calendars.borrow_mut().remove(calendar);

        if let Some(calendar_monitor) = calendar_monitor {
            if let Some(position) = imp.calendar_monitors.find(&calendar_monitor) {
                imp.calendar_monitors.remove(position);
            }

            imp.update_completed_calendars();
        }
    }

    pub fn add_subscriber(&self, subscriber: &impl IsA<GcalTimelineSubscriber>) {
        let imp = self.imp();
        let subscriber = subscriber.upcast_ref::<GcalTimelineSubscriber>();

        if imp.subscribers.borrow().contains_key(subscriber) {
            return;
        }

        glib::g_debug!(
            G_LOG_DOMAIN,
            "Adding subscriber {} to timeline {:p}",
            subscriber.type_().name(),
            self.as_ptr()
        );

        let mut subscriber_data = imp.subscriber_data_new(subscriber);

        subscriber.set_model(subscriber_data.sorted_events.upcast_ref());

        subscriber_data.range_changed_handler = Some(subscriber.connect_range_changed(glib::clone!(
            #[weak(rename_to = timeline)]
            self,
            move |subscriber| timeline.imp().on_subscriber_range_changed(subscriber)
        )));
        imp.subscribers.borrow_mut().insert(subscriber.clone(), subscriber_data);

        imp.update_subscriber_range(subscriber);
        imp.update_range();
    }

    pub fn remove_subscriber(&self, subscriber: &impl IsA<GcalTimelineSubscriber>) {
        let imp = self.imp();
        let subscriber = subscriber.upcast_ref::<GcalTimelineSubscriber>();

        let Some(mut subscriber_data) = imp.subscribers.borrow_mut().remove(subscriber) else {
            return;
        };

        glib::g_debug!(
            G_LOG_DOMAIN,
            "Removing subscriber {} from timeline {:p}",
            subscriber.type_().name(),
            self.as_ptr()
        );

        if let Some(handler) = subscriber_data.range_changed_handler.take() {
            subscriber.disconnect(handler);
        }
        drop(subscriber_data);

        imp.update_range();
    }

    pub fn filter(&self) -> Option<glib::GString> {
        self.imp().filter.borrow().as_deref().map(Into::into)
    }

    pub fn set_filter(&self, filter: Option<&str>) {
        let imp = self.imp();

        if imp.filter.borrow().as_deref() == filter {
            return;
        }

        glib::g_debug!(G_LOG_DOMAIN, "Setting timeline filter to \"{}\"", filter.unwrap_or("(null)"));

        imp.filter.replace(filter.map(str::to_owned));

        imp.update_calendar_monitor_filters();
    }

    pub fn is_complete(&self) -> bool {
        self.imp().complete.get()
    }

    pub fn expand_recurrences(&self) -> bool {
        self.imp().expand_recurrences.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::range::GcalRangeType;
    use crate::core::timeline_subscriber::GcalTimelineSubscriberImpl;

    mod fake {
        use super::*;

        #[derive(Default)]
        pub struct FakeSubscriber {
            pub range: RefCell<Option<GcalRange>>,
            pub model: RefCell<Option<gio::ListModel>>,
        }

        #[glib::object_subclass]
        impl ObjectSubclass for FakeSubscriber {
            const NAME: &'static str = "GcalTestFakeTimelineSubscriber";
            type Type = super::FakeSubscriber;
            type ParentType = glib::Object;
            type Interfaces = (GcalTimelineSubscriber,);
        }

        impl ObjectImpl for FakeSubscriber {}

        impl GcalTimelineSubscriberImpl for FakeSubscriber {
            fn range(&self) -> GcalRange {
                self.range.borrow().clone().unwrap()
            }

            fn set_model(&self, model: &gio::ListModel) {
                self.model.replace(Some(model.clone()));
            }
        }
    }

    glib::wrapper! {
        pub struct FakeSubscriber(ObjectSubclass<fake::FakeSubscriber>)
            @implements GcalTimelineSubscriber;
    }

    impl FakeSubscriber {
        fn new(range: &GcalRange) -> Self {
            let subscriber: Self = glib::Object::new();
            subscriber.imp().range.replace(Some(range.clone()));
            subscriber
        }

        fn change_range(&self, range: &GcalRange) {
            self.imp().range.replace(Some(range.clone()));
            self.range_changed();
        }
    }

    fn date_time(text: &str) -> glib::DateTime {
        glib::DateTime::from_iso8601(text, None).unwrap()
    }

    fn range(start: &str, end: &str) -> GcalRange {
        GcalRange::new(&date_time(start), &date_time(end), GcalRangeType::Default).unwrap()
    }

    fn assert_range(range: Option<&GcalRange>, start: &str, end: &str) {
        let range = range.expect("a range");
        assert_eq!(range.start(), date_time(start), "start of {range}");
        assert_eq!(range.end(), date_time(end), "end of {range}");
    }

    #[test]
    fn augment_range_grows_both_sides() {
        crate::testing::init();

        let day = range("2024-01-10T00:00:00Z", "2024-01-11T00:00:00Z");

        let same = augment_range(&day, 1.0).unwrap();
        assert_range(Some(&same), "2024-01-10T00:00:00Z", "2024-01-11T00:00:00Z");

        let augmented = augment_range(&day, 2.0).unwrap();
        assert_range(Some(&augmented), "2024-01-09T00:00:00Z", "2024-01-12T00:00:00Z");
        assert_eq!(augmented.range_type(), GcalRangeType::Default);
    }

    #[test]
    fn next_ranges_follows_the_subscribers() {
        crate::testing::init();

        let a = range("2024-01-10T00:00:00Z", "2024-01-11T00:00:00Z");
        let b = range("2024-01-11T00:00:00Z", "2024-01-12T00:00:00Z");

        // Nothing to do without subscribers and range
        let update = next_ranges(None, None, &[], 2.0);
        assert!(update.range.is_none() && update.augmented_range.is_none() && !update.range_changed);

        // The first subscriber sets both ranges
        let update = next_ranges(None, None, std::slice::from_ref(&a), 2.0);
        assert!(update.range_changed);
        assert_range(update.range.as_ref(), "2024-01-10T00:00:00Z", "2024-01-11T00:00:00Z");
        assert_range(update.augmented_range.as_ref(), "2024-01-09T00:00:00Z", "2024-01-12T00:00:00Z");

        // Within the augmented range: only the range changes
        let augmented = update.augmented_range.unwrap();
        let update = next_ranges(Some(&a), Some(&augmented), &[a.clone(), b.clone()], 2.0);
        assert!(!update.range_changed);
        assert_range(update.range.as_ref(), "2024-01-10T00:00:00Z", "2024-01-12T00:00:00Z");
        assert_range(update.augmented_range.as_ref(), "2024-01-09T00:00:00Z", "2024-01-12T00:00:00Z");

        // Leaving it augments again
        let c = range("2024-01-20T00:00:00Z", "2024-01-22T00:00:00Z");
        let update = next_ranges(Some(&a), Some(&augmented), std::slice::from_ref(&c), 2.0);
        assert!(update.range_changed);
        assert_range(update.augmented_range.as_ref(), "2024-01-18T00:00:00Z", "2024-01-24T00:00:00Z");

        // The same range changes nothing
        let update = next_ranges(Some(&a), Some(&augmented), std::slice::from_ref(&a), 2.0);
        assert!(!update.range_changed);

        // Losing the last subscriber clears both
        let update = next_ranges(Some(&a), Some(&augmented), &[], 2.0);
        assert!(update.range.is_none() && update.augmented_range.is_none() && update.range_changed);
    }

    #[test]
    fn subscriber_filter_change_matches_the_overlap() {
        crate::testing::init();

        let week = range("2024-01-08T00:00:00Z", "2024-01-15T00:00:00Z");
        let day = range("2024-01-10T00:00:00Z", "2024-01-11T00:00:00Z");
        let later = range("2024-02-10T00:00:00Z", "2024-02-11T00:00:00Z");

        assert_eq!(subscriber_filter_change(&day, &week), Some(gtk::FilterChange::MoreStrict));
        assert_eq!(subscriber_filter_change(&week, &day), Some(gtk::FilterChange::LessStrict));
        assert_eq!(subscriber_filter_change(&later, &day), Some(gtk::FilterChange::Different));
        assert_eq!(subscriber_filter_change(&day, &day), None);
    }

    #[test]
    fn subscribers_drive_the_timeline_range() {
        crate::testing::init();

        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let timeline = GcalTimeline::new_augmented(2.0);
                assert!(timeline.expand_recurrences());
                assert!(!timeline.is_complete());

                let a = FakeSubscriber::new(&range("2024-01-10T00:00:00Z", "2024-01-11T00:00:00Z"));
                timeline.add_subscriber(&a);
                timeline.add_subscriber(&a);

                let model = a.imp().model.borrow().clone().expect("the subscriber got a model");
                assert_eq!(model.n_items(), 0);
                assert_range(timeline.imp().range.borrow().as_ref(), "2024-01-10T00:00:00Z", "2024-01-11T00:00:00Z");
                assert_range(
                    timeline.imp().augmented_range.borrow().as_ref(),
                    "2024-01-09T00:00:00Z",
                    "2024-01-12T00:00:00Z",
                );

                let b = FakeSubscriber::new(&range("2024-01-20T00:00:00Z", "2024-01-21T00:00:00Z"));
                timeline.add_subscriber(&b);
                assert_range(timeline.imp().range.borrow().as_ref(), "2024-01-10T00:00:00Z", "2024-01-21T00:00:00Z");
                assert_range(
                    timeline.imp().augmented_range.borrow().as_ref(),
                    "2023-12-30T00:00:00Z",
                    "2024-02-01T00:00:00Z",
                );

                // Range changes are applied in an idle
                b.change_range(&range("2024-01-11T00:00:00Z", "2024-01-12T00:00:00Z"));
                assert_range(timeline.imp().range.borrow().as_ref(), "2024-01-10T00:00:00Z", "2024-01-21T00:00:00Z");
                while context.iteration(false) {}
                assert_range(timeline.imp().range.borrow().as_ref(), "2024-01-10T00:00:00Z", "2024-01-12T00:00:00Z");
                assert_range(
                    timeline.imp().augmented_range.borrow().as_ref(),
                    "2023-12-30T00:00:00Z",
                    "2024-02-01T00:00:00Z",
                );

                timeline.remove_subscriber(&a);
                assert_range(timeline.imp().range.borrow().as_ref(), "2024-01-11T00:00:00Z", "2024-01-12T00:00:00Z");

                timeline.remove_subscriber(&b);
                timeline.remove_subscriber(&b);
                assert!(timeline.imp().range.borrow().is_none());
                assert!(timeline.imp().augmented_range.borrow().is_none());

                // Removed subscribers no longer reach the timeline
                b.change_range(&range("2024-03-01T00:00:00Z", "2024-03-02T00:00:00Z"));
                while context.iteration(false) {}
                assert!(timeline.imp().range.borrow().is_none());
            })
            .unwrap();
    }

    #[test]
    fn calendars_are_monitored_until_the_timeline_goes_away() {
        crate::testing::init();

        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let timeline = GcalTimeline::new_augmented(2.0);
                let subscriber = FakeSubscriber::new(&range("2024-01-10T00:00:00Z", "2024-01-11T00:00:00Z"));
                timeline.add_subscriber(&subscriber);

                let calendar = crate::core::calendar::tests::stub_calendar("stub");
                timeline.add_calendar(&calendar);
                timeline.add_calendar(&calendar);
                assert_eq!(timeline.imp().calendar_monitors.n_items(), 1);

                let monitor = timeline.imp().calendars.borrow().get(&calendar).cloned().unwrap();
                assert_eq!(monitor.expand_recurrences(), timeline.expand_recurrences());
                // Visible calendars count until their monitor completes
                assert_eq!(timeline.is_complete(), !calendar.visible());
                drop(monitor);

                timeline.set_filter(Some("(contains? \"summary\" \"kiwi\")"));
                subscriber.change_range(&range("2024-02-10T00:00:00Z", "2024-02-11T00:00:00Z"));
                while context.iteration(false) {}

                timeline.remove_calendar(&calendar);
                assert_eq!(timeline.imp().calendar_monitors.n_items(), 0);
                assert!(timeline.is_complete());

                timeline.add_calendar(&calendar);
                let monitor = timeline.imp().calendars.borrow().get(&calendar).unwrap().downgrade();

                // The subscriber keeps its model, but not the calendar monitors
                let model = subscriber.imp().model.borrow().clone().unwrap();
                drop(timeline);
                assert!(monitor.upgrade().is_none());
                assert_eq!(model.n_items(), 0);
            })
            .unwrap();
    }

    #[test]
    fn filter_and_properties() {
        crate::testing::init();

        let timeline = GcalTimeline::new();

        assert_eq!(timeline.filter(), None);
        timeline.set_filter(Some("(contains? \"summary\" \"kiwi\")"));
        assert_eq!(timeline.filter().as_deref(), Some("(contains? \"summary\" \"kiwi\")"));
        assert_eq!(timeline.property::<Option<String>>("filter").as_deref(), Some("(contains? \"summary\" \"kiwi\")"));
        timeline.set_property("filter", None::<&str>);
        assert_eq!(timeline.filter(), None);

        let timeline: GcalTimeline = glib::Object::builder().property("expand-recurrences", false).build();
        assert!(!timeline.expand_recurrences());
        assert!(!timeline.property::<bool>("complete"));
    }
}
