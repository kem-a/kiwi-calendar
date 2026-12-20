// gcal-utils.c
//
// Copyright (C) 2012 - Erick Pérez Castellanos
//
// This program is free software; you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation; either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program. If not, see <http://www.gnu.org/licenses/>.

// Not ported as functions: `gcal_clear_timeout` and `gcal_clear_signal_handler` (use
// `Option<glib::SourceId>::take()` / `Option<glib::SignalHandlerId>::take()`), and the
// autoptr cleanup macros. `nl_langinfo` items follow glibc (HAVE_ALTMON and
// HAVE__NL_TIME_FIRST_WEEKDAY); the non-glibc fallbacks are not ported.

use std::ffi::CStr;

use adw::prelude::*;
use eds::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, graphene, gsk};

use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::core::event::GcalEvent;
use crate::core::manager::GcalManager;
use crate::core::recurrence::GcalRecurrenceModType;
use crate::enums::GcalWeekDay;
use crate::gui::application::GcalApplication;
use crate::gui::event_widget::GcalEventWidget;
use crate::i18n::{gettext, gettext_noop};
use crate::utils::date_time_utils::{gcal_date_time_is_date, gcal_date_time_to_icaltime, gcal_timezone_to_icaltimezone};

const G_LOG_DOMAIN: &str = "Utils";

pub const GCAL_N_WEEKDAYS: i32 = 7;
pub const GCAL_MINUTES_PER_DAY: i32 = 1440;
pub const GCAL_MAX_MINUTES: i32 = GCAL_N_WEEKDAYS * GCAL_MINUTES_PER_DAY;

/// `GCAL_ALIGNED`: rounds to the pixel center.
pub fn gcal_aligned(x: f64) -> f64 {
    x.round() + 0.5
}

/// `GCAL_NTH_WEEKDAY`: days after the first weekday, for use with `glib::DateTime`.
pub fn gcal_nth_weekday(weekday: i32, first_weekday: i32) -> i32 {
    (weekday - first_weekday + GCAL_N_WEEKDAYS) % GCAL_N_WEEKDAYS
}

/// `GCAL_DEFAULT_APPLICATION`.
pub fn gcal_default_application() -> GcalApplication {
    gio::Application::default()
        .expect("no default GApplication")
        .downcast::<GcalApplication>()
        .expect("the default GApplication is not a GcalApplication")
}

/// `GcalAskRecurrenceCallback`: receives `GcalRecurrenceModType::None` on cancel.
pub type GcalAskRecurrenceCallback = Box<dyn FnOnce(&GcalEvent, GcalRecurrenceModType)>;

// glibc `_NL_ITEM (LC_TIME, index)` items the libc crate does not export.
const fn nl_time_item(index: libc::nl_item) -> libc::nl_item {
    (libc::LC_TIME << 16) | index
}

const NL_TIME_WEEK_1STDAY: libc::nl_item = nl_time_item(0x66);
const NL_TIME_FIRST_WEEKDAY: libc::nl_item = nl_time_item(0x68);

// ALTMON_* are the correct way to obtain the month names in nominative case,
// standalone, without the day number, as used in the calendar header. This is
// obligatory in some languages (Slavic, Baltic, Greek, etc.).
const ALTMON_1: libc::nl_item = nl_time_item(0x6f);

const AB_DAY: [libc::nl_item; GCAL_N_WEEKDAYS as usize] = [
    libc::ABDAY_1,
    libc::ABDAY_2,
    libc::ABDAY_3,
    libc::ABDAY_4,
    libc::ABDAY_5,
    libc::ABDAY_6,
    libc::ABDAY_7,
];

fn langinfo(item: libc::nl_item) -> glib::GString {
    // SAFETY: nl_langinfo returns a NUL-terminated string owned by the C library.
    let value = unsafe { CStr::from_ptr(libc::nl_langinfo(item)) };
    value.to_string_lossy().as_ref().into()
}

/// `g_strstrip`: removes leading and trailing ASCII whitespace.
fn g_strstrip(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'))
}

/// Abbreviated weekday name, `i` from 0 (Sunday) to 6.
pub fn gcal_util_get_weekday(i: i32) -> glib::GString {
    langinfo(AB_DAY[i as usize])
}

/// Month name, `i` from 0 (January) to 11.
pub fn gcal_util_get_month_name(i: i32) -> glib::GString {
    assert!((0..12).contains(&i), "invalid month index {i}");
    langinfo(ALTMON_1 + i)
}

/// Creates a circle of `size` x `size` filled with `color`.
pub fn gcal_util_get_circle_paintable_from_color(color: &gdk::RGBA, size: i32) -> gdk::Paintable {
    let snapshot = gtk::Snapshot::new();
    let bounds = graphene::Rect::new(0.0, 0.0, size as f32, size as f32);

    snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(bounds, size as f32 / 2.0));

    snapshot.append_color(color, &bounds);

    snapshot.pop();

    snapshot
        .to_paintable(Some(&graphene::Size::new(size as f32, size as f32)))
        .expect("the snapshot has content")
}

/// Concatenates the descriptions of `component`, separated by `joint_char`.
pub fn gcal_util_get_desc_from_component(component: &eds::ECalComponent, joint_char: &str) -> Option<glib::GString> {
    let mut desc: Option<String> = None;

    for text in component.get_descriptions() {
        let value = text.get_value();

        desc = match desc {
            // g_strconcat() stops at a NULL value
            Some(desc) => Some(format!("{desc}{joint_char}{}", value.as_deref().unwrap_or(""))),
            None => value.map(String::from),
        };
    }

    desc.map(|desc| g_strstrip(&desc).into())
}

/// The locale's first weekday, from 1 (Monday) to 7 (Sunday).
///
/// Prefer `GcalContext::week_start_day()`, which follows the desktop setting.
pub fn gcal_util_get_first_weekday_iso() -> i32 {
    // SAFETY: nl_langinfo returns a pointer into the locale data; this item is a string.
    let first_weekday = unsafe { *libc::nl_langinfo(NL_TIME_FIRST_WEEKDAY) } as i32;

    // _NL_TIME_WEEK_1STDAY is a number returned in place of the pointer (a C union)
    let pointer = unsafe { libc::nl_langinfo(NL_TIME_WEEK_1STDAY) } as usize;
    let bytes = pointer.to_ne_bytes();
    let week_origin = u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);

    let iso_week_base = match week_origin {
        19971130 => 7, // Sunday
        19971201 => 1, // Monday
        19971129 => 6, // unusual: Saturday
        _ => {
            glib::g_warning!(G_LOG_DOMAIN, "Unknown value of _NL_TIME_WEEK_1STDAY.\n");
            7 // default to Sunday (19971130)
        }
    };

    ((iso_week_base - 1 + (first_weekday - 1)) % GCAL_N_WEEKDAYS) + 1
}

/// Creates a component with the provided details. `final_date` may be `None`.
pub fn gcal_util_build_component_from_details(
    summary: &str,
    initial_date: &glib::DateTime,
    final_date: Option<&glib::DateTime>,
) -> eds::ECalComponent {
    let event = eds::ECalComponent::new().expect("e_cal_component_new");
    event.set_new_vtype(eds::ffi::E_CAL_COMPONENT_EVENT);

    // Check if the event is all day. Notice that it can be all day even
    // without the final date.
    let all_day = gcal_date_time_is_date(initial_date) && final_date.is_none_or(gcal_date_time_is_date);

    // When the event is all day, we consider UTC timezone by default. Otherwise,
    // we always use the system timezone to create new events
    let tz = if all_day {
        eds::ICalTimezone::get_utc_timezone()
    } else {
        Some(gcal_timezone_to_icaltimezone(&gcal_util_get_app_timezone_or_local()))
    };
    let tzid = tz.as_ref().and_then(|tz| tz.get_tzid());

    // Start date
    let itt = gcal_date_time_to_icaltime(initial_date);
    itt.set_timezone(tz.as_ref());
    itt.set_is_date(all_day);
    let dt = eds::ECalComponentDateTime::new_take(itt, tzid.as_deref());
    event.set_dtstart(Some(&dt));

    // End date
    let final_date = match final_date {
        Some(final_date) => final_date.clone(),
        None => initial_date.add_days(1).expect("end date in the GDateTime range"),
    };

    let itt = gcal_date_time_to_icaltime(&final_date);
    itt.set_timezone(tz.as_ref());
    itt.set_is_date(all_day);
    let dt = eds::ECalComponentDateTime::new_take(itt, tzid.as_deref());
    event.set_dtend(Some(&dt));

    // Summary
    let summ = eds::ECalComponentText::new(Some(summary), None).expect("e_cal_component_text_new");
    event.set_summary(&summ);

    event.commit_sequence();

    event
}

/// Formats the UTC offset (seconds or microseconds) to a string that `GTimeZone` can
/// parse, e.g. "-0300" or "+0530".
pub fn gcal_util_format_utc_offset(offset: i64) -> glib::GString {
    let mut offset = offset;
    let mut sign = "+";

    if offset < 0 {
        offset = -offset;
        sign = "-";
    }

    // offset can be seconds or microseconds
    if offset >= 1000000 {
        offset /= 1000000;
    }

    let hours = (offset / 3600) as i32;
    let minutes = ((offset % 3600) / 60) as i32;
    let seconds = (offset % 60) as i32;

    if seconds > 0 {
        format!("{sign}{hours:02}{minutes:02}{seconds:02}").into()
    } else {
        format!("{sign}{hours:02}{minutes:02}").into()
    }
}

/// Minutes before the event the alarm triggers, or -1.
pub fn gcal_util_get_alarm_trigger_minutes(event: &GcalEvent, alarm: &eds::ECalComponentAlarm) -> i32 {
    // We only support alarms relative to the start date, and solely
    // ignore whetever different it may be.
    let Some(trigger) = alarm
        .get_trigger()
        .filter(|trigger| trigger.get_kind() == eds::ffi::E_CAL_COMPONENT_ALARM_TRIGGER_RELATIVE_START)
    else {
        return -1;
    };

    let (days, hours, minutes, seconds) = trigger.get_duration().map_or((0, 0, 0, 0), |duration| {
        (
            duration.get_days() + duration.get_weeks() * GCAL_N_WEEKDAYS as u32,
            duration.get_hours(),
            duration.get_minutes(),
            duration.get_seconds(),
        )
    });

    // C negates the unsigned values. Days, hours and minutes become negative ints, but the
    // seconds go to a double as 2^32 - seconds (C bug kept for parity).
    let date_start = event.date_start();
    let alarm_dt = date_start.add_full(
        0,
        0,
        days.wrapping_neg() as i32,
        hours.wrapping_neg() as i32,
        minutes.wrapping_neg() as i32,
        seconds.wrapping_neg() as f64,
    );

    alarm_dt.map_or(0, |alarm_dt| date_start.difference(&alarm_dt).as_minutes() as i32)
}

const NO_WORK_DAY_PER_LOCALE: [(&str, GcalWeekDay); 27] = [
    ("AE", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // United Arab Emirates
    ("AF", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Afghanistan
    ("BD", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Bangladesh
    ("BH", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Bahrain
    ("BN", GcalWeekDay::SUNDAY.union(GcalWeekDay::FRIDAY)),     // Brunei Darussalam
    ("CR", GcalWeekDay::SATURDAY),                              // Costa Rica
    ("DJ", GcalWeekDay::FRIDAY),                                // Djibouti
    ("DZ", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Algeria
    ("EG", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Egypt
    ("GN", GcalWeekDay::SATURDAY),                              // Equatorial Guinea
    ("HK", GcalWeekDay::SATURDAY),                              // Hong Kong
    ("IL", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Israel
    ("IQ", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Iraq
    ("IR", GcalWeekDay::THURSDAY.union(GcalWeekDay::FRIDAY)),   // Iran
    ("KW", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Kuwait
    ("KZ", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Kazakhstan
    ("LY", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Libya
    ("MX", GcalWeekDay::SATURDAY),                              // Mexico
    ("MY", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Malaysia
    ("NP", GcalWeekDay::SATURDAY),                              // Nepal
    ("OM", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Oman
    ("QA", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Qatar
    ("SA", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Saudi Arabia
    ("SU", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Sudan
    ("SY", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Syria
    ("UG", GcalWeekDay::SUNDAY),                                // Uganda
    ("YE", GcalWeekDay::FRIDAY.union(GcalWeekDay::SATURDAY)),   // Yemen
];

/// Whether `day`, the ISO 8601 day of a week (1 Monday, 7 Sunday), is a workday in the
/// territory of the LC_TIME locale.
pub fn gcal_util_is_workday(day: u32) -> bool {
    if !(1..=GCAL_N_WEEKDAYS as u32).contains(&day) {
        return false;
    }

    let mut no_work_days = GcalWeekDay::SATURDAY | GcalWeekDay::SUNDAY;

    // C bug kept for parity: GcalWeekDay starts at MONDAY = 1 << 0, but the test below is
    // 1 << day, so each day is checked against the next day's flag (Friday reads SATURDAY,
    // Saturday reads SUNDAY, Sunday reads no flag).
    let is_workday = |no_work_days: GcalWeekDay| no_work_days.bits() & (1 << day) == 0;

    // SAFETY: a NULL locale only queries the current one.
    let locale = unsafe { libc::setlocale(libc::LC_TIME, std::ptr::null()) };
    // SAFETY: setlocale returns NULL or a NUL-terminated string.
    let locale = (!locale.is_null()).then(|| unsafe { CStr::from_ptr(locale) }.to_bytes());

    let Some(locale) = locale.filter(|locale| String::from_utf8_lossy(locale).chars().count() >= 5) else {
        glib::g_warning!(
            G_LOG_DOMAIN,
            "Locale is unset or lacks territory code, assuming Saturday and Sunday as non workdays"
        );
        return is_workday(no_work_days);
    };

    let territory = &locale[3..5];

    if let Some((_, days)) = NO_WORK_DAY_PER_LOCALE.iter().find(|(code, _)| code.as_bytes() == territory) {
        no_work_days = *days;
    }

    is_workday(no_work_days)
}

/// The `GcalEventWidget` children of `widget` matching `uid` and, depending on `mod_`,
/// the other instances of the same recurring event.
pub fn gcal_util_filter_children_by_uid_and_modtype(
    widget: &impl IsA<gtk::Widget>,
    mod_: GcalRecurrenceModType,
    uid: &str,
) -> Vec<GcalEventWidget> {
    // Safeguard against stray widgets
    let event_widgets = || {
        std::iter::successors(widget.first_child(), |child| child.next_sibling())
            .filter_map(|child| child.downcast::<GcalEventWidget>().ok())
    };

    let mut result = Vec::new();
    let mut event = None;

    // First pass: find the GcalEvent
    for event_widget in event_widgets() {
        let Some(ev) = event_widget.event() else { continue };

        if ev.uid() == uid {
            result.push(event_widget);
            event = Some(ev);
        }
    }

    // Second pass: find the other related events
    if let Some(event) = event.filter(|_| mod_ != GcalRecurrenceModType::ThisOnly) {
        let calendar_id = event.calendar().map(|calendar| calendar.id()).unwrap_or_default();
        let component_uid = event.component().get_id().and_then(|id| id.get_uid()).unwrap_or_default();
        let id_prefix = format!("{calendar_id}:{component_uid}");

        for event_widget in event_widgets() {
            let Some(ev) = event_widget.event() else { continue };
            let ev_uid = ev.uid();

            if ev_uid == uid {
                continue;
            }

            if !ev_uid.starts_with(&id_prefix) {
                continue;
            }

            match mod_ {
                GcalRecurrenceModType::All => result.push(event_widget),
                GcalRecurrenceModType::ThisAndFuture => {
                    if event.date_start() < ev.date_start() {
                        result.push(event_widget);
                    }
                }
                _ => {}
            }
        }
    }

    // C prepends to a GList
    result.reverse();
    result
}

fn create_dbus_proxy(connection: &gio::DBusConnection, name: &str, object_path: &str) -> Option<gio::DBusProxy> {
    gio::DBusProxy::new_sync(
        connection,
        gio::DBusProxyFlags::NONE,
        None,
        Some(name),
        object_path,
        "org.gtk.Actions",
        gio::Cancellable::NONE,
    )
    .ok()
}

/// Opens `panel_id` in GNOME Settings. `action` may be `None`.
pub fn gcal_util_launch_gnome_settings(connection: &gio::DBusConnection, panel_id: &str, action: Option<&str>) {
    assert!(!panel_id.is_empty());

    let builder = vec![action.unwrap_or("").to_variant()];

    let array = vec![(panel_id, builder).to_variant()];

    let params = glib::Variant::tuple_from_iter([
        "launch-panel".to_variant(),
        array.to_variant(),
        glib::VariantDict::new(None).end(),
    ]);

    // Fallback for old GNOME versions
    let proxy = create_dbus_proxy(connection, "org.gnome.Settings", "/org/gnome/Settings")
        .or_else(|| create_dbus_proxy(connection, "org.gnome.ControlCenter", "/org/gnome/ControlCenter"));

    let Some(proxy) = proxy else {
        glib::g_warning!(G_LOG_DOMAIN, "Couldn't open panel '{}'", panel_id);
        return;
    };

    let _ = proxy.call_sync("Activate", Some(&params), gio::DBusCallFlags::NONE, -1, gio::Cancellable::NONE);
}

pub fn gcal_util_format_filename_for_display(filename: &str) -> glib::GString {
    let name = filename.rfind('.').map_or(filename, |i| &filename[..i]);
    name.replace('_', " ").trim().into()
}

/// `g_strstr_len`: byte offset of `needle`; a negative `haystack_len` searches the whole string.
fn strstr_len(haystack: &str, haystack_len: isize, needle: &str) -> Option<usize> {
    let bytes = haystack.as_bytes();
    let bytes = match usize::try_from(haystack_len) {
        Ok(len) => &bytes[..len.min(bytes.len())],
        Err(_) => bytes,
    };

    bytes.windows(needle.len()).position(|window| window == needle.as_bytes())
}

/// `g_utf8_substring (s, 0, n_chars)`, stopping at the end of `s`.
fn utf8_prefix(s: &str, n_chars: usize) -> glib::GString {
    s.chars().take(n_chars).collect::<String>().into()
}

const GOOGLE_DELIMITER: &str =
    "-::~:~::~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~:~::~:~::-";

const TEAMS_DELIMITER: &str =
    "________________________________________________________________________________";

// C bugs kept for parity in both sections: the byte offset of the first delimiter is passed
// to g_utf8_substring() as a character count.
fn gcal_util_extract_google_section(description: &str) -> Option<(glib::GString, Option<glib::GString>)> {
    let first_delimiter = description.find(GOOGLE_DELIMITER)?;

    let delimiter_len = GOOGLE_DELIMITER.len();
    let google_section = &description[first_delimiter + delimiter_len..];
    google_section.find(GOOGLE_DELIMITER)?;

    let actual_description = utf8_prefix(description, first_delimiter);

    // C bug kept for parity: the search length is the text before the section minus the
    // delimiter length, unbounded when negative.
    let meet_url_start = strstr_len(
        google_section,
        first_delimiter as isize - delimiter_len as isize,
        "https://meet.google.com",
    );
    let meeting_url =
        meet_url_start.map(|start| utf8_prefix(&google_section[start..], "https://meet.google.com/xxx-xxxx-xxx".len()));

    Some((actual_description, meeting_url))
}

fn gcal_util_extract_teams_section(description: &str) -> Option<(glib::GString, Option<glib::GString>)> {
    let first_delimiter = description.find(TEAMS_DELIMITER)?;

    let delimiter_len = TEAMS_DELIMITER.len();
    let teams_section = &description[first_delimiter + delimiter_len..];
    let last_delimiter = first_delimiter + delimiter_len + teams_section.find(TEAMS_DELIMITER)?;

    let actual_description = utf8_prefix(description, first_delimiter);

    let meet_url_start = strstr_len(
        teams_section,
        (last_delimiter - first_delimiter) as isize,
        "https://teams.microsoft.com",
    );
    let meeting_url = meet_url_start.map(|start| {
        let url = &teams_section[start..];
        // Undefined in C without a newline after the URL; take the rest of the text
        let end = url[1..].find('\n').map_or(url.len(), |i| i + 1);
        utf8_prefix(url, end)
    });

    Some((actual_description, meeting_url))
}

/// Splits a meeting URL out of `description`. Returns `(description, meeting_url)`,
/// the C out-parameters.
pub fn gcal_util_extract_meeting_url(description: Option<&str>) -> (Option<glib::GString>, Option<glib::GString>) {
    let Some(description) = description else {
        return (None, None);
    };

    match gcal_util_extract_google_section(description).or_else(|| gcal_util_extract_teams_section(description)) {
        Some((description, meeting_url)) => (Some(description), meeting_url),
        None => (Some(description.into()), None),
    }
}

/// Asks with an alert dialog; `callback` always runs, with `GcalRecurrenceModType::None`
/// when cancelled.
pub fn gcal_util_ask_recurrence_modification_type<F: FnOnce(&GcalEvent, GcalRecurrenceModType) + 'static>(
    parent: &impl IsA<gtk::Widget>,
    event: &GcalEvent,
    show_mod_all: bool,
    callback: F,
) {
    let dialog = adw::AlertDialog::new(
        Some(&gettext("Modify Multiple Events?")),
        Some(&gettext("The event you are trying to modify is recurring. The changes you have selected should be applied to:")),
    );

    dialog.add_responses(&[("close", &gettext("_Cancel")), ("this-only", &gettext("_Only This Event"))]);

    // Without a calendar, C gets FALSE from e_client_check_capability (NULL)
    let no_thisandfuture = event
        .calendar()
        .is_some_and(|calendar| calendar.client().expect("calendar client").check_capability(eds::E_CAL_STATIC_CAPABILITY_NO_THISANDFUTURE));

    if !no_thisandfuture {
        dialog.add_response("subsequent-events", &gettext("_Subsequent Events"));
    }

    if show_mod_all {
        dialog.add_response("all-events", &gettext("_All Events"));
    }

    // C sets "cancel", a response that does not exist ("close" does), kept for parity
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");

    let event = event.clone();
    dialog.choose(Some(parent), gio::Cancellable::NONE, move |response| {
        let mod_type = match response.as_str() {
            "this-only" => GcalRecurrenceModType::ThisOnly,
            "subsequent-events" => GcalRecurrenceModType::ThisAndFuture,
            "all-events" => GcalRecurrenceModType::All,
            _ => GcalRecurrenceModType::None,
        };

        callback(&event, mod_type);
    });
}

/// The application context's timezone, or the local one without an application.
pub fn gcal_util_get_app_timezone_or_local() -> glib::TimeZone {
    match gio::Application::default().and_downcast::<GcalApplication>() {
        Some(application) => application.context().timezone(),
        None => glib::TimeZone::local(),
    }
}

pub fn gcal_util_is_valid_event_name(event_name: &str) -> bool {
    !g_strstrip(event_name).is_empty()
}

const SERVICE_NAME_VTABLE: [(&str, &str); 17] = [
    // Conferencing
    ("bluejeans", gettext_noop("BlueJeans")),
    ("bigbluebutton", gettext_noop("BigBlueButton")),
    ("bbb", gettext_noop("BigBlueButton")),
    ("meet.google.com", gettext_noop("Google Meet")),
    ("meet.jit.si", gettext_noop("Jitsi")),
    ("jitsi", gettext_noop("Jitsi")),
    ("meetings.dialpad.com", gettext_noop("Uber Conference")),
    ("meet.gnome.org", gettext_noop("GNOME Meet")),
    ("teams.microsoft.com", gettext_noop("Microsoft Teams")),
    ("whereby.com", gettext_noop("Whereby")),
    ("webex", gettext_noop("Webex")),
    ("zoom.us", gettext_noop("Zoom")),
    // Map
    ("geo:", gettext_noop("View Map")),
    ("openstreetmap.org", gettext_noop("OpenStreetMap")),
    ("maps.app.goo.gl", gettext_noop("Google Maps")),
    ("google.com/maps", gettext_noop("Google Maps")),
    ("bing.com/maps", gettext_noop("Bing Maps")),
];

/// Translated service name (e.g. "Google Meet") for a known meeting or map URL.
pub fn gcal_util_get_service_name_from_url(url: &str) -> Option<glib::GString> {
    SERVICE_NAME_VTABLE
        .iter()
        .find(|(needle, _)| url.contains(needle))
        .map(|(_, service_name)| gettext(*service_name).into())
}

pub fn gcal_util_create_soup_session() -> soup::Session {
    use soup::prelude::*;
    let session = soup::Session::new();
    session.set_timeout(10);
    session.set_user_agent(&format!("Kiwi Calendar/{} - ", crate::config::PACKAGE_VERSION));
    session
}

/// `GListModel` of the writable `GcalCalendar`s of `manager`.
pub fn gcal_util_create_writable_calendars_model(manager: &GcalManager) -> gio::ListModel {
    let calendars = manager.calendars_model();

    let expression = gtk::PropertyExpression::new(GcalCalendar::static_type(), gtk::Expression::NONE, "read-only");
    let bool_filter = gtk::BoolFilter::new(Some(expression));
    bool_filter.set_invert(true);

    let filter_model = gtk::FilterListModel::new(Some(calendars), Some(bool_filter));
    filter_model.set_watch_items(true);

    filter_model.upcast()
}

/// The address without "mailto:"; the input itself when malformed.
pub fn gcal_util_get_email_from_mailto_uri(mailto_uri: Option<&str>) -> Option<glib::GString> {
    let mailto_uri = mailto_uri?;

    let uri_pieces: Vec<&str> = mailto_uri.split(':').collect();

    if uri_pieces.len() != 2 {
        glib::g_warning!(G_LOG_DOMAIN, "Malformed organizer URI (value): {}", mailto_uri);

        // return original string
        return Some(mailto_uri.into());
    }

    Some(uri_pieces[1].into())
}

/// Call from `class_init`. Creates the "activate" action signal (run-first, no arguments)
/// on the widget type, makes it the widget's activate signal and binds Space/Enter to it.
/// Do not also declare "activate" in `ObjectImpl::signals()`.
pub fn gcal_util_create_activate_signal_and_shortcuts<C>(widget_class: &mut C) -> glib::subclass::SignalId
where
    C: WidgetClassExt,
    <C as ClassStruct>::Type: WidgetImpl,
{
    use glib::translate::{FromGlib, IntoGlib};

    const ACTIVATE_KEYVALS: [gdk::Key; 5] = [
        gdk::Key::space,
        gdk::Key::KP_Space,
        gdk::Key::Return,
        gdk::Key::ISO_Enter,
        gdk::Key::KP_Enter,
    ];

    let widget_type = <<C as ClassStruct>::Type as ObjectSubclassType>::type_();

    // SAFETY: called during class initialization of `widget_type`, as g_signal_new in C.
    // A NULL marshaller with no parameters makes GLib use g_cclosure_marshal_VOID__VOID.
    let signal_id = unsafe {
        let id = glib::gobject_ffi::g_signal_newv(
            c"activate".as_ptr(),
            widget_type.into_glib(),
            glib::gobject_ffi::G_SIGNAL_RUN_FIRST | glib::gobject_ffi::G_SIGNAL_ACTION,
            std::ptr::null_mut(),
            None,
            std::ptr::null_mut(),
            None,
            glib::gobject_ffi::G_TYPE_NONE,
            0,
            std::ptr::null_mut(),
        );
        glib::subclass::SignalId::from_glib(id)
    };

    widget_class.set_activate_signal(signal_id);

    for keyval in ACTIVATE_KEYVALS {
        widget_class.add_binding_signal(keyval, gdk::ModifierType::empty(), "activate");
    }

    signal_id
}
