// test-utils.c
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

use std::cell::Cell;
use std::ffi::{CStr, CString};
use std::rc::Rc;

use adw::prelude::*;
use eds::prelude::*;

use kiwi_calendar::core::event::GcalEvent;
use kiwi_calendar::utils::date_time_utils::gcal_date_time_from_icaltime;
use kiwi_calendar::utils::utils::{
    gcal_util_ask_recurrence_modification_type, gcal_util_extract_meeting_url, gcal_util_get_alarm_trigger_minutes,
    gcal_util_get_first_weekday_iso, gcal_util_is_workday,
};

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

macro_rules! stub_calendar_vtz {
    ($dtstart:literal, $dtend:literal) => {
        concat!(
            "BEGIN:VCALENDAR\n",
            "VERSION:2.0\n",
            "METHOD:PUBLISH\n",
            "BEGIN:VTIMEZONE\n",
            "TZID:StubTz\n",
            "BEGIN:STANDARD\n",
            "DTSTART:16011028T030000\n",
            "RRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10\n",
            "TZOFFSETFROM:+0200\n",
            "TZOFFSETTO:+0100\n",
            "END:STANDARD\n",
            "BEGIN:DAYLIGHT\n",
            "DTSTART:16010325T020000\n",
            "RRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=3\n",
            "TZOFFSETFROM:+0100\n",
            "TZOFFSETTO:+0200\n",
            "END:DAYLIGHT\n",
            "END:VTIMEZONE\n",
            "BEGIN:VEVENT\n",
            "DTSTART;TZID=StubTz",
            $dtstart,
            "\n",
            "DTEND;TZID=StubTz",
            $dtend,
            "\n",
            "LOCATION:somewhere\n",
            "SEQUENCE:0\n",
            "UID:389584207457478\n",
            "DTSTAMP:20240608T184316Z\n",
            "SUMMARY:Test time zone\n",
            "CATEGORIES:\n",
            "END:VEVENT\n",
            "END:VCALENDAR\n"
        )
    };
}

fn init() {
    kiwi_calendar::testing::init();
    // SAFETY: tests run with --test-threads=1.
    unsafe { std::env::set_var("TZ", "UTC") };
}

/*********************************************************************************************************************/

#[test]
fn date_time_from_icaltime() {
    init();

    struct Event {
        string: &'static str,
        start: &'static str,
        end: &'static str,
    }

    let events = [
        Event {
            string: event_string_for_date!(
                ";TZID=America/New_York:20241209T170000",
                ";TZID=America/New_York:20241209T180000"
            ),
            start: "2024-12-09T17:00:00-05",
            end: "2024-12-09T18:00:00-05",
        },
        Event {
            string: event_string_for_date!(":20240709T170000Z", ":20240709T180000Z"),
            start: "2024-07-09T17:00:00Z",
            end: "2024-07-09T18:00:00Z",
        },
        // Virtual time zone in standard time
        Event {
            string: stub_calendar_vtz!(":20241103T103000", ":20241103T114500"),
            start: "2024-11-03T10:30:00+01",
            end: "2024-11-03T11:45:00+01",
        },
        // Virtual time zone with Daylight Saving Time
        Event {
            string: stub_calendar_vtz!(":20240603T103000", ":20240603T114500"),
            start: "2024-06-03T10:30:00+02",
            end: "2024-06-03T11:45:00+02",
        },
    ];

    for event in events {
        let comp = eds::ICalComponent::new_from_string(event.string).expect("valid iCalendar string");

        let dt_start = comp.get_dtstart().expect("DTSTART");
        let gdt_start = gcal_date_time_from_icaltime(&dt_start).expect("start date");

        let dt_end = comp.get_dtend().expect("DTEND");
        let gdt_end = gcal_date_time_from_icaltime(&dt_end).expect("end date");

        let start_str = gdt_start.format_iso8601().unwrap();
        let end_str = gdt_end.format_iso8601().unwrap();

        assert_eq!(start_str, event.start);
        assert_eq!(end_str, event.end);
    }
}

/*********************************************************************************************************************/

const GOOGLE_SAMPLE_DESCRIPTION: &str = concat!(
    "-::~:~::~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~::~:~::-\n",
    "Entrar com o Google Meet: https://meet.google.com/abc-defg-hij\n",
    "\n",
    "Saiba mais sobre o Meet em: https://support.google.com/a/users/answer/9282720\n",
    "\n",
    "Não edite esta seção.\n",
    "-::~:~::~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~::~:~::-"
);

const GOOGLE_SAMPLE_DESCRIPTION_WITH_COMMENT: &str = concat!(
    "TROLOLO\n",
    "-::~:~::~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~::~:~::-\n",
    "Entrar com o Google Meet: https://meet.google.com/abc-defg-hij\n",
    "\n",
    "Saiba mais sobre o Meet em: https://support.google.com/a/users/answer/9282720\n",
    "\n",
    "Não edite esta seção.\n",
    "-::~:~::~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~::~:~::-"
);

const TEAMS_SAMPLE_DESCRIPTION: &str = concat!(
    "________________________________________________________________________________\n",
    "Réunion Microsoft Teams\n",
    "Joindre : https://teams.microsoft.com/meet/12345678912345?p=0AbCdEfGjKLm1nOjTj\n",
    "Numéro de réunion : 123 456 789 123 45\n",
    "Code secret : abcdefgh\n",
    "________________________________\n",
    "Besoin d’aide?<https://aka.ms/JoinTeamsMeeting?omkt=fr-CA> | Référence système<https://teams.microsoft.com/l/meetup-join/19%3ameeting_KLMNTABC02UJKL5OC00ZWJhLThhNDgtYmJlYTI2ZTE5YzM0%40abc.v2/0?context=%7b%22Tid%22%3a%3f5f042f-920a-4035-8dc7-477b5dce3c73%22%2c%22Oid%22%3a%aa4dd47c-47a1-4a00-b766-6e5f83e7d367%22%7d>\n",
    "Pour les organisateurs : Options de réunion<https://teams.microsoft.com/meetingOptions/?organizerId=690add55-d0e3-4605-ac28-a3a08193c212&tenantId=43743467-968a-4ded-8250-afd003a4a407&threadId=19_meeting_Yjk5NTI0M2UtNjA5OC00ZWJhLThhNDgtYmJlYTI2ZTE5YzM0&messageId=100&language=fr-CA>\n",
    "________________________________________________________________________________"
);

#[test]
fn extract_meeting_url() {
    init();

    let (description, meeting_url) = gcal_util_extract_meeting_url(Some(GOOGLE_SAMPLE_DESCRIPTION));
    assert_eq!(description.as_deref(), Some(""));
    assert_eq!(meeting_url.as_deref(), Some("https://meet.google.com/abc-defg-hij"));

    let (description, meeting_url) = gcal_util_extract_meeting_url(Some(GOOGLE_SAMPLE_DESCRIPTION_WITH_COMMENT));
    assert_eq!(description.as_deref(), Some("TROLOLO\n"));
    assert_eq!(meeting_url.as_deref(), Some("https://meet.google.com/abc-defg-hij"));

    let (description, meeting_url) = gcal_util_extract_meeting_url(Some(TEAMS_SAMPLE_DESCRIPTION));
    assert_eq!(description.as_deref(), Some(""));
    assert_eq!(
        meeting_url.as_deref(),
        Some("https://teams.microsoft.com/meet/12345678912345?p=0AbCdEfGjKLm1nOjTj")
    );
}

#[test]
fn extract_meeting_url_offsets() {
    init();

    let google_delimiter = GOOGLE_SAMPLE_DESCRIPTION.lines().next().unwrap();
    let teams_delimiter = TEAMS_SAMPLE_DESCRIPTION.lines().next().unwrap();

    // The text before a section ends at the delimiter's byte offset, not that many characters
    let (description, meeting_url) = gcal_util_extract_meeting_url(Some(&format!("Tikšanās\n{GOOGLE_SAMPLE_DESCRIPTION}")));
    assert_eq!(description.as_deref(), Some("Tikšanās\n"));
    assert_eq!(meeting_url.as_deref(), Some("https://meet.google.com/abc-defg-hij"));

    let (description, meeting_url) = gcal_util_extract_meeting_url(Some(&format!("Réunion\n{TEAMS_SAMPLE_DESCRIPTION}")));
    assert_eq!(description.as_deref(), Some("Réunion\n"));
    assert_eq!(
        meeting_url.as_deref(),
        Some("https://teams.microsoft.com/meet/12345678912345?p=0AbCdEfGjKLm1nOjTj")
    );

    // The Google section is searched whatever the length of the text before it
    let prefix = format!("{}\n", "x".repeat(google_delimiter.len() + 9));
    let (description, meeting_url) = gcal_util_extract_meeting_url(Some(&format!("{prefix}{GOOGLE_SAMPLE_DESCRIPTION}")));
    assert_eq!(description.as_deref(), Some(prefix.as_str()));
    assert_eq!(meeting_url.as_deref(), Some("https://meet.google.com/abc-defg-hij"));

    // ... and only the section
    let outside = format!("{google_delimiter}\nNo link\n{google_delimiter}\nhttps://meet.google.com/abc-defg-hij");
    let (description, meeting_url) = gcal_util_extract_meeting_url(Some(&outside));
    assert_eq!(description.as_deref(), Some(""));
    assert_eq!(meeting_url, None);

    // A Teams URL ends at its newline, also with non-ASCII characters in it
    let teams = format!("{teams_delimiter}\nJoindre : https://teams.microsoft.com/meet/ä?p=1\nCode\n{teams_delimiter}");
    let (_, meeting_url) = gcal_util_extract_meeting_url(Some(&teams));
    assert_eq!(meeting_url.as_deref(), Some("https://teams.microsoft.com/meet/ä?p=1"));
}

/*********************************************************************************************************************/

fn event_with_alarm(trigger: &str) -> (GcalEvent, eds::ECalComponentAlarm) {
    let ics = format!(
        "BEGIN:VEVENT\n\
         SUMMARY:Stub event\n\
         UID:alarm@uid\n\
         DTSTAMP:19970114T170000Z\n\
         DTSTART:20180714T170000Z\n\
         DTEND:20180714T180000Z\n\
         BEGIN:VALARM\n\
         X-EVOLUTION-ALARM-UID:alarm-0\n\
         ACTION:DISPLAY\n\
         TRIGGER;RELATED=START:{trigger}\n\
         DESCRIPTION:Stub event\n\
         END:VALARM\n\
         END:VEVENT\n"
    );
    let component = eds::ECalComponent::new_from_string(&ics).expect("valid iCalendar string");
    let event = GcalEvent::new(None, &component).expect("a valid event");
    let alarm = event.alarms().into_iter().next().expect("one alarm");
    (event, alarm)
}

#[test]
fn alarm_trigger_minutes() {
    init();

    let minutes = |trigger| {
        let (event, alarm) = event_with_alarm(trigger);
        gcal_util_get_alarm_trigger_minutes(&event, &alarm)
    };

    assert_eq!(minutes("-PT15M"), 15);
    assert_eq!(minutes("-P1W"), 7 * 24 * 60);
    // Seconds count, rounded down to minutes
    assert_eq!(minutes("-P1DT1H5M10S"), 1505);
    // A trigger after the start is negative
    assert_eq!(minutes("PT15M"), -15);
}

/*********************************************************************************************************************/

#[gtk::test]
fn ask_recurrence_modification_type_responses() {
    init();
    kiwi_calendar::testing::init_gtk();

    let (event, _) = event_with_alarm("-PT15M");

    let window = adw::Window::new();
    let parent = gtk::Label::new(None);
    window.set_content(Some(&parent));
    window.present();

    let answered = Rc::new(Cell::new(false));
    let a = answered.clone();
    gcal_util_ask_recurrence_modification_type(&parent, &event, true, move |_, _| a.set(true));

    let dialog = window.visible_dialog().and_downcast::<adw::AlertDialog>().expect("the dialog");

    // Enter and Escape both pick the existing "close" (Cancel) response
    assert_eq!(dialog.close_response(), "close");
    assert_eq!(dialog.default_response().as_deref(), Some("close"));
    assert!(dialog.has_response("close"));
    assert!(!answered.get());

    window.destroy();
}

/*********************************************************************************************************************/

fn setlocale(locale: Option<&CStr>) -> Option<CString> {
    let locale = locale.map_or(std::ptr::null(), CStr::as_ptr);
    // SAFETY: tests run with --test-threads=1; the result is copied right away.
    unsafe {
        let current = libc::setlocale(libc::LC_ALL, locale);
        (!current.is_null()).then(|| CStr::from_ptr(current).to_owned())
    }
}

#[test]
fn test_first_weekday() {
    init();

    let test_cases = [
        (c"C", 7),           // Baseline standard (Sunday)
        (c"en_US.UTF-8", 7), // US Standard (Sunday)
        (c"de_DE.UTF-8", 1), // Euro Standard (Monday)
        (c"en_GB.UTF-8", 1), // UK Standard (Monday)
        (c"fa_IR.UTF-8", 6), // Iran, Somalia, Afghanistan (Saturday)
    ];

    let initial_locale = setlocale(None);

    for (locale_name, week_start_index) in test_cases {
        let locale_name_str = locale_name.to_string_lossy();

        if setlocale(Some(locale_name)).is_none() {
            glib::g_message!(None::<&str>, "Locale {} not installed. Skipping", locale_name_str);
            continue;
        }

        glib::g_message!(None::<&str>, "Testing locale {}", locale_name_str);
        assert_eq!(week_start_index, gcal_util_get_first_weekday_iso());
    }

    // restore locale
    setlocale(initial_locale.as_deref());
}

#[test]
fn is_workday() {
    init();

    let initial_locale = setlocale(None);

    // No known territory: Saturday and Sunday are the non-workdays
    setlocale(Some(c"C.UTF-8")).expect("the C.UTF-8 locale");
    let workdays: Vec<bool> = (1..=7).map(gcal_util_is_workday).collect();
    assert_eq!(workdays, [true, true, true, true, true, false, false]);

    // Iran rests on Thursday and Friday
    if setlocale(Some(c"fa_IR.UTF-8")).is_some() {
        let workdays: Vec<bool> = (1..=7).map(gcal_util_is_workday).collect();
        assert_eq!(workdays, [true, true, true, false, false, true, true]);
    } else {
        glib::g_message!(None::<&str>, "Locale fa_IR.UTF-8 not installed. Skipping");
    }

    assert!(!gcal_util_is_workday(0));
    assert!(!gcal_util_is_workday(8));

    // restore locale
    setlocale(initial_locale.as_deref());
}
