// gcal-date-time-chooser.c
//
// Copyright (C) 2024 Titouan Real <titouan.real@gmail.com>
//
// gnome-calendar is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// gnome-calendar is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
// See the GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License along
// with this program.  If not, see <http://www.gnu.org/licenses/>.

use std::cell::{Cell, OnceCell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::enums::GcalTimeFormat;
use crate::gui::event_editor::date_chooser_row::GcalDateChooserRow;
use crate::gui::event_editor::time_zone_dialog::GcalTimeZoneDialog;
use crate::i18n::{c_format, gettext};
use crate::utils::date_time_utils::gcal_date_time_format_utc_offset;
use crate::utils::gui_utils::BlockableHandlers;

const G_LOG_DOMAIN: &str = "GcalDateTimeChooser";

thread_local! {
    static REGEX_12H: OnceCell<glib::Regex> = const { OnceCell::new() };
    static REGEX_24H: OnceCell<glib::Regex> = const { OnceCell::new() };
}

fn compile_regex(pattern: &str) -> glib::Regex {
    match glib::Regex::new(pattern, glib::RegexCompileFlags::CASELESS, glib::RegexMatchFlags::empty()) {
        Ok(Some(regex)) => regex,
        Ok(None) => unreachable!("g_regex_new() returns a regex or an error"),
        Err(error) => {
            glib::g_error!(G_LOG_DOMAIN, "Failed to compile regex: {}. Aborting...", error.message());
            unreachable!()
        }
    }
}

fn get_12h_regex() -> glib::Regex {
    REGEX_12H.with(|regex| {
        regex
            .get_or_init(|| {
                let str = format!(
                    "^(?<hour>[0-9]{{1,2}})([\\-:./_,'a-z](?<minute>[0-9]{{1,2}}))? ?(?<ampm>{}|{})",
                    gettext("AM"),
                    gettext("PM")
                );
                compile_regex(&str)
            })
            .clone()
    })
}

fn get_24h_regex() -> glib::Regex {
    REGEX_24H.with(|regex| {
        regex
            .get_or_init(|| compile_regex("^(?<hour>[0-9]{1,2})([\\-:./_,'a-z](?<minute>[0-9]{1,2}))?"))
            .clone()
    })
}

/// `g_ascii_strtoll (str, NULL, 10)` for the digit-only regex groups (empty is 0).
fn ascii_strtoll(str: Option<glib::GString>) -> i64 {
    str.map(|s| {
        s.bytes()
            .take_while(u8::is_ascii_digit)
            .fold(0i64, |n, b| n * 10 + i64::from(b - b'0'))
    })
    .unwrap_or(0)
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-date-time-chooser.ui")]
    #[properties(wrapper_type = super::GcalDateTimeChooser)]
    pub struct GcalDateTimeChooser {
        #[property(
            name = "date-label",
            type = String,
            get = |imp: &Self| imp.date_row.title().into(),
            set = |imp: &Self, label: String| imp.date_row.set_title(&label),
        )]
        #[template_child]
        pub(super) date_row: TemplateChild<GcalDateChooserRow>,
        #[property(
            name = "time-label",
            type = String,
            get = |imp: &Self| imp.time_row.title().into(),
            set = |imp: &Self, label: String| imp.time_row.set_title(&label),
        )]
        #[template_child]
        pub(super) time_row: TemplateChild<adw::EntryRow>,
        #[template_child]
        pub(super) time_popover: TemplateChild<gtk::Popover>,
        #[template_child]
        pub(super) time_zone_button_content: TemplateChild<adw::ButtonContent>,
        #[template_child]
        pub(super) period_toggle_group: TemplateChild<adw::ToggleGroup>,

        #[template_child]
        pub(super) hour_adjustment: TemplateChild<gtk::Adjustment>,
        #[template_child]
        pub(super) minute_adjustment: TemplateChild<gtk::Adjustment>,

        #[property(type = glib::DateTime, get = Self::current_date_time, set = Self::set_date_time, explicit_notify)]
        pub(super) date_time: RefCell<Option<glib::DateTime>>,
        pub(super) time_format: Cell<GcalTimeFormat>,
        #[property(get, set)]
        pub(super) editable: Cell<bool>,

        // Blocked while the widgets are set from `date_time`
        handlers: BlockableHandlers,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalDateTimeChooser {
        const NAME: &'static str = "GcalDateTimeChooser";
        type Type = super::GcalDateTimeChooser;
        type ParentType = adw::PreferencesGroup;

        fn class_init(klass: &mut Self::Class) {
            GcalDateChooserRow::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalDateTimeChooser {
        /*
         * Callbacks
         */

        fn on_date_changed_cb(&self) {
            let date_time = self.current_date_time();
            let date_chooser_row_date = self.date_row.date();
            let new_date_time = glib::DateTime::new(
                &date_time.timezone(),
                date_chooser_row_date.year(),
                date_chooser_row_date.month(),
                date_chooser_row_date.day_of_month(),
                date_time.hour(),
                date_time.minute(),
                0.0,
            )
            .expect("valid date");

            // set_date_time() notifies "date" on the row again, which restarts the emission that
            // called this (see `BlockableHandlers`); the second run changes nothing.
            if new_date_time == date_time {
                return;
            }

            self.obj().set_date_time(&new_date_time);
        }

        #[template_callback]
        fn on_time_zone_button_clicked_cb(_button: &gtk::Button, this: &super::GcalDateTimeChooser) {
            let imp = this.imp();

            imp.validate_and_normalize_time_entry();

            let dialog = GcalTimeZoneDialog::new(&imp.current_date_time());
            dialog.connect_timezone_selected(glib::clone!(
                #[weak]
                this,
                move |dialog| this.imp().on_time_zone_selected_cb(dialog)
            ));
            imp.time_popover.popdown();
            dialog.present(Some(this));
        }

        #[template_callback]
        fn on_time_row_contains_focus_changed_cb(
            _focus_controller: &gtk::EventControllerFocus,
            _pspec: &glib::ParamSpec,
            this: &super::GcalDateTimeChooser,
        ) {
            this.imp().validate_and_normalize_time_entry();
        }

        #[template_callback]
        fn on_time_popover_shown_cb(_popover: &gtk::Popover, this: &super::GcalDateTimeChooser) {
            this.imp().validate_and_normalize_time_entry();
        }

        // C declares this handler void although "output" returns a gboolean; TRUE keeps the
        // "%02d" text instead of the default formatting.
        #[template_callback]
        fn on_spin_button_output_cb(widget: &gtk::SpinButton, _this: &super::GcalDateTimeChooser) -> bool {
            let adjustment = widget.adjustment();
            let hour = adjustment.value() as i32;
            let text = format!("{hour:02}");
            widget.set_text(&text);
            true
        }

        fn on_spin_buttons_value_changed_cb(&self) {
            let mut hour = self.hour_adjustment.value() as i32;
            let minute = self.minute_adjustment.value() as i32;

            match self.time_format.get() {
                GcalTimeFormat::Format12h => {
                    if hour == 12 {
                        hour = 0;
                    }

                    if self.period_toggle_group.active_name().as_deref() == Some("pm") {
                        hour += 12;
                    }
                }
                GcalTimeFormat::Format24h => {}
            }

            let date_time = self.current_date_time();
            if let Ok(new_date_time) = glib::DateTime::new(
                &date_time.timezone(),
                date_time.year(),
                date_time.month(),
                date_time.day_of_month(),
                hour,
                minute,
                0.0,
            ) {
                self.obj().set_date_time(&new_date_time);
            }
        }

        #[template_callback]
        fn on_hour_spin_button_wrapped_cb(_spin_button: &gtk::SpinButton, this: &super::GcalDateTimeChooser) {
            let period_toggle_group = &this.imp().period_toggle_group;

            if period_toggle_group.active_name().as_deref() == Some("am") {
                period_toggle_group.set_active_name(Some("pm"));
            } else {
                period_toggle_group.set_active_name(Some("am"));
            }
        }

        fn on_period_toggle_group_active_changed_cb(&self) {
            let date_time = self.current_date_time();
            let hours = if self.period_toggle_group.active_name().as_deref() == Some("am") { -12 } else { 12 };
            let new_date_time = date_time.add_hours(hours).expect("date in range");

            self.obj().set_date_time(&new_date_time);
        }
    }

    impl GcalDateTimeChooser {
        pub(super) fn current_date_time(&self) -> glib::DateTime {
            self.date_time.borrow().clone().expect("date-time is set until dispose")
        }

        fn on_time_zone_selected_cb(&self, dialog: &GcalTimeZoneDialog) {
            let time_zone = dialog.time_zone().expect("a time zone was selected");
            let date_time = self.current_date_time();
            let new = glib::DateTime::new(
                &time_zone,
                date_time.year(),
                date_time.month(),
                date_time.day_of_month(),
                date_time.hour(),
                date_time.minute(),
                0.0,
            )
            .expect("valid date");

            self.obj().set_date_time(&new);
        }

        /*
         * Auxiliary methods
         */

        /// Use the stored date_time of the GcalDateTimeChooser to format the content of the time entry.
        pub(super) fn normalize_time_entry(&self) {
            let local_time_zone = glib::TimeZone::local();
            let date_time = self.current_date_time();

            let date_time_str = match self.time_format.get() {
                GcalTimeFormat::Format12h => date_time.format("%I:%M %p"),
                GcalTimeFormat::Format24h => date_time.format("%R"),
            };

            let mut label = date_time_str.map(String::from).unwrap_or_default();

            let date_time_identifier = date_time.timezone().identifier();
            let local_identifier = local_time_zone.identifier();

            if date_time_identifier != local_identifier {
                let time_zone_str = gcal_date_time_format_utc_offset(&date_time);
                label.push_str(" (");
                label.push_str(&time_zone_str);
                label.push(')');
            }

            self.time_row.set_text(&label);
        }

        /// Use the timezone of the stored date_time of the GcalDateTimeChooser to format the label of the timezone button.
        pub(super) fn normalize_timezone_button_label(&self) {
            let date_time = self.current_date_time();
            let identifier = date_time.timezone().identifier();

            if identifier == "UTC" {
                self.time_zone_button_content.set_label("UTC");
                return;
            }

            let utc_str = gcal_date_time_format_utc_offset(&date_time);
            // Translators: "%1$s" is the timezone identifier (e.g. UTC, America/Sao_Paulo)
            // and "%2$s" is the timezone offset (e.g. UTC-3).
            let formatted = c_format(&gettext("%1$s (%2$s)"), &[&identifier, &utc_str]);
            self.time_zone_button_content.set_label(&formatted);
        }

        /// Use the time of the stored date_time of the GcalDateTimeChooser to format the spinners and the
        /// am/pm toggle of the time popover.
        pub(super) fn normalize_time_popover(&self) {
            let date_time = self.current_date_time();
            let new_hour = date_time.hour();
            let new_minute = date_time.minute();

            let hour = match self.time_format.get() {
                GcalTimeFormat::Format12h if new_hour == 0 => 12,
                GcalTimeFormat::Format12h if new_hour > 12 => new_hour - 12,
                _ => new_hour,
            };

            self.handlers.while_blocked(|| {
                self.period_toggle_group.set_active_name(Some(if new_hour < 12 { "am" } else { "pm" }));
                self.hour_adjustment.set_value(hour as f64);
                self.minute_adjustment.set_value(new_minute as f64);
            });
        }

        /// Parse the string of the time entry.
        /// If the string is not recognised as a time, it resets the entry to the formatted form of the last time.
        /// If it is recognised, the stored date_time is updated and the entry is formatted accordingly.
        pub(super) fn validate_and_normalize_time_entry(&self) {
            let text = self.time_row.text();
            let date_time = self.current_date_time();

            match self.time_format.get() {
                GcalTimeFormat::Format12h => {
                    let regex = get_12h_regex();
                    let Ok(match_info) = regex.match_(text.as_gstr(), glib::RegexMatchFlags::empty()) else {
                        self.normalize_time_entry();
                        return;
                    };

                    if !match_info.matches() {
                        self.normalize_time_entry();
                        return;
                    }

                    let mut hour = ascii_strtoll(match_info.fetch_named("hour"));
                    let minute = ascii_strtoll(match_info.fetch_named("minute"));
                    let ampm_str = match_info.fetch_named("ampm").unwrap_or_default();

                    let am = ampm_str.to_ascii_uppercase() == gettext("AM");

                    if hour == 0 || hour > 12 || minute > 59 {
                        self.normalize_time_entry();
                        return;
                    }

                    if hour == 12 {
                        hour = 0;
                    }

                    if !am {
                        hour += 12;
                    }

                    let Ok(date_time) = glib::DateTime::new(
                        &date_time.timezone(),
                        date_time.year(),
                        date_time.month(),
                        date_time.day_of_month(),
                        hour as i32,
                        minute as i32,
                        0.0,
                    ) else {
                        return;
                    };

                    self.obj().set_date_time(&date_time);
                }

                GcalTimeFormat::Format24h => {
                    let regex = get_24h_regex();
                    let Ok(match_info) = regex.match_(text.as_gstr(), glib::RegexMatchFlags::empty()) else {
                        self.normalize_time_entry();
                        return;
                    };

                    if !match_info.matches() {
                        self.normalize_time_entry();
                        return;
                    }

                    let hour = ascii_strtoll(match_info.fetch_named("hour"));
                    let minute = ascii_strtoll(match_info.fetch_named("minute"));

                    if hour > 23 || minute > 59 {
                        self.normalize_time_entry();
                        return;
                    }

                    if let Ok(date_time) = glib::DateTime::new(
                        &date_time.timezone(),
                        date_time.year(),
                        date_time.month(),
                        date_time.day_of_month(),
                        hour as i32,
                        minute as i32,
                        0.0,
                    ) {
                        self.obj().set_date_time(&date_time);
                    }
                }
            }
        }

        fn set_date_time(&self, date_time: glib::DateTime) {
            self.date_time.replace(Some(date_time.clone()));

            self.handlers.while_blocked(|| self.date_row.set_date(&date_time));

            self.normalize_time_entry();
            self.normalize_timezone_button_label();
            self.normalize_time_popover();

            self.obj().notify_date_time();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalDateTimeChooser {
        fn constructed(&self) {
            self.parent_constructed();

            let handler = self.date_row.connect_date_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.on_date_changed_cb()
            ));
            self.handlers.add(&*self.date_row, handler);

            for adjustment in [&*self.hour_adjustment, &*self.minute_adjustment] {
                let handler = adjustment.connect_value_changed(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |_| this.on_spin_buttons_value_changed_cb()
                ));
                self.handlers.add(adjustment, handler);
            }

            let handler = self.period_toggle_group.connect_active_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.on_period_toggle_group_active_changed_cb()
            ));
            self.handlers.add(&*self.period_toggle_group, handler);

            self.date_time.replace(Some(glib::DateTime::now_local().expect("current local time")));
        }

        fn dispose(&self) {
            self.date_time.replace(None);
        }
    }

    impl WidgetImpl for GcalDateTimeChooser {}
    impl PreferencesGroupImpl for GcalDateTimeChooser {}
}

glib::wrapper! {
    pub struct GcalDateTimeChooser(ObjectSubclass<imp::GcalDateTimeChooser>)
        @extends adw::PreferencesGroup, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalDateTimeChooser {
    pub fn new() -> GcalDateTimeChooser {
        glib::Object::new()
    }

    pub fn set_time_format(&self, time_format: GcalTimeFormat) {
        let imp = self.imp();

        imp.time_format.set(time_format);

        imp.period_toggle_group.set_visible(time_format == GcalTimeFormat::Format12h);

        match time_format {
            GcalTimeFormat::Format12h => {
                imp.hour_adjustment.set_lower(1.0);
                imp.hour_adjustment.set_upper(12.0);
            }
            GcalTimeFormat::Format24h => {
                imp.hour_adjustment.set_lower(0.0);
                imp.hour_adjustment.set_upper(23.0);
            }
        }

        imp.normalize_time_entry();
    }

    /// The date part, as UTC midnight: the timezone, hours, minutes and seconds are discarded.
    pub fn date(&self) -> glib::DateTime {
        let date_time = self.imp().current_date_time();

        glib::DateTime::from_utc(date_time.year(), date_time.month(), date_time.day_of_month(), 0, 0, 0.0)
            .expect("valid date")
    }

    /// Changes only the date part, keeping the time; the timezone, hours, minutes and seconds
    /// of `date_time` are ignored.
    pub fn set_date(&self, date_time: &glib::DateTime) {
        let current = self.imp().current_date_time();

        let new_date_time = glib::DateTime::new(
            &current.timezone(),
            date_time.year(),
            date_time.month(),
            date_time.day_of_month(),
            current.hour(),
            current.minute(),
            0.0,
        )
        .expect("valid date");

        self.set_date_time(&new_date_time);
    }
}

impl Default for GcalDateTimeChooser {
    fn default() -> Self {
        Self::new()
    }
}
