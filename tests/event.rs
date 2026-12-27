// test-event.c
//
// Copyright © 2018 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

// Bugs: https://gitlab.gnome.org/GNOME/gnome-calendar/-/issues/

mod common;

use std::cmp::Ordering;

use eds::prelude::*;
use gio::prelude::*;

use common::stub_calendar::GcalStubCalendar;
use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::core::event_attendee::GcalEventAttendee;
use kiwi_calendar::core::recurrence::GcalRecurrence;
use kiwi_calendar::enums::GcalEventAttendeeType;
use kiwi_calendar::utils::utils::gcal_util_get_email_from_mailto_uri;

// The stub calendar needs the "source" and "color" properties and id() of GcalCalendar:
// the tests below are ignored until core::calendar is ported.

const STUB_EVENT: &str = "BEGIN:VEVENT\n\
                          SUMMARY:Stub event\n\
                          UID:example@uid\n\
                          DTSTAMP:19970114T170000Z\n\
                          DTSTART:20180714T170000Z\n\
                          DTEND:20180715T035959Z\n\
                          END:VEVENT\n";

const STUB_EVENT_DTEND: &str = "BEGIN:VEVENT\n\
                                SUMMARY:Stub all day\n\
                                UID:example@uid\n\
                                DTSTART;VALUE=DATE:20231108\n\
                                DTEND;VALUE=DATE:20231109\n\
                                END:VEVENT\n";

const STUB_EVENT_NODTEND: &str = "BEGIN:VEVENT\n\
                                  SUMMARY:Stub all day\n\
                                  UID:example@uid\n\
                                  DTSTART;VALUE=DATE:20231108\n\
                                  END:VEVENT\n";

macro_rules! event_string_for_date {
    ($dtstart:literal, $dtend:literal) => {
        concat!(
            "BEGIN:VEVENT\n",
            "SUMMARY:Stub event\n",
            "UID:example@uid\n",
            "DTSTAMP:19970114T170000Z\n",
            "DTSTART",
            $dtstart,
            "\n",
            "DTEND",
            $dtend,
            "\n",
            "END:VEVENT\n"
        )
    };
}

macro_rules! event_string_for_date_start {
    ($dtstart:literal) => {
        event_string_for_date!($dtstart, ":20180715T035959Z")
    };
}

macro_rules! event_string_for_date_end {
    ($dtend:literal) => {
        event_string_for_date!(":19970101T170000Z", $dtend)
    };
}

const STUB_EVENT_WITH_ATTENDEES: &str = "BEGIN:VEVENT\n\
                                         UID:123456789@example.com\n\
                                         DTSTAMP:20240210T120000Z\n\
                                         DTSTART:20240215T150000Z\n\
                                         DTEND:20240215T160000Z\n\
                                         SUMMARY:Project Meeting\n\
                                         DESCRIPTION:Discuss project updates and next steps.\n\
                                         ORGANIZER;CN=Alice Smith;SENT-BY=\"MAILTO:jane_doe@host.com\":mailto:alice@example.com\n\
                                         ATTENDEE;CN=Bob Johnson;RSVP=TRUE;ROLE=REQ-PARTICIPANT:mailto:bob@example.com\n\
                                         ATTENDEE;CN=Carol Lee;RSVP=FALSE;ROLE=OPT-PARTICIPANT:mailto:carol@example.com\n\
                                         END:VEVENT\n";

const STUB_EVENT_WITH_RECURRENCE: &str = "BEGIN:VEVENT\n\
                                          SUMMARY:Stub event\n\
                                          UID:example@uid\n\
                                          DTSTAMP:19970114T000000Z\n\
                                          DTSTART:20180714T000000Z\n\
                                          DTEND:20180714T235959Z\n\
                                          RRULE;FREQ=DAILY;COUNT=3\n\
                                          RECURRENCE-ID:20180714T000000Z\n\
                                          END:VEVENT\n";

/*
 * Auxiliary methods
 */

fn set_tz(tz: &str) {
    // SAFETY: tests run with --test-threads=1.
    unsafe { std::env::set_var("TZ", tz) };
}

fn init() {
    kiwi_calendar::testing::init();
    set_tz("UTC");
}

fn create_event_for_string(string: &str) -> Result<GcalEvent, glib::Error> {
    let component = eds::ECalComponent::new_from_string(string).expect("valid iCalendar string");
    let calendar = GcalStubCalendar::new()?;

    GcalEvent::new(Some(&calendar), &component)
}

fn utc(year: i32, month: i32, day: i32, hour: i32, minute: i32, seconds: f64) -> glib::DateTime {
    glib::DateTime::from_utc(year, month, day, hour, minute, seconds).unwrap()
}

/*********************************************************************************************************************/

#[test]
fn event_new() {
    init();

    let event = create_event_for_string(STUB_EVENT);

    assert!(event.is_ok(), "{:?}", event.err());
}

/*********************************************************************************************************************/

#[test]
fn event_clone() {
    init();

    let event = create_event_for_string(STUB_EVENT).unwrap();

    let clone1 = event.new_from_event();
    assert!(clone1.is_some());

    event.set_summary(Some("Another summary"));

    let clone2 = event.new_from_event();
    assert!(clone2.is_some());
}

/*********************************************************************************************************************/

#[test]
fn event_uid() {
    init();

    let event = create_event_for_string(STUB_EVENT).unwrap();

    assert_eq!(event.uid(), "stub:example@uid");
}

/*********************************************************************************************************************/

#[test]
fn event_summary() {
    init();

    let event = create_event_for_string(STUB_EVENT).unwrap();

    assert_eq!(event.summary(), "Stub event");
}

/*********************************************************************************************************************/

// Bug 327
#[test]
fn event_no_dtend() {
    init();

    let event_dtend = create_event_for_string(STUB_EVENT_DTEND).unwrap();
    let event_nodtend = create_event_for_string(STUB_EVENT_NODTEND).unwrap();
    let end_dtend = event_dtend.date_end();
    let end_nodtend = event_nodtend.date_end();

    // assert event with DTEND is working correctly
    assert!(event_dtend.all_day());

    // assert event without DTEND is working correctly, has a date_end assigned
    // for all day
    assert!(event_nodtend.all_day());

    // The event without dtend should be all day and should have the same
    // date_end than the event that explicitly specified it.
    assert_eq!(end_dtend, end_nodtend);
}

/*********************************************************************************************************************/

#[test]
fn event_date_start() {
    init();

    let start_dates = [
        (event_string_for_date_start!(":20160229T000000Z"), utc(2016, 2, 29, 0, 0, 0.)),
        (event_string_for_date_start!(":20180228T170000Z"), utc(2018, 2, 28, 17, 0, 0.)),
        (event_string_for_date_start!(":20180714T170000Z"), utc(2018, 7, 14, 17, 0, 0.)),
    ];

    for (string, dtstart) in start_dates {
        let event = create_event_for_string(string).unwrap();

        assert_eq!(event.date_start(), dtstart);
    }
}

/*********************************************************************************************************************/

#[test]
fn event_date_end() {
    init();

    let end_dates = [
        (event_string_for_date_end!(":20160229T000000Z"), utc(2016, 2, 29, 0, 0, 0.)),
        (event_string_for_date_end!(":20180228T170000Z"), utc(2018, 2, 28, 17, 0, 0.)),
        (event_string_for_date_end!(":20180714T170000Z"), utc(2018, 7, 14, 17, 0, 0.)),
    ];

    for (string, dtend) in end_dates {
        let event = create_event_for_string(string).unwrap();

        assert_eq!(event.date_end(), dtend);
    }
}

/*********************************************************************************************************************/

#[test]
fn event_date_singleday() {
    init();

    let events = [
        event_string_for_date!(":20160229T000000Z", ":20160229T030000Z"),
        event_string_for_date!(":20160229T000000Z", ":20160301T000000Z"),
        event_string_for_date!(":20160229T000000Z", ":20160229T235959Z"),
    ];

    for string in events {
        let event = create_event_for_string(string).unwrap();

        assert!(!event.is_multiday());
    }
}

/*********************************************************************************************************************/

#[test]
fn event_date_multiday() {
    init();

    let events = [
        event_string_for_date!(":20160229T000000Z", ":20160302T000001Z"),
        event_string_for_date!(":20160229T020000Z", ":20160310T004500Z"),
    ];

    for string in events {
        let event = create_event_for_string(string).unwrap();

        assert!(event.is_multiday());
    }
}

/*********************************************************************************************************************/

// Bug 172
#[test]
fn event_date_create_tzid() {
    init();

    let event_str = event_string_for_date!(";TZID=Europe/London:20170818T010000", ";TZID=Europe/London:20170818T020000");

    let event = create_event_for_string(event_str).unwrap();

    let comp = event.component();
    let dt_end = comp.get_dtend().unwrap();
    assert_eq!(dt_end.get_tzid().as_deref(), Some("Europe/London"));

    let ical_comp = comp.get_icalcomponent().unwrap();

    let ical_string = ical_comp.as_ical_string().unwrap();
    assert!(ical_string.contains("DTSTART;TZID=Europe/London:20170818T010000\r\n"));
    assert!(ical_string.contains("DTEND;TZID=Europe/London:20170818T020000\r\n"));

    // Edit the event to check that the modification is stored correctly
    set_tz("Europe/London");

    let tz = glib::TimeZone::from_identifier(Some("Europe/London")).unwrap();
    let datetime = glib::DateTime::new(&tz, 2017, 8, 18, 3, 0, 0.).unwrap();
    event.set_date_end(&datetime);

    let ical_string = ical_comp.as_ical_string().unwrap();
    assert!(ical_string.contains("DTSTART;TZID=Europe/London:20170818T010000\r\n"));
    assert!(ical_string.contains("DTEND;TZID=/freeassociation.sourceforge.net/Europe/London:\r\n 20170818T030000\r\n"));

    set_tz("UTC");
}

/*********************************************************************************************************************/

// A zone libical does not know must not shift the event: the instant is stored in UTC
#[test]
fn event_date_offset_zone() {
    init();

    let event = create_event_for_string(STUB_EVENT).unwrap();

    let tz = glib::TimeZone::from_offset(3600);
    let datetime = glib::DateTime::new(&tz, 2018, 7, 14, 19, 0, 0.).unwrap();
    event.set_date_start(&datetime);

    let ical_string = event.component().get_icalcomponent().unwrap().as_ical_string().unwrap();
    assert!(ical_string.contains("DTSTART:20180714T180000Z\r\n"), "{ical_string}");
}

/*********************************************************************************************************************/

// Bug 171
#[test]
fn event_date_check_tz() {
    init();

    let timezones = [
        (STUB_EVENT_DTEND, "UTC"),
        (
            event_string_for_date!(";TZID=America/New_York:20240709T170000", ";TZID=America/New_York:20240709T180000"),
            "America/New_York",
        ),
        (
            event_string_for_date!(";TZID=Australia/Melbourne:20240709T170000", ";TZID=Australia/Melbourne:20240709T180000"),
            "Australia/Melbourne",
        ),
        (event_string_for_date!(":20240709T170000", ":20240709T180000"), "Europe/London"),
        (event_string_for_date!(":20240709T180000Z", ":20240709T190000Z"), "UTC"),
    ];

    for (string, tz) in timezones {
        // Change environment variable to test local timezone, when it's the case.
        set_tz("Europe/London");

        let event = create_event_for_string(string);

        set_tz("UTC");
        let event = event.unwrap();

        let date_start = event.date_start().timezone();
        let date_end = event.date_end().timezone();

        assert_eq!(date_start.identifier(), tz);
        assert_eq!(date_end.identifier(), tz);
    }
}

/*********************************************************************************************************************/

#[test]
fn event_get_attendees() {
    init();

    // "ATTENDEE;CN=Bob Johnson;RSVP=TRUE;ROLE=REQ-PARTICIPANT:mailto:bob@example.com\n"
    // "ATTENDEE;CN=Carol Lee;RSVP=FALSE;ROLE=OPT-PARTICIPANT:mailto:carol@example.com\n"
    let event = create_event_for_string(STUB_EVENT_WITH_ATTENDEES).unwrap();

    let attendees = event.attendees().expect("attendees");

    for i in 0..attendees.n_items() {
        let at = attendees.item(i).and_downcast::<GcalEventAttendee>().unwrap();

        assert!(at.name().is_some());
        assert!(at.uri().is_some());
        assert_ne!(at.attendee_type(), GcalEventAttendeeType::None);
    }

    // organizer should be set
    // "ORGANIZER;CN=Alice Smith;SENT-BY=\"MAILTO:jane_doe@host.com\":mailto:alice@example.com\n"
    let organizer = event.organizer().expect("organizer");
    assert_eq!(organizer.name().as_deref(), Some("Alice Smith"));
    assert_eq!(organizer.sent_by().as_deref(), Some("MAILTO:jane_doe@host.com"));
    assert_eq!(organizer.uri().as_deref(), Some("mailto:alice@example.com"));

    let uri_trimmed = gcal_util_get_email_from_mailto_uri(organizer.uri().as_deref());
    assert_eq!(uri_trimmed.as_deref(), Some("alice@example.com"));
}

/*********************************************************************************************************************/

fn dt_add_second_random(dt: &glib::DateTime) -> glib::DateTime {
    let mut seconds = 0;
    while seconds == 0 {
        // numbers chosen to cover a fair amount of years
        seconds = glib::random_int_range(-1000000000, 1000000000);
    }

    dt.add_seconds(seconds as f64).unwrap()
}

// Bug 1612
#[test]
fn event_schedule_equal() {
    init();

    let events = [
        event_string_for_date!(":20160229T000000Z", ":20160229T030000Z"),
        event_string_for_date!(":20160229T000000Z", ":20160301T000000Z"),
        event_string_for_date!(":20160229T000000Z", ":20160229T235959Z"),
        event_string_for_date!(":20160229T000000Z", ":20160302T000001Z"),
        event_string_for_date!(":20160229T020000Z", ":20160310T004500Z"),
        STUB_EVENT_WITH_RECURRENCE,
    ];

    for string in events {
        let event_orig = create_event_for_string(string).unwrap();
        let event_mod = create_event_for_string(string).unwrap();

        assert!(event_orig.schedule_equal(&event_mod));

        let dt_start = event_mod.date_start();
        let dt_end = event_mod.date_end();

        // == type changed ==

        // use a separate event instance in case flipping the type also changes the stored date time
        {
            let event_mod_mod = event_mod.new_from_event().unwrap();

            event_mod_mod.set_all_day(!event_mod_mod.all_day());

            assert!(!event_orig.schedule_equal(&event_mod_mod));
        }

        // == start and/or end date time changed ==

        // poor person's fuzz test I suppose
        for _ in 0..10 {
            let dt_start_mod = dt_add_second_random(&dt_start);
            let dt_end_mod = dt_add_second_random(&dt_end);

            event_mod.set_date_start(&dt_start_mod);
            assert!(!event_orig.schedule_equal(&event_mod));

            event_mod.set_date_start(&dt_start);
            assert!(event_orig.schedule_equal(&event_mod));

            event_mod.set_date_end(&dt_end_mod);
            assert!(!event_orig.schedule_equal(&event_mod));

            event_mod.set_date_end(&dt_end);
            assert!(event_orig.schedule_equal(&event_mod));
        }

        // == start and/or end timezone changed ==

        {
            let melbourne = glib::TimeZone::from_identifier(Some("Australia/Melbourne")).unwrap();
            let dt_start_mod = dt_start.to_timezone(&melbourne).unwrap();
            let dt_end_mod = dt_end.to_timezone(&melbourne).unwrap();

            event_mod.set_date_start(&dt_start_mod);
            assert!(!event_orig.schedule_equal(&event_mod));

            event_mod.set_date_start(&dt_start);
            assert!(event_orig.schedule_equal(&event_mod));

            event_mod.set_date_end(&dt_end_mod);
            assert!(!event_orig.schedule_equal(&event_mod));

            event_mod.set_date_end(&dt_end);
            assert!(event_orig.schedule_equal(&event_mod));
        }

        // == recurrence changed ==

        if event_mod.has_recurrence() {
            let no_rec = GcalRecurrence::new();

            event_mod.set_recurrence(Some(&no_rec));
        } else {
            let comp = eds::ECalComponent::new_from_string(STUB_EVENT_WITH_RECURRENCE).unwrap();
            let some_rec = GcalRecurrence::parse_recurrence_rules(&comp);

            event_mod.set_recurrence(some_rec.as_ref());
        }

        assert!(!event_orig.schedule_equal(&event_mod));

        // event_mod uses different recurrence now, don't add additional tests below
    }
}

/*********************************************************************************************************************/

#[test]
fn event_compare() {
    init();

    let create = |string| create_event_for_string(string).unwrap();
    // In the expected order: all day, then the earlier start, then the shorter event
    let events = [
        create(event_string_for_date!(";VALUE=DATE:20260402", ";VALUE=DATE:20260403")),
        create(event_string_for_date!(":20260401T080000Z", ":20260401T120000Z")),
        create(event_string_for_date!(":20260401T090000Z", ":20260401T093000Z")),
        create(event_string_for_date!(":20260401T090000Z", ":20260401T100000Z")),
    ];

    for (i, event1) in events.iter().enumerate() {
        for (j, event2) in events.iter().enumerate() {
            assert_eq!(event1.compare(event2), i.cmp(&j), "{i} {j}");
        }
    }
}

/*********************************************************************************************************************/

// Differences of more than 2^31 seconds must not wrap around
#[test]
fn event_compare_with_current_far_apart() {
    init();

    let near = create_event_for_string(event_string_for_date!(":19710101T000000Z", ":19710101T010000Z")).unwrap();
    let far = create_event_for_string(event_string_for_date!(":21000101T000000Z", ":21000101T010000Z")).unwrap();

    assert_eq!(far.compare_with_current(&near, 0), Ordering::Greater);
    assert_eq!(near.compare_with_current(&far, 0), Ordering::Less);

    let now = utc(2200, 1, 1, 0, 0, 0.).to_unix();
    assert_eq!(near.compare_with_current(&far, now), Ordering::Greater);
    assert_eq!(far.compare_with_current(&near, now), Ordering::Less);
}
