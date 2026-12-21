// test-search.c
//
// Copyright 2026 GNOME Calendar Contributors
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

// Bugs: https://gitlab.gnome.org/GNOME/gnome-calendar/-/issues/

mod common;

use common::stub_calendar::GcalStubCalendar;
use gtk::prelude::*;
use kiwi_calendar::core::calendar_monitor::GcalCalendarMonitor;
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::timeline::GcalTimeline;
use kiwi_calendar::core::timeline_subscriber::GcalTimelineSubscriberExt;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::i18n::gettext;
use kiwi_calendar::search::search_engine::GcalSearchEngine;
use kiwi_calendar::search::search_hit::GcalSearchHitExt;
use kiwi_calendar::search::search_hit_event::GcalSearchHitEvent;
use kiwi_calendar::search::search_model::GcalSearchModel;
use kiwi_calendar::utils::utils::gcal_default_application;

const STUB_EVENT_RECURRING: &str = "BEGIN:VEVENT\n\
                                    SUMMARY:Standup\n\
                                    UID:recurring@uid\n\
                                    DTSTAMP:19970114T000000Z\n\
                                    DTSTART:20180714T000000Z\n\
                                    DTEND:20180714T010000Z\n\
                                    RRULE:FREQ=DAILY;COUNT=3\n\
                                    END:VEVENT\n";

const STUB_EVENT_SINGLE: &str = "BEGIN:VEVENT\n\
                                 SUMMARY:Doctor Visit\n\
                                 UID:single@uid\n\
                                 DTSTAMP:19970114T170000Z\n\
                                 DTSTART:20180716T170000Z\n\
                                 DTEND:20180716T180000Z\n\
                                 END:VEVENT\n";

fn init() {
    kiwi_calendar::testing::init();

    // SAFETY: tests run with --test-threads=1.
    unsafe {
        std::env::set_var("TZ", "UTC");
        std::env::set_var("LC_ALL", "C");
        std::env::set_var("LANGUAGE", "C");
    }
}

/// Runs `f` with a default `GcalApplication` on a context of its own, as in tests/widgets_g1.rs.
/// It never starts up, so it needs no evolution-data-server and has no calendars.
fn with_application(f: impl FnOnce()) {
    glib::MainContext::new()
        .with_thread_default(|| {
            let app = GcalApplication::new();
            app.set_default();
            f();
        })
        .unwrap();
}

fn search(engine: &GcalSearchEngine, text: &str) -> GcalSearchModel {
    let query = format!("(contains? \"summary\" \"{text}\")");
    let model = glib::MainContext::default().block_on(engine.search(&query)).expect("search results");
    model.downcast().expect("a GcalSearchModel")
}

fn create_event_for_string(string: &str) -> Result<GcalEvent, glib::Error> {
    let component = eds::ECalComponent::new_from_string(string).expect("valid iCalendar string");
    let calendar = GcalStubCalendar::new()?;

    GcalEvent::new(Some(&calendar), &component)
}

/*********************************************************************************************************************/

// Bug 991
#[test]
fn timeline_expand_recurrences() {
    init();

    let timeline_default = GcalTimeline::new();
    assert!(timeline_default.expand_recurrences());

    let timeline_search = glib::Object::builder::<GcalTimeline>()
        .property("expand-recurrences", false)
        .build();
    assert!(!timeline_search.expand_recurrences());

    let calendar = GcalStubCalendar::new().unwrap();

    timeline_search.add_calendar(&calendar);
    assert!(!timeline_search.expand_recurrences());
}

/*********************************************************************************************************************/

// Bug 991
#[test]
fn calendar_monitor_expand_recurrences() {
    init();

    let calendar = GcalStubCalendar::new().unwrap();

    let monitor = GcalCalendarMonitor::new(&calendar);
    assert!(monitor.expand_recurrences());

    let monitor_no_recur = glib::Object::builder::<GcalCalendarMonitor>()
        .property("calendar", &calendar)
        .property("expand-recurrences", false)
        .build();
    assert!(!monitor_no_recur.expand_recurrences());
}

/*********************************************************************************************************************/

// Bug 991
// The subtitle code draws the calendar color circle with gtk::Snapshot, which needs GTK.
#[gtk::test]
fn search_hit_recurring_subtitle() {
    init();
    kiwi_calendar::testing::init_gtk();

    let event_recurring = create_event_for_string(STUB_EVENT_RECURRING).unwrap();
    assert!(event_recurring.has_recurrence());

    let event_single = create_event_for_string(STUB_EVENT_SINGLE).unwrap();
    assert!(!event_single.has_recurrence());

    let hit_recurring = GcalSearchHitEvent::new(&event_recurring);
    let subtitle = hit_recurring.subtitle();
    assert!(subtitle.is_some());
    assert!(subtitle.unwrap().contains(&gettext("Recurring")));

    let hit_single = GcalSearchHitEvent::new(&event_single);
    let subtitle = hit_single.subtitle();
    assert!(subtitle.is_some());
    assert!(!subtitle.unwrap().contains(&gettext("Recurring")));
}

/*********************************************************************************************************************/

#[gtk::test]
fn search_engine_unsubscribes_previous_search() {
    init();
    kiwi_calendar::testing::init_gtk();

    with_application(|| {
        let engine = GcalSearchEngine::new();

        let first = search(&engine, "first").downgrade();
        assert!(first.upgrade().is_some(), "the timeline holds the current search");

        let _second = search(&engine, "second");
        assert!(first.upgrade().is_none(), "the timeline still holds the previous search");
    });
}

#[gtk::test]
fn search_engine_range() {
    init();
    kiwi_calendar::testing::init_gtk();

    with_application(|| {
        let engine = GcalSearchEngine::new();
        let timezone = gcal_default_application().context().timezone();

        let before = glib::DateTime::now(&timezone).unwrap();
        let model = search(&engine, "range");
        let after = glib::DateTime::now(&timezone).unwrap();

        // Six months before and after now
        let range = GcalTimelineSubscriberExt::range(&model);
        assert!(range.start() >= before.add_months(-6).unwrap(), "{:?}", range.start());
        assert!(range.start() <= after.add_months(-6).unwrap(), "{:?}", range.start());
        assert!(range.end() >= before.add_months(6).unwrap(), "{:?}", range.end());
        assert!(range.end() <= after.add_months(6).unwrap(), "{:?}", range.end());
    });
}
