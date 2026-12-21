// gcal-event-popover.c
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

use std::cell::RefCell;
use std::sync::OnceLock;

use eds::prelude::*;
use glib::subclass::Signal;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::core::calendar::GcalCalendarExt;
use crate::core::context::GcalContext;
use crate::core::event::GcalEvent;
use crate::enums::GcalTimeFormat;
use crate::gui::meeting_row::GcalMeetingRow;
use crate::i18n::{c_format, gettext, gettext_noop};
use crate::utils::utils::{gcal_default_application, gcal_util_extract_meeting_url};

const G_LOG_DOMAIN: &str = "GcalEventPopover";

const MONTH_NAMES: [&str; 12] = [
    gettext_noop("January"),
    gettext_noop("February"),
    gettext_noop("March"),
    gettext_noop("April"),
    gettext_noop("May"),
    gettext_noop("June"),
    gettext_noop("July"),
    gettext_noop("August"),
    gettext_noop("September"),
    gettext_noop("October"),
    gettext_noop("November"),
    gettext_noop("December"),
];

/*
 * Auxiliary methods
 */

/// `g_strstrip`: removes leading and trailing ASCII whitespace.
fn g_strstrip(s: &str) -> &str {
    s.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'))
}

/// Whether a GtkLabel can show `markup`: Pango markup, plus the `<a>` links GtkLabel handles
/// itself (an href, and optionally a title and class).
fn is_label_markup(markup: &str) -> bool {
    let mut pango_markup = String::with_capacity(markup.len());
    let mut rest = markup;

    while let Some(start) = rest.find("<a") {
        pango_markup.push_str(&rest[..start]);
        let mut tag = &rest[start + 2..];

        // Other tags starting with "a" are left to Pango
        if !tag.starts_with(|c: char| c == '>' || c.is_whitespace()) {
            pango_markup.push_str("<a");
            rest = tag;
            continue;
        }

        let mut has_href = false;
        loop {
            tag = tag.trim_start();
            if let Some(after) = tag.strip_prefix('>') {
                rest = after;
                break;
            }

            let Some((name, value)) = tag.split_once('=') else {
                return false;
            };
            let value = value.trim_start();
            let Some(quote) = value.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
                return false;
            };
            let Some((value, after)) = value[1..].split_once(quote) else {
                return false;
            };

            // Values are text: no tags, and "&" only in entities
            if value.contains('<') || gtk::pango::parse_markup(value, '\0').is_err() {
                return false;
            }

            match name.trim_end() {
                "href" => has_href = true,
                "title" | "class" => {}
                _ => return false,
            }

            tag = after;
        }

        if !has_href {
            return false;
        }
        pango_markup.push_str("<span>");
    }
    pango_markup.push_str(rest);

    gtk::pango::parse_markup(&pango_markup.replace("</a>", "</span>"), '\0').is_ok()
}

/// `SOUP_HTTP_URI_FLAGS | G_URI_FLAGS_PARSE_RELAXED`
fn http_uri_flags() -> glib::UriFlags {
    glib::UriFlags::from_bits_truncate(soup::ffi::SOUP_HTTP_URI_FLAGS as u32) | glib::UriFlags::PARSE_RELAXED
}

/// Midnight UTC of the calendar date of `dt` (C builds a `GDate`).
fn calendar_date(dt: &glib::DateTime) -> glib::DateTime {
    glib::DateTime::from_utc(dt.year(), dt.month(), dt.day_of_month(), 0, 0, 0.0).expect("a valid date")
}

/// Days from the date of `now` to the date of `day`.
fn get_number_of_days_from_today(now: &glib::DateTime, day: &glib::DateTime) -> i32 {
    calendar_date(day).difference(&calendar_date(now)).as_days() as i32
}

fn format_time(date: &glib::DateTime) -> String {
    let context = gcal_default_application().context();

    let format = match context.time_format() {
        GcalTimeFormat::Format12h => "%I:%M %P",
        GcalTimeFormat::Format24h => "%R",
    };

    date.format(format).map(String::from).unwrap_or_default()
}

/// `month` from 0 (January) to 11.
fn get_month_name(month: i32) -> String {
    gettext(MONTH_NAMES[month as usize])
}

fn format_multiday_date(dt: &glib::DateTime, force_show_year: bool, show_time: bool) -> String {
    let now = glib::DateTime::now_local().expect("current local time");
    let n_days_from_dt = get_number_of_days_from_today(&now, dt);

    if show_time {
        let hours = format_time(dt);

        if n_days_from_dt == 0 {
            c_format(&gettext("Today %s"), &[&hours])
        } else if n_days_from_dt == 1 {
            c_format(&gettext("Tomorrow %s"), &[&hours])
        } else if n_days_from_dt == -1 {
            c_format(&gettext("Yesterday %s"), &[&hours])
        } else if !force_show_year && now.year() == dt.year() {
            // Translators: %1$s is a month name (e.g. November), %2$d is the day
            // of month, and %3$ is the hour. This format string results in dates
            // like "November 21, 22:00".
            c_format(&gettext("%1$s %2$d, %3$s"), &[&get_month_name(dt.month() - 1), &dt.day_of_month(), &hours])
        } else {
            // Translators: %1$s is a month name (e.g. November), %2$d is the day
            // of month, %3$d is the year, and %4$s is the hour. This format string
            // results in dates like "November 21, 2020, 22:00".
            c_format(
                &gettext("%1$s %2$d, %3$d, %4$s"),
                &[&get_month_name(dt.month() - 1), &dt.day_of_month(), &dt.year(), &hours],
            )
        }
    } else if n_days_from_dt == 0 {
        gettext("Today")
    } else if n_days_from_dt == 1 {
        gettext("Tomorrow")
    } else if n_days_from_dt == -1 {
        gettext("Yesterday")
    } else if !force_show_year && now.year() == dt.year() {
        // Translators: %1$s is a month name (e.g. November), and %2$d is
        // the day of month. This format string results in dates like
        // "November 21".
        c_format(&gettext("%1$s %2$d"), &[&get_month_name(dt.month() - 1), &dt.day_of_month()])
    } else {
        // Translators: %1$s is a month name (e.g. November), %2$d is the day
        // of month, and %3$d is the year. This format string results in dates
        // like "November 21, 2020".
        c_format(&gettext("%1$s %2$d, %3$d"), &[&get_month_name(dt.month() - 1), &dt.day_of_month(), &dt.year()])
    }
}

fn format_single_day(start_dt: &glib::DateTime, end_dt: &glib::DateTime, show_time: bool) -> String {
    let now = glib::DateTime::now_local().expect("current local time");
    let n_days_from_dt = get_number_of_days_from_today(&now, start_dt);

    if show_time {
        let start_hours = format_time(start_dt);
        let end_hours = format_time(end_dt);

        if n_days_from_dt == 0 {
            // Translators: %1$s is the start hour, and %2$s is the end hour, for
            // example: "Today, 19:00 – 22:00"
            c_format(&gettext("Today, %1$s – %2$s"), &[&start_hours, &end_hours])
        } else if n_days_from_dt == 1 {
            // Translators: %1$s is the start hour, and %2$s is the end hour, for
            // example: "Tomorrow, 19:00 – 22:00"
            c_format(&gettext("Tomorrow, %1$s – %2$s"), &[&start_hours, &end_hours])
        } else if n_days_from_dt == -1 {
            // Translators: %1$s is the start hour, and %2$s is the end hour, for
            // example: "Tomorrow, 19:00 – 22:00"
            c_format(&gettext("Yesterday, %1$s – %2$s"), &[&start_hours, &end_hours])
        } else if now.year() == start_dt.year() {
            // Translators: %1$s is a month name (e.g. November), %2$d is the day
            // of month, %3$s is the start hour, and %4$s is the end hour. This
            // format string results in dates like "November 21, 19:00 – 22:00".
            c_format(
                &gettext("%1$s %2$d, %3$s – %4$s"),
                &[&get_month_name(start_dt.month() - 1), &start_dt.day_of_month(), &start_hours, &end_hours],
            )
        } else {
            // Translators: %1$s is a month name (e.g. November), %2$d is the day
            // of month, %3$d is the year, %4$s is the start hour, and %5$s is the
            // end hour. This format string results in dates like:
            //
            // "November 21, 2021, 19:00 – 22:00".
            c_format(
                &gettext("%1$s %2$d, %3$d, %4$s – %5$s"),
                &[
                    &get_month_name(start_dt.month() - 1),
                    &start_dt.day_of_month(),
                    &start_dt.year(),
                    &start_hours,
                    &end_hours,
                ],
            )
        }
    } else if n_days_from_dt == 0 {
        gettext("Today")
    } else if n_days_from_dt == 1 {
        gettext("Tomorrow")
    } else if n_days_from_dt == -1 {
        gettext("Yesterday")
    } else if now.year() == start_dt.year() {
        // Translators: %1$s is a month name (e.g. November), and %2$d is
        // the day of month. This format string results in dates like
        // "November 21".
        c_format(&gettext("%1$s %2$d"), &[&get_month_name(start_dt.month() - 1), &start_dt.day_of_month()])
    } else {
        // Translators: %1$s is a month name (e.g. November), %2$d is the day
        // of month, and %3$d is the year. This format string results in dates
        // like "November 21, 2020".
        c_format(
            &gettext("%1$s %2$d, %3$d"),
            &[&get_month_name(start_dt.month() - 1), &start_dt.day_of_month(), &start_dt.year()],
        )
    }
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-event-popover.ui")]
    pub struct GcalEventPopover {
        #[template_child]
        pub(super) action_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) date_time_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) description_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) description_scrolled_window: TemplateChild<gtk::ScrolledWindow>,
        #[template_child]
        pub(super) location_box: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) location_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) meetings_listbox: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub(super) meetings_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) placeholder_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) summary_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) read_only_icon: TemplateChild<gtk::Image>,

        pub(super) event: RefCell<Option<GcalEvent>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalEventPopover {
        const NAME: &'static str = "GcalEventPopover";
        type Type = super::GcalEventPopover;
        type ParentType = gtk::Popover;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalEventPopover {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_action_button_clicked_cb(_action_button: &gtk::Button, popover: &super::GcalEventPopover) {
            popover.emit_by_name::<()>("edit", &[]);
            popover.popdown();
        }

        #[template_callback]
        fn on_ics_export_button_clicked_cb(_button: &gtk::Button, popover: &super::GcalEventPopover) {
            let window = popover.root().and_downcast::<gtk::Window>();
            let file_dialog = gtk::FileDialog::new();
            let event = popover.imp().event.borrow().clone().expect("GcalEventPopover has an event");
            let filename = format!("{}.ics", event.summary());

            file_dialog.set_title(&gettext("Export Event"));
            file_dialog.set_initial_name(Some(&filename));

            // We need to close the popover before showing the dialog, as otherwise the
            // popover will continue to capture the first click (i.e. first click will
            // appear unresponsive as it closes the popover)
            popover.popdown();

            let popover = popover.clone();
            file_dialog.save(window.as_ref(), gio::Cancellable::NONE, move |result| {
                popover.imp().on_file_dialog_save_cb(result);
            });
        }

        #[template_callback]
        fn on_map_button_clicked_cb(_action_button: &gtk::Button, popover: &super::GcalEventPopover) {
            let window = popover.root().and_downcast::<gtk::Window>();
            debug_assert!(window.is_some());

            let event = popover.imp().event.borrow().clone().expect("GcalEventPopover has an event");
            let location = event.location();
            let location = g_strstrip(&location);

            let uri = format!("maps:q={location}");
            debug_assert!(glib::Uri::is_valid(&uri, glib::UriFlags::NONE).is_ok());

            let uri_launcher = gtk::UriLauncher::new(&uri);
            let popover = popover.clone();
            uri_launcher.launch(window.as_ref(), gio::Cancellable::NONE, move |result| {
                on_uri_launched_cb(&popover, result);
            });
        }
    }

    impl GcalEventPopover {
        /*
         * Auxiliary methods
         */

        fn update_decorations(&self, event: &GcalEvent) {
            // C calls gcal_calendar_is_read_only (NULL), a critical, for events without one
            let calendar_is_read_only = event.calendar().is_some_and(|calendar| calendar.is_read_only());

            self.read_only_icon.set_visible(calendar_is_read_only);

            if calendar_is_read_only {
                self.action_button.set_icon_name("info-outline-symbolic");
                self.action_button.set_tooltip_text(Some(&gettext("View Additional Details")));
            } else {
                self.action_button.set_icon_name("edit-symbolic");
                self.action_button.set_tooltip_text(Some(&gettext("Edit Additional Details")));
            }
        }

        pub(super) fn update_date_time_label(&self) {
            let event = self.event.borrow().clone().expect("GcalEventPopover has an event");

            let all_day = event.all_day();
            let multiday = event.is_multiday();
            let show_hours = !all_day;

            let (start_dt, end_dt) = if all_day {
                (event.date_start(), event.date_end())
            } else {
                (
                    event.date_start().to_local().expect("date in the GDateTime range"),
                    event.date_end().to_local().expect("date in the GDateTime range"),
                )
            };

            let string = if multiday {
                let show_year = start_dt.year() != end_dt.year();
                let start_str = format_multiday_date(&start_dt, show_year, show_hours);

                let real_end_dt = if !show_hours {
                    end_dt.add_days(-1).expect("date in the GDateTime range")
                } else {
                    end_dt
                };

                let end_str = format_multiday_date(&real_end_dt, show_year, show_hours);

                // Translators: %1$s is the start date, and %2$s. For example: June 21 – November 29, 2022
                c_format(&gettext("%1$s – %2$s"), &[&start_str, &end_str])
            } else {
                format_single_day(&start_dt, &end_dt, show_hours)
            };

            self.date_time_label.set_label(&string);
        }

        fn update_placeholder_label(&self) {
            self.placeholder_label.set_visible(!self.description_scrolled_window.is_visible());
        }

        fn add_meeting(&self, url: &str) {
            let row = GcalMeetingRow::new(url);
            let popover = self.obj().downgrade();
            row.connect_join_meeting(move |meeting_row, url| {
                if let Some(popover) = popover.upgrade() {
                    on_join_meeting_cb(meeting_row, url, &popover);
                }
            });
            self.meetings_listbox.append(&row);

            self.meetings_box.set_visible(true);
        }

        fn set_up_location_label(&self) {
            let event = self.event.borrow().clone().expect("GcalEventPopover has an event");
            let location = event.location();
            let location = g_strstrip(&location);
            // The location is plain text
            let mut markup = glib::markup_escape_text(location).to_string();

            if glib::Uri::parse(location, http_uri_flags()).is_ok() {
                let string = format!("<a href=\"{markup}\">{markup}</a>");

                self.add_meeting(location);

                markup = string;
            }

            self.location_box.set_visible(!markup.is_empty() && !self.meetings_box.is_visible());
            self.location_label.set_markup(&markup);
        }

        fn set_up_description_label(&self) {
            let event = self.event.borrow().clone().expect("GcalEventPopover has an event");
            let (description, meeting_url) = gcal_util_extract_meeting_url(Some(&event.description()));
            let description = g_strstrip(description.as_deref().unwrap_or(""));

            if let Some(meeting_url) = meeting_url {
                self.add_meeting(&meeting_url);
            }

            // "&nbsp;" becomes a no-break space, as in C
            let string = description.replace("<br>", "\n").replace("&nbsp;", "\u{a0}");

            // HTML descriptions keep their markup and links; plain text with "<" or "&" is escaped
            if is_label_markup(&string) {
                self.description_label.set_markup(&string);
            } else {
                self.description_label.set_markup(&glib::markup_escape_text(&string));
            }
            self.description_scrolled_window.set_visible(!string.is_empty());
        }

        fn set_event_internal(&self, event: &GcalEvent) {
            self.event.replace(Some(event.clone()));

            self.summary_label.set_label(&event.summary());

            self.set_up_description_label();
            self.set_up_location_label();
            self.update_placeholder_label();
            self.update_date_time_label();
            self.update_decorations(event);

            self.action_button.grab_focus();
        }

        fn on_file_dialog_save_cb(&self, result: Result<gio::File, glib::Error>) {
            let file = match result {
                Ok(file) => file,
                Err(error) => {
                    if !error.matches(gtk::DialogError::Dismissed) {
                        glib::g_warning!(G_LOG_DOMAIN, "Error saving file: {}", error.message());
                    }
                    return;
                }
            };

            let event = self.event.borrow().clone().expect("GcalEventPopover has an event");
            let component = event.component();
            let Some(icalcomp) = component.get_icalcomponent() else {
                return;
            };
            let Some(calendar) = event.calendar() else {
                return;
            };
            // Optional in the ported GcalCalendar, plain in its stub
            let client: Option<eds::ECalClient> = calendar.client().into();
            let Some(contents) = client.and_then(|client| client.get_component_as_string(&icalcomp)) else {
                return;
            };

            if let Err(error) = file.replace_contents(
                contents.as_bytes(),
                None,
                false,
                gio::FileCreateFlags::REPLACE_DESTINATION,
                gio::Cancellable::NONE,
            ) {
                glib::g_warning!(G_LOG_DOMAIN, "Error saving file: {}", error.message());
            }
        }
    }

    impl ObjectImpl for GcalEventPopover {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("edit").run_last().build()])
        }

        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                // The event this popover represents.
                vec![
                    glib::ParamSpecObject::builder::<GcalEvent>("event")
                        .nick("Event")
                        .blurb("The event this popover represents")
                        .construct_only()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "event" => self.event.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "event" => {
                    debug_assert!(self.event.borrow().is_none());
                    // GObject also sets the default (NULL) when no event is given
                    if let Some(event) = value.get::<Option<GcalEvent>>().unwrap() {
                        self.set_event_internal(&event);
                    }
                }
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let context = gcal_default_application().context();

            context.connect_closure(
                "notify::time-format",
                false,
                glib::closure_local!(
                    #[watch]
                    obj,
                    move |_: GcalContext, _: glib::ParamSpec| {
                        obj.imp().update_date_time_label();
                    }
                ),
            );
        }
    }

    impl WidgetImpl for GcalEventPopover {
        fn map(&self) {
            self.parent_map();

            self.action_button.grab_focus();
        }
    }

    impl PopoverImpl for GcalEventPopover {}
}

glib::wrapper! {
    pub struct GcalEventPopover(ObjectSubclass<imp::GcalEventPopover>)
        @extends gtk::Popover, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native, gtk::ShortcutManager;
}

fn on_uri_launched_cb(popover: &GcalEventPopover, result: Result<(), glib::Error>) {
    if let Err(error) = result {
        glib::g_warning!(G_LOG_DOMAIN, "Error launching URI: {}", error.message());
        return;
    }

    popover.popdown();
}

fn on_join_meeting_cb(_meeting_row: &GcalMeetingRow, url: &str, popover: &GcalEventPopover) {
    let window = popover.root().and_downcast::<gtk::Window>();
    debug_assert!(window.is_some());

    let uri_launcher = gtk::UriLauncher::new(url);
    let popover = popover.clone();
    uri_launcher.launch(window.as_ref(), gio::Cancellable::NONE, move |result| {
        on_uri_launched_cb(&popover, result);
    });
}

impl GcalEventPopover {
    pub fn new(event: &GcalEvent) -> GcalEventPopover {
        glib::Object::builder().property("event", event).build()
    }

    /// "edit": the user asked to edit the event.
    pub fn connect_edit<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("edit", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            f(&obj);
            None
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days_from_now(days: i32) -> glib::DateTime {
        glib::DateTime::now_local().unwrap().add_days(days).unwrap()
    }

    #[test]
    fn single_day_without_time() {
        let today = days_from_now(0);
        assert_eq!(format_single_day(&today, &today, false), "Today");
        assert_eq!(format_single_day(&days_from_now(1), &today, false), "Tomorrow");
        assert_eq!(format_single_day(&days_from_now(-1), &today, false), "Yesterday");

        let date = glib::DateTime::from_local(2020, 11, 21, 12, 0, 0.0).unwrap();
        assert_eq!(format_single_day(&date, &date, false), "November 21, 2020");

        let now = days_from_now(0);
        let date = glib::DateTime::from_local(now.year(), 3, 5, 12, 0, 0.0).unwrap();
        if get_number_of_days_from_today(&now, &date).abs() > 1 {
            assert_eq!(format_single_day(&date, &date, false), "March 5");
        }
    }

    #[test]
    fn multiday_without_time() {
        let date = glib::DateTime::from_local(2020, 11, 21, 12, 0, 0.0).unwrap();
        assert_eq!(format_multiday_date(&date, false, false), "November 21, 2020");
        assert_eq!(format_multiday_date(&days_from_now(1), false, false), "Tomorrow");

        let now = days_from_now(0);
        let date = glib::DateTime::from_local(now.year(), 3, 5, 12, 0, 0.0).unwrap();
        if get_number_of_days_from_today(&now, &date).abs() > 1 {
            assert_eq!(format_multiday_date(&date, false, false), "March 5");
            assert_eq!(format_multiday_date(&date, true, false), format!("March 5, {}", now.year()));
        }
    }

    #[test]
    fn days_from_today() {
        let now = glib::DateTime::from_local(2024, 2, 28, 23, 30, 0.0).unwrap();
        let day = glib::DateTime::from_local(2024, 3, 1, 0, 10, 0.0).unwrap();
        assert_eq!(get_number_of_days_from_today(&now, &day), 2);
        assert_eq!(get_number_of_days_from_today(&day, &now), -2);
    }

    #[test]
    fn label_markup() {
        assert!(is_label_markup("Plain text"));
        assert!(is_label_markup("<b>Bold</b> &amp; <i>italic</i>\nNext line"));
        assert!(is_label_markup("See <a href=\"https://example.com/?a=1&amp;b=2\" title=\"x\">notes</a>"));

        // Plain text with markup characters, unknown tags and links GtkLabel rejects
        assert!(!is_label_markup("a < b & c"));
        assert!(!is_label_markup("R&D"));
        assert!(!is_label_markup("<ul><li>Item</li></ul>"));
        assert!(!is_label_markup("<a>no link</a>"));
        assert!(!is_label_markup("<a href=\"https://example.com\""));
        assert!(!is_label_markup("<a href=\"https://example.com/?a=1&b=2\">notes</a>"));
        assert!(!is_label_markup("<a href=\"https://example.com\" target=\"_blank\">notes</a>"));
        assert!(!is_label_markup("<a title=\"x\">notes</a>"));
    }
}
