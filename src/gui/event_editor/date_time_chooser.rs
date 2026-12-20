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
use std::ptr;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use glib::gobject_ffi;
use glib::translate::{from_glib, IntoGlib};

use crate::enums::GcalTimeFormat;
use crate::gui::event_editor::date_chooser_row::GcalDateChooserRow;
use crate::gui::event_editor::time_zone_dialog::GcalTimeZoneDialog;
use crate::i18n::{c_format, gettext};
use crate::utils::date_time_utils::gcal_date_time_format_utc_offset;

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

/// The id of the handler a template connected to `detailed_signal` on `object`: the newest one
/// there right after `init_template()`, since GtkBuilder connects template signals last.
///
/// Template handlers have no id, but g_signal_handlers_block_by_func() must become a real block,
/// not a flag checked by the handler: "notify" and "value-changed" are G_SIGNAL_NO_RECURSE, and
/// GLib only skips a nested emission when no handler or class closure would run; otherwise it
/// restarts the outer emission, which runs the (then unblocked) handler again.
///
/// Rust classes always have a "notify" class closure (glib-rs installs one), so a nested notify
/// on a Rust object restarts the outer emission even with the handler blocked. Handlers that can
/// re-enter that way return early when nothing changed (see `on_date_changed_cb`).
pub(crate) fn gcal_template_handler_id(object: &impl IsA<glib::Object>, detailed_signal: &str) -> glib::SignalHandlerId {
    let object = object.upcast_ref::<glib::Object>();
    let (signal_id, detail) =
        glib::subclass::SignalId::parse_name(detailed_signal, object.type_(), true).expect("a valid signal name");
    let detail = detail.map_or(0, |quark| quark.into_glib());
    let mask = gobject_ffi::G_SIGNAL_MATCH_ID | gobject_ffi::G_SIGNAL_MATCH_DETAIL | gobject_ffi::G_SIGNAL_MATCH_UNBLOCKED;
    let instance = object.as_ptr();

    // SAFETY: GSignal calls on a live object; every handler blocked here is unblocked again.
    let ids = unsafe {
        let mut ids = Vec::new();
        loop {
            let id = gobject_ffi::g_signal_handler_find(
                instance,
                mask,
                signal_id.into_glib(),
                detail,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            if id == 0 {
                break;
            }
            gobject_ffi::g_signal_handler_block(instance, id);
            ids.push(id);
        }
        for &id in &ids {
            gobject_ffi::g_signal_handler_unblock(instance, id);
        }
        ids
    };

    let id = ids.into_iter().max().expect("the template connected a handler");
    // SAFETY: the id of a connected handler.
    unsafe { from_glib(id) }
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

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-date-time-chooser.ui")]
    pub struct GcalDateTimeChooser {
        #[template_child]
        pub(super) date_row: TemplateChild<GcalDateChooserRow>,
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

        pub(super) date_time: RefCell<Option<glib::DateTime>>,
        pub(super) time_format: Cell<GcalTimeFormat>,
        pub(super) editable: Cell<bool>,

        // The template handlers C blocks with g_signal_handlers_block_by_func()
        pub(super) date_changed_handler: OnceCell<glib::SignalHandlerId>,
        pub(super) hour_changed_handler: OnceCell<glib::SignalHandlerId>,
        pub(super) minute_changed_handler: OnceCell<glib::SignalHandlerId>,
        pub(super) period_changed_handler: OnceCell<glib::SignalHandlerId>,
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

        #[template_callback]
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
            // called this (see gcal_template_handler_id()); the second run changes nothing.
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

        #[template_callback]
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

        #[template_callback]
        fn on_period_toggle_group_active_changed_cb(
            _widget: &gtk::Widget,
            _pspec: &glib::ParamSpec,
            this: &super::GcalDateTimeChooser,
        ) {
            let imp = this.imp();

            let date_time = imp.current_date_time();
            let hours = if imp.period_toggle_group.active_name().as_deref() == Some("am") { -12 } else { 12 };
            let new_date_time = date_time.add_hours(hours).expect("date in range");

            this.set_date_time(&new_date_time);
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

            let hour_changed_handler = self.hour_changed_handler.get().expect("found in constructed()");
            let minute_changed_handler = self.minute_changed_handler.get().expect("found in constructed()");
            let period_changed_handler = self.period_changed_handler.get().expect("found in constructed()");

            self.hour_adjustment.block_signal(hour_changed_handler);
            self.minute_adjustment.block_signal(minute_changed_handler);
            self.period_toggle_group.block_signal(period_changed_handler);

            self.period_toggle_group
                .set_active_name(Some(if new_hour < 12 { "am" } else { "pm" }));

            match self.time_format.get() {
                GcalTimeFormat::Format12h => {
                    if new_hour == 0 {
                        self.hour_adjustment.set_value(12.0);
                    } else if new_hour <= 12 {
                        self.hour_adjustment.set_value(new_hour as f64);
                    } else {
                        self.hour_adjustment.set_value((new_hour - 12) as f64);
                    }
                }
                GcalTimeFormat::Format24h => {
                    self.hour_adjustment.set_value(new_hour as f64);
                }
            }

            self.minute_adjustment.set_value(new_minute as f64);

            self.hour_adjustment.unblock_signal(hour_changed_handler);
            self.minute_adjustment.unblock_signal(minute_changed_handler);
            self.period_toggle_group.unblock_signal(period_changed_handler);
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

                    // No early return here, as in C: an invalid hour only fails below if the
                    // resulting time does not exist.
                    if hour == 0 || hour > 12 || minute > 59 {
                        self.normalize_time_entry();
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
    }

    impl ObjectImpl for GcalDateTimeChooser {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // GcalDateTimeChooser::date-time:
                    //
                    // The current date-time of the chooser.
                    glib::ParamSpecBoxed::builder::<glib::DateTime>("date-time")
                        .nick("DateTime of the date-time chooser")
                        .blurb("The current date-time of the chooser")
                        .explicit_notify()
                        .build(),
                    // GcalDateTimeChooser::date-label:
                    //
                    // The current date label of the date row.
                    glib::ParamSpecString::builder("date-label")
                        .default_value(Some(""))
                        .explicit_notify()
                        .build(),
                    // GcalDateTimeChooser::time-label:
                    //
                    // The current time label of the time row.
                    glib::ParamSpecString::builder("time-label")
                        .default_value(Some(""))
                        .explicit_notify()
                        .build(),
                    // GcalDateTimeChooser:editable:
                    //
                    // Whether the chooser is editable.
                    //
                    // This property is only meant to be bound with, for example, [method@GObject.Object.bind_property].
                    glib::ParamSpecBoolean::builder("editable").default_value(false).build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            let obj = self.obj();

            match pspec.name() {
                "date-time" => self.date_time.borrow().to_value(),
                "date-label" => obj.date_label().to_value(),
                "time-label" => obj.time_label().to_value(),
                "editable" => self.editable.get().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            let obj = self.obj();

            match pspec.name() {
                "date-time" => {
                    let date_time = value.get::<Option<glib::DateTime>>().unwrap();
                    obj.set_date_time(&date_time.expect("a valid GDateTime"));
                }
                "date-label" => obj.set_date_label(value.get::<Option<&str>>().unwrap().unwrap_or_default()),
                "time-label" => obj.set_time_label(value.get::<Option<&str>>().unwrap().unwrap_or_default()),
                "editable" => self.editable.set(value.get().unwrap()),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let set = |cell: &OnceCell<glib::SignalHandlerId>, id| cell.set(id).expect("constructed once");
            set(&self.date_changed_handler, gcal_template_handler_id(&*self.date_row, "notify::date"));
            set(&self.hour_changed_handler, gcal_template_handler_id(&*self.hour_adjustment, "value-changed"));
            set(&self.minute_changed_handler, gcal_template_handler_id(&*self.minute_adjustment, "value-changed"));
            set(&self.period_changed_handler, gcal_template_handler_id(&*self.period_toggle_group, "notify::active"));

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

    /// The value of the date-time shown.
    pub fn date_time(&self) -> glib::DateTime {
        self.imp().current_date_time()
    }

    /// Sets the value of the shown date-time.
    pub fn set_date_time(&self, date_time: &glib::DateTime) {
        let imp = self.imp();

        imp.date_time.replace(Some(date_time.clone()));

        let date_changed_handler = imp.date_changed_handler.get().expect("found in constructed()");
        imp.date_row.block_signal(date_changed_handler);
        imp.date_row.set_date(date_time);
        imp.date_row.unblock_signal(date_changed_handler);

        imp.normalize_time_entry();
        imp.normalize_timezone_button_label();
        imp.normalize_time_popover();

        self.notify("date-time");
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

    /// The label of the date row.
    pub fn date_label(&self) -> glib::GString {
        self.imp().date_row.title()
    }

    pub fn set_date_label(&self, date_label: &str) {
        self.imp().date_row.set_title(date_label);
    }

    /// The label of the time row.
    pub fn time_label(&self) -> glib::GString {
        self.imp().time_row.title()
    }

    pub fn set_time_label(&self, time_label: &str) {
        self.imp().time_row.set_title(time_label);
    }
}

impl Default for GcalDateTimeChooser {
    fn default() -> Self {
        Self::new()
    }
}
