// gcal-event.c
//
// Copyright (C) 2016-2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

//! `GcalEvent` represents an appointment, with various functions to modify it. All the
//! changes are transient. To persistently store the changes, call
//! `GcalManager::update_event()`.
//!
//! The `ECalComponent` may have no end date. In this case, `date_end()` returns the same
//! date as `date_start()`.
//!
//! `GcalEvent` implements `GInitable`, so creating it can fail. At the moment the only
//! error is `GcalEventError::InvalidStartDate`.

use std::cell::{Cell, OnceCell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;

use eds::prelude::*;
use gio::prelude::*;
use gio::subclass::prelude::*;
use glib::translate::*;
use gtk::gdk;

use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::core::event_attendee::GcalEventAttendee;
use crate::core::event_organizer::GcalEventOrganizer;
use crate::core::invitations;
use crate::core::range::{GcalRange, GcalRangeOverlap, GcalRangeType};
use crate::core::recurrence::GcalRecurrence;
use crate::enums::{GcalEventAttendeePartStat, GcalTimeFormat};
use crate::gui::application::GcalApplication;
use crate::i18n::{c_format, gettext};
use crate::utils::date_time_utils::{
    date_from_date_time, gcal_date_time_is_date, gcal_date_time_new_from_icaltime, gcal_date_time_to_icaltime,
    gcal_set_date_time, gcal_timezone_lookup_icaltimezone,
};
use crate::utils::utils::{gcal_util_format_utc_offset, gcal_util_get_alarm_trigger_minutes, gcal_util_get_desc_from_component};

const LIBICAL_TZID_PREFIX: &str = "/freeassociation.sourceforge.net/";

/// Errors that `GcalEvent` can generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, glib::ErrorDomain)]
#[error_domain(name = "GcalEvent")]
pub enum GcalEventError {
    /// Indicates an invalid start date.
    InvalidStartDate,
}

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::GcalEvent, ext_trait)]
    pub struct GcalEvent {
        pub(super) uid: RefCell<Option<String>>,
        pub(super) has_recurrence: Cell<bool>,

        // These are cached, because ECalComponent returns newly allocated data for them
        #[property(
            type = Option<String>,
            get,
            set = |imp: &Self, summary: Option<String>| imp.obj().set_summary(summary.as_deref()),
            explicit_notify,
            nullable,
        )]
        pub(super) summary: RefCell<Option<String>>,
        pub(super) location: RefCell<Option<String>>,

        // The description is cached in the class because it may come as a GSList of
        // descriptions, in which case we merge them and cache it here.
        pub(super) description: RefCell<Option<String>>,

        pub(super) dt_start: RefCell<Option<glib::DateTime>>,
        pub(super) dt_end: RefCell<Option<glib::DateTime>>,
        pub(super) range: RefCell<Option<GcalRange>>,

        #[property(get, set = |imp: &Self, color: gdk::RGBA| imp.obj().set_color(&color), explicit_notify)]
        pub(super) color: RefCell<gdk::RGBA>,
        pub(super) color_binding: RefCell<Option<glib::Binding>>,

        pub(super) all_day: Cell<bool>,

        // A map of alarm trigger minutes to alarm UIDs
        pub(super) alarms: RefCell<HashMap<i32, String>>,
        pub(super) attendees: gio::ListStore,
        pub(super) organizer: RefCell<Option<GcalEventOrganizer>>,

        // Construct properties are set in this order: the calendar, then the component
        #[property(
            get,
            set = |imp: &Self, calendar: Option<GcalCalendar>| imp.obj().set_calendar(calendar.as_ref()),
            construct,
            explicit_notify,
            nullable,
        )]
        pub(super) calendar: RefCell<Option<GcalCalendar>>,
        #[property(
            type = Option<eds::ECalComponent>,
            get = |imp: &Self| imp.component.get().cloned(),
            set = Self::set_component,
            construct_only,
            explicit_notify,
            nullable,
        )]
        pub(super) component: OnceCell<eds::ECalComponent>,

        pub(super) recurrence: RefCell<Option<GcalRecurrence>>,
    }

    impl Default for GcalEvent {
        fn default() -> Self {
            Self {
                uid: RefCell::default(),
                has_recurrence: Cell::default(),
                summary: RefCell::default(),
                location: RefCell::default(),
                description: RefCell::default(),
                dt_start: RefCell::default(),
                dt_end: RefCell::default(),
                range: RefCell::default(),
                // Default color of events
                color: RefCell::new(gdk::RGBA::WHITE),
                color_binding: RefCell::default(),
                all_day: Cell::default(),
                alarms: RefCell::default(),
                attendees: gio::ListStore::new::<GcalEventAttendee>(),
                organizer: RefCell::default(),
                component: OnceCell::default(),
                calendar: RefCell::default(),
                recurrence: RefCell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalEvent {
        const NAME: &'static str = "GcalEvent";
        type Type = super::GcalEvent;
        type ParentType = glib::Object;
        type Interfaces = (gio::Initable,);
    }

    impl GcalEvent {
        fn set_component(&self, component: Option<eds::ECalComponent>) {
            if let Some(component) = component {
                self.obj().set_component_internal(&component);
            }
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalEvent {
        // Installed in the order of the C property enum, which decides the order in which
        // the construct properties ("calendar", then "component") are set.
    }

    /*
     * GInitable iface implementation
     */

    impl InitableImpl for GcalEvent {
        fn init(&self, _cancellable: Option<&gio::Cancellable>) -> Result<(), glib::Error> {
            self.obj().set_up_component()
        }
    }
}

glib::wrapper! {
    pub struct GcalEvent(ObjectSubclass<imp::GcalEvent>)
        @implements gio::Initable;
}

/*
 * Auxiliary methods
 */

impl GcalEvent {
    fn clear_range(&self) {
        self.imp().range.replace(None);
    }

    fn get_timezone_from_ical(&self, comp: &eds::ECalComponentDateTime) -> glib::TimeZone {
        let itt = comp.get_value().expect("caller checked the value");
        let mut zone = itt.get_timezone();
        let mut tz = None;

        if itt.is_date() {
            // When loading an all day event, the timezone must not be taken into account
            // when loading the date. Since all events in ical are UTC, we match it by
            // setting the timezone as UTC as well.
            tz = Some(glib::TimeZone::utc());
        } else if let Some(original_tzid) = comp.get_tzid() {
            let tzid = original_tzid.strip_prefix(LIBICAL_TZID_PREFIX).unwrap_or(original_tzid.as_str());

            tz = glib::TimeZone::from_identifier(Some(tzid));

            let calendar = self.imp().calendar.borrow().clone();
            if tz.is_none()
                && let Some(client) = calendar.and_then(|calendar| calendar.client())
                && let Ok(tzone) = client.get_timezone_sync(&original_tzid, None)
            {
                zone = Some(tzone);
            }
        }

        if tz.is_none()
            && let Some(zone) = zone
        {
            let (offset, _is_daylight) = zone.get_utc_offset(Some(&itt));
            let tzid = gcal_util_format_utc_offset(offset as i64);
            tz = glib::TimeZone::from_identifier(Some(tzid.as_str()));
        }

        // If tz is None, the timezone identifier is invalid. Fallback to the local timezone
        // in this case.
        tz.unwrap_or_else(glib::TimeZone::local)
    }

    fn build_component_from_datetime(&self, dt: Option<&glib::DateTime>) -> Option<eds::ECalComponentDateTime> {
        let dt = dt?;
        let all_day = self.imp().all_day.get();
        let itt;
        let tzid;

        if all_day {
            itt = gcal_date_time_to_icaltime(dt);
            itt.set_timezone(eds::ICalTimezone::get_utc_timezone().as_ref());
            tzid = Some(glib::GString::from("UTC"));
        } else if let Some(tz) = gcal_timezone_lookup_icaltimezone(&dt.timezone()) {
            itt = gcal_date_time_to_icaltime(dt);
            itt.set_timezone(Some(&tz));
            tzid = tz.get_tzid();
        } else {
            // A zone libical does not know (an offset zone): keep the instant, in UTC
            itt = gcal_date_time_to_icaltime(&dt.to_utc().expect("date in the GDateTime range"));
            itt.set_timezone(eds::ICalTimezone::get_utc_timezone().as_ref());
            tzid = Some(glib::GString::from("UTC"));
        }

        // Call it after setting the timezone, because the DATE values do not let set the timezone
        itt.set_is_date(all_day);

        Some(eds::ECalComponentDateTime::new_take(itt, tzid.as_deref()))
    }

    fn update_uid_internal(&self) {
        let imp = self.imp();

        // Set up event uid
        let source_id = imp.calendar.borrow().as_ref().map(|calendar| calendar.id());
        let id = self.component().get_id();
        let uid = id.as_ref().and_then(|id| id.get_uid());
        let rid = id.as_ref().and_then(|id| id.get_rid());

        let source_id = source_id.as_deref().unwrap_or("");
        let uid = uid.as_deref().unwrap_or("");

        let new_uid = match rid {
            Some(rid) => format!("{source_id}:{uid}:{rid}"),
            None => format!("{source_id}:{uid}"),
        };

        imp.uid.replace(Some(new_uid));
    }

    fn load_alarms(&self) {
        let component = self.component();

        for alarm_uid in component.get_alarm_uids() {
            let Some(alarm) = component.get_alarm(&alarm_uid) else {
                continue;
            };
            let trigger_minutes = gcal_util_get_alarm_trigger_minutes(self, &alarm);

            // We only support a single alarm for a given time
            self.imp()
                .alarms
                .borrow_mut()
                .entry(trigger_minutes)
                .or_insert_with(|| alarm.get_uid().map(String::from).unwrap_or_default());
        }
    }

    fn load_attendees(&self) {
        for ecal_attendee in self.component().get_attendees() {
            let attendee = GcalEventAttendee::new(&ecal_attendee);
            self.imp().attendees.append(&attendee);
        }
    }

    fn invalid_start_date_error(&self) -> glib::Error {
        let uid = self.imp().uid.borrow().clone();

        glib::Error::new(
            GcalEventError::InvalidStartDate,
            &format!("Event '{}' has an invalid start date", uid.as_deref().unwrap_or("(null)")),
        )
    }

    fn set_up_component(&self) -> Result<(), glib::Error> {
        let imp = self.imp();
        let component = self.component();

        // Set up start date
        let start = component.get_dtstart();

        // A missing start date is invalid
        let Some((start, start_value)) = start.and_then(|start| start.get_value().map(|value| (start, value))) else {
            return Err(self.invalid_start_date_error());
        };

        let date = start_value.normalize().expect("i_cal_time_normalize");
        let zone_start = self.get_timezone_from_ical(&start);
        let date_start = gcal_date_time_new_from_icaltime(&zone_start, &date).ok_or_else(|| self.invalid_start_date_error())?;
        let start_is_all_day = gcal_date_time_is_date(&date_start);

        imp.dt_start.replace(Some(date_start.clone()));

        // Set up end date
        let end = component.get_dtend();
        let date_end = end.and_then(|end| {
            let date = end.get_value()?.normalize().expect("i_cal_time_normalize");
            let zone_end = self.get_timezone_from_ical(&end);
            gcal_date_time_new_from_icaltime(&zone_end, &date)
        });

        match date_end {
            Some(date_end) => {
                let end_is_all_day = gcal_date_time_is_date(&date_end);

                imp.dt_end.replace(Some(date_end));

                // Set up all day
                imp.all_day.set(start_is_all_day && end_is_all_day);
            }
            None => {
                imp.all_day.set(true);
                imp.dt_end.replace(date_start.add_days(1).ok());
            }
        }

        // Summary
        let text = component.get_summary().and_then(|text| text.get_value());
        self.set_summary(Some(text.as_deref().unwrap_or("")));

        // Location
        let location = component.get_location();
        self.set_location(Some(location.as_deref().unwrap_or("")));

        // Set up description
        let description = gcal_util_get_desc_from_component(&component, "\n\n");
        self.set_description(description.as_deref());

        // Set up UID
        self.update_uid_internal();

        // Set has-recurrence to check if the component has recurrence or not
        imp.has_recurrence.set(component.has_recurrences());

        // Load the recurrence-rules in GcalRecurrence struct
        imp.recurrence.replace(GcalRecurrence::parse_recurrence_rules(&component));

        // Load and set up the alarms
        self.load_alarms();

        // Load and set up organizer
        if let Some(organizer) = component.get_organizer() {
            imp.organizer.replace(Some(GcalEventOrganizer::new(&organizer)));
        }

        // load and set up attendees
        if component.has_attendees() {
            self.load_attendees();
        }

        Ok(())
    }

    fn set_component_internal(&self, component: &eds::ECalComponent) {
        let imp = self.imp();

        assert!(imp.component.get().is_none());
        if let Some(clone) = component.clone_() {
            let _ = imp.component.set(clone);
        }
        self.notify("component");
    }

    fn set_date_end_internal(&self, dt: Option<&glib::DateTime>) {
        if gcal_set_date_time(&self.imp().dt_end, dt) {
            // Set up the ECalComponent's datetime value
            let component_dt = self.build_component_from_datetime(dt);
            let component = self.component();

            component.set_dtend(component_dt.as_ref());
            component.commit_sequence();

            self.clear_range();
        }
    }

    fn set_date_start_internal(&self, dt: Option<&glib::DateTime>) {
        if gcal_set_date_time(&self.imp().dt_start, dt) {
            // Set up the ECalComponent's datetime value
            let component_dt = self.build_component_from_datetime(dt);
            let component = self.component();

            component.set_dtstart(component_dt.as_ref());
            component.commit_sequence();

            self.clear_range();
        }
    }

    /// Creates a new event which belongs to `calendar` and is represented by `component`.
    /// New events will have a `None` calendar.
    ///
    /// Fails with `GcalEventError::InvalidStartDate` when the component has no valid start.
    pub fn new(calendar: Option<&GcalCalendar>, component: &eds::ECalComponent) -> Result<GcalEvent, glib::Error> {
        gio::Initable::builder::<GcalEvent>()
            .property("calendar", calendar.cloned().to_value())
            .property("component", component.to_value())
            .build(None::<&gio::Cancellable>)
    }

    /// Clones `self` into a new `GcalEvent`. This is useful for updating events.
    /// `None` if the copy fails.
    pub fn new_from_event(&self) -> Option<GcalEvent> {
        let component = self.component().clone_()?;
        component.commit_sequence();

        GcalEvent::new(self.calendar().as_ref(), &component).ok()
    }

    /// Whether the event is all day or not.
    pub fn all_day(&self) -> bool {
        self.imp().all_day.get()
    }

    /// Sets the "all-day" property.
    pub fn set_all_day(&self, all_day: bool) {
        let imp = self.imp();

        if imp.all_day.get() != all_day {
            imp.all_day.set(all_day);

            self.clear_range();
        }
    }

    pub fn color(&self) -> gdk::RGBA {
        *self.imp().color.borrow()
    }

    /// Sets the color of the event, which is passed to the parent `ESource`.
    pub fn set_color(&self, color: &gdk::RGBA) {
        let imp = self.imp();

        if *imp.color.borrow() != *color {
            imp.color.replace(*color);

            self.notify("color");
        }
    }

    /// The internal component of the event.
    pub fn component(&self) -> eds::ECalComponent {
        self.imp().component.get().expect("GcalEvent has a component").clone()
    }

    /// Falls back to the start date when the event has no end.
    pub fn date_end(&self) -> glib::DateTime {
        let imp = self.imp();

        // End date can be None, meaning dt_end is the same as dt_start
        let dt_end = imp.dt_end.borrow().clone();
        dt_end.unwrap_or_else(|| self.date_start())
    }

    pub fn set_date_end(&self, dt: &glib::DateTime) {
        self.set_date_end_internal(Some(dt));
    }

    pub fn date_start(&self) -> glib::DateTime {
        self.imp().dt_start.borrow().clone().expect("GcalEvent is initialized")
    }

    pub fn set_date_start(&self, dt: &glib::DateTime) {
        self.set_date_start_internal(Some(dt));
    }

    /// The range of `self`. This is a simple combination of the start and end dates.
    ///
    /// When the end is before the start, C returns NULL (after `gcal_range_new()` warns);
    /// this returns an empty range at the start date instead, and does not cache it.
    pub fn range(&self) -> GcalRange {
        let imp = self.imp();

        if let Some(range) = imp.range.borrow().as_ref() {
            return range.clone();
        }

        let start = self.date_start();
        let range_type = if imp.all_day.get() { GcalRangeType::DateOnly } else { GcalRangeType::Default };

        match GcalRange::new(&start, &self.date_end(), range_type) {
            Some(range) => {
                imp.range.replace(Some(range.clone()));
                range
            }
            None => GcalRange::new(&start, &start, range_type).expect("an empty range is valid"),
        }
    }

    /// Empty string when unset.
    pub fn description(&self) -> glib::GString {
        self.imp().description.borrow().as_deref().unwrap_or("").into()
    }

    /// Sets the description of the event.
    pub fn set_description(&self, description: Option<&str>) {
        let imp = self.imp();
        let description = description.filter(|d| !d.is_empty());

        if imp.description.borrow().as_deref() != description {
            imp.description.replace(description.map(String::from));

            let component = self.component();

            match description {
                Some(description) => {
                    let text_component = eds::ECalComponentText::new(Some(description), None).expect("e_cal_component_text_new");
                    component.set_descriptions(&[text_component]);
                }
                None => component.set_descriptions(&[]),
            }

            component.commit_sequence();
        }
    }

    /// Whether the event has recurrences or not.
    pub fn has_recurrence(&self) -> bool {
        self.component().has_recurrences()
    }

    /// Whether the event has alarms or not.
    pub fn has_alarms(&self) -> bool {
        self.component().has_alarms()
    }

    /// The alarms available for `self`, one per trigger time, in reverse component order.
    pub fn alarms(&self) -> Vec<eds::ECalComponentAlarm> {
        let component = self.component();
        let mut tmp = std::collections::HashSet::new();
        let mut alarms = Vec::new();

        for alarm_uid in component.get_alarm_uids() {
            let Some(alarm) = component.get_alarm(&alarm_uid) else {
                continue;
            };
            let trigger_minutes = gcal_util_get_alarm_trigger_minutes(self, &alarm);

            // We only support a single alarm for a given time
            if tmp.insert(trigger_minutes) {
                alarms.push(alarm);
            }
        }

        // C builds the list with g_list_prepend()
        alarms.reverse();
        alarms
    }

    /// Removes all alarms from `self`.
    pub fn remove_all_alarms(&self) {
        let component = self.component();

        let alarms = std::mem::take(&mut *self.imp().alarms.borrow_mut());
        for alarm_uid in alarms.values() {
            component.remove_alarm(alarm_uid);
        }

        component.commit_sequence();
    }

    /// Adds `alarm` to `self`. If there's already an alarm scheduled for the same time,
    /// it'll be replaced.
    pub fn add_alarm(&self, alarm: &eds::ECalComponentAlarm) {
        let component = self.component();
        let new_alarm = alarm.clone();
        let minutes = gcal_util_get_alarm_trigger_minutes(self, alarm);

        // Only 1 alarm per relative time
        let old_alarm_uid = self.imp().alarms.borrow().get(&minutes).cloned();
        if let Some(old_alarm_uid) = old_alarm_uid {
            component.remove_alarm(&old_alarm_uid);
        }

        // Add the alarm to the component
        component.add_alarm(&new_alarm);

        // Add to the hash table
        let alarm_uid = new_alarm.get_uid().map(String::from).unwrap_or_default();
        self.imp().alarms.borrow_mut().insert(minutes, alarm_uid);

        component.commit_sequence();
    }

    /// Removes the alarm of `self` that triggers `type_` minutes before the event's start
    /// date. If there's no alarm set for `type_`, nothing happens.
    pub fn remove_alarm(&self, type_: u32) {
        let alarm_uid = self.imp().alarms.borrow_mut().remove(&(type_ as i32));

        // Only 1 alarm per relative time
        if let Some(alarm_uid) = alarm_uid {
            let component = self.component();

            component.remove_alarm(&alarm_uid);
            component.commit_sequence();
        }
    }

    pub fn location(&self) -> glib::GString {
        self.imp().location.borrow().as_deref().unwrap_or("").into()
    }

    /// Sets the location of the event.
    pub fn set_location(&self, location: Option<&str>) {
        let imp = self.imp();

        if imp.location.borrow().as_deref() != location {
            let component = self.component();

            component.set_location(location.filter(|l| !l.is_empty()));
            component.commit_sequence();

            imp.location.replace(Some(location.unwrap_or("").to_owned()));
        }
    }

    pub fn calendar(&self) -> Option<GcalCalendar> {
        self.imp().calendar.borrow().clone()
    }

    /// Sets the calendar of this event. The color of the event is automatically tied with
    /// the calendar's color.
    ///
    /// The calendar should only be set once.
    pub fn set_calendar(&self, calendar: Option<&GcalCalendar>) {
        let imp = self.imp();

        if imp.calendar.borrow().as_ref() == calendar {
            return;
        }

        imp.calendar.replace(calendar.cloned());

        // Remove previous binding
        if let Some(binding) = imp.color_binding.take() {
            binding.unbind();
        }

        if let Some(calendar) = calendar {
            let binding = calendar.bind_property("color", self, "color").sync_create().build();
            imp.color_binding.replace(Some(binding));
        }

        self.notify("calendar");

        if imp.component.get().is_some() {
            self.update_uid_internal();
        }
    }

    pub fn summary(&self) -> glib::GString {
        self.imp().summary.borrow().as_deref().unwrap_or("").into()
    }

    /// Sets the summary of the event.
    pub fn set_summary(&self, summary: Option<&str>) {
        let imp = self.imp();

        if imp.summary.borrow().as_deref() != summary {
            let component = self.component();
            let text_component = eds::ECalComponentText::new(Some(summary.unwrap_or("")), None).expect("e_cal_component_text_new");

            component.set_summary(&text_component);
            component.commit_sequence();

            imp.summary.replace(Some(summary.unwrap_or("").to_owned()));

            self.notify("summary");
        }
    }

    /// The unique identifier of the event: '[source id]:[event id]:[recurrency id]'. If
    /// there's no recurrency assigned, the last field is left out.
    pub fn uid(&self) -> glib::GString {
        self.imp().uid.borrow().as_deref().unwrap_or("").into()
    }

    /// Whether the event visibly spans more than one day in the calendar.
    ///
    /// This can return different values for the same event depending on your timezone. For
    /// example, an event that spans [ 02:00, 22:00 ) +0000 would assume the following values:
    ///
    /// ```text
    ///             D-1            D            D+1
    /// -0600 [         ---][-------     ][            ] (multiday)
    /// +0000 [            ][ ---------- ][            ] (single day)
    /// +0800 [            ][     -------][---         ] (multiday)
    /// ```
    pub fn is_multiday(&self) -> bool {
        let (start_date, end_date, n_days) = if self.all_day() {
            (self.date_start(), self.date_end(), 1)
        } else {
            let inclusive_end_date = self.date_end().add_seconds(-1.0).expect("date in the GDateTime range");

            (
                self.date_start().to_local().expect("date in the GDateTime range"),
                inclusive_end_date.to_local().expect("date in the GDateTime range"),
                0,
            )
        };

        let start_dt = date_from_date_time(&start_date);
        let end_dt = date_from_date_time(&end_date);

        start_dt.days_between(&end_dt) > n_days
    }

    /// `gcal_event_compare (self, event2)`. Compares the start dates of the events and,
    /// when they have the same date (time is ignored), the "all-day" property is the
    /// tiebreaker criteria. Events with equal start dates are sorted by the length.
    pub fn compare(&self, event2: &GcalEvent) -> Ordering {
        let duration = |event: &GcalEvent| event.date_end().difference(&event.date_start());

        // All-day events first, then the earlier and the shorter ones
        event2
            .all_day()
            .cmp(&self.all_day())
            .then_with(|| self.date_start().cmp(&event2.date_start()))
            .then_with(|| duration(self).cmp(&duration(event2)))
    }

    /// Compares `self` and `event2` relative to `current_time` (a Unix timestamp): events that
    /// start now or later come first, and in both groups the closest one comes first.
    pub fn compare_with_current(&self, event2: &GcalEvent, current_time: i64) -> Ordering {
        let key = |event: &GcalEvent| {
            let diff = event.date_start().to_unix() - current_time;
            (diff < 0, diff.abs())
        };

        key(self).cmp(&key(event2))
    }

    /// Sets the recurrence struct of the event to `recur` and adds the corresponding
    /// rrule to the event.
    ///
    /// With `None` the recurrence is cleared and the RRULE property is left untouched
    /// (C passes a NULL rrule to libical, which only warns).
    pub fn set_recurrence(&self, recur: Option<&GcalRecurrence>) {
        let rrule = recur.map(GcalRecurrence::to_rrule);

        let comp = self.component();
        let icalcomp = comp.get_icalcomponent();

        self.imp().recurrence.replace(recur.cloned());

        if let (Some(rrule), Some(icalcomp)) = (rrule, icalcomp) {
            match icalcomp.get_first_property(eds::ffi::I_CAL_RRULE_PROPERTY) {
                Some(prop) => prop.set_rrule(&rrule),
                None => {
                    let prop = eds::ICalProperty::new_rrule(&rrule).expect("i_cal_property_new_rrule");
                    icalcomp.add_property(&prop);
                }
            }
        }

        comp.commit_sequence();
    }

    /// The recurrence struct of the event.
    pub fn recurrence(&self) -> Option<GcalRecurrence> {
        self.imp().recurrence.borrow().clone()
    }

    /// Formats the start and end dates of `self` into a human-readable string. The final
    /// string depends on whether the event is single or multiday, and timed or all-day.
    pub fn format_date(&self) -> glib::GString {
        // XXX: nasty...
        let time_format = match gio::Application::default().and_then(|application| application.downcast::<GcalApplication>().ok()) {
            Some(application) => application.context().time_format(),
            None => GcalTimeFormat::Format24h,
        };

        let hour_format = if time_format == GcalTimeFormat::Format24h { "%R" } else { "%I:%M %P" };

        let date_start = self.date_start();
        let date_end = self.date_end();
        let is_multiday = self.is_multiday();
        let is_all_day = self.all_day();

        let start_date = date_start.format("%x").unwrap_or_default();
        let start_time = date_start.format(hour_format).unwrap_or_default();
        let end_date = date_end.format("%x").unwrap_or_default();
        let end_time = date_end.format(hour_format).unwrap_or_default();

        let formatted_string = if is_multiday {
            if is_all_day {
                // Translators: %1$s is the start date and %2$s is the end date.
                c_format(&gettext("%1$s – %2$s"), &[&start_date, &end_date])
            } else {
                // Translators: %1$s is the start date, %2$s is the start time,
                // %3$s is the end date, and %4$s is the end time.
                c_format(&gettext("%1$s %2$s – %3$s %4$s"), &[&start_date, &start_time, &end_date, &end_time])
            }
        } else if is_all_day {
            start_date.into()
        } else {
            // Translators: %1$s is a date, %2$s is the start hour, and %3$s is the end hour
            c_format(&gettext("%1$s, %2$s – %3$s"), &[&start_date, &start_time, &end_time])
        };

        formatted_string.into()
    }

    /// True if the event range overlaps `range`.
    pub fn overlaps(&self, range: &GcalRange) -> bool {
        let (overlap, _) = self.range().calculate_overlap(range);
        overlap != GcalRangeOverlap::NoOverlap
    }

    /// `GcalEventAttendee` items. Always `Some` (empty without attendees), as in C.
    pub fn attendees(&self) -> Option<gio::ListModel> {
        Some(self.imp().attendees.clone().upcast())
    }

    /// The event organizer.
    pub fn organizer(&self) -> Option<GcalEventOrganizer> {
        self.imp().organizer.borrow().clone()
    }

    /// The user's answer to this invitation; `None` when the event is not one.
    pub fn response(&self) -> Option<GcalEventAttendeePartStat> {
        if self.imp().attendees.n_items() == 0 {
            return None;
        }

        let address = self.calendar()?.user_address()?;
        invitations::response(&self.component().get_icalcomponent()?, &address)
    }

    /// Whether the organizer cancelled this event, which the user is invited to.
    pub fn is_cancellation(&self) -> bool {
        let address = self.calendar().and_then(|calendar| calendar.user_address());
        match (address, self.component().get_icalcomponent()) {
            (Some(address), Some(component)) => invitations::is_cancellation(&component, &address),
            _ => false,
        }
    }

    /// Checks if the alarms set by `self` and `event2` are identical.
    pub fn alarms_equal(&self, event2: &GcalEvent) -> bool {
        let alarms1 = self.alarms();
        let alarms2 = event2.alarms();

        if alarms1.len() != alarms2.len() {
            return false;
        }

        for alarm in &alarms1 {
            let mut other_alarm = None;

            for aux in &alarms2 {
                // C looks both triggers up relative to the first event
                if gcal_util_get_alarm_trigger_minutes(self, alarm) != gcal_util_get_alarm_trigger_minutes(self, aux) {
                    continue;
                }

                other_alarm = Some(aux);

                if alarm.get_action() != aux.get_action() {
                    return false;
                }

                break;
            }

            if other_alarm.is_none() {
                return false;
            }

            // TODO: this certainly needs deeper comparisons!
        }

        true
    }

    /// Checks if the schedule set by `self` and `event2` are identical.
    pub fn schedule_equal(&self, event2: &GcalEvent) -> bool {
        if self.has_recurrence() != event2.has_recurrence() {
            return false;
        }

        let recurrence1 = self.recurrence();
        let recurrence2 = event2.recurrence();

        if !GcalRecurrence::is_equal(recurrence1.as_ref(), recurrence2.as_ref()) {
            return false;
        }
        if self.all_day() != event2.all_day() {
            return false;
        }

        let date_start1 = self.date_start();
        let date_start2 = event2.date_start();

        let date_end1 = self.date_end();
        let date_end2 = event2.date_end();

        // The same time instant in two different time zones will compare equal, so
        // timezones are checked separately below to catch a manual timezone conversion.
        if date_start1 != date_start2 || date_end1 != date_end2 {
            return false;
        }

        if date_start1.timezone().identifier() != date_start2.timezone().identifier() {
            return false;
        }

        if date_end1.timezone().identifier() != date_end2.timezone().identifier() {
            return false;
        }

        true
    }

    /// Checks if the strings set by `self` and `event2` are identical: the summary, the
    /// description and the location.
    pub fn strings_equal(&self, event2: &GcalEvent) -> bool {
        self.summary() == event2.summary()
            && self.description() == event2.description()
            && self.location() == event2.location()
    }
}
