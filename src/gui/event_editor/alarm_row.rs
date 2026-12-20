// gcal-alarm-row.c
//
// Copyright 2019 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;
use glib::subclass::Signal;
use glib::translate::*;
use std::cell::RefCell;
use std::sync::OnceLock;

use crate::i18n::{c_format, gettext, ngettext};
use crate::utils::utils::GCAL_N_WEEKDAYS;

/*
 * Auxiliary methods
 */

fn format_alarm_duration(duration: Option<&eds::ICalDuration>) -> String {
    // C reads a NULL duration (absolute trigger) with criticals as zeros.
    let (weeks, days, hours, minutes) = duration.map_or((0, 0, 0, 0), |duration| {
        (duration.get_weeks(), duration.get_days(), duration.get_hours(), duration.get_minutes())
    });
    let days = weeks * GCAL_N_WEEKDAYS as u32 + days;

    if days > 0 {
        if hours > 0 {
            if minutes > 0 {
                // Translators: %1$u is days (in numbers), %2$u is hours (in numbers), and %3$u is minutes (in numbers).
                // The full sentence would be "X days, X hours, and X minutes before the event starts".
                let format = ngettext(
                    ngettext(
                        ngettext(
                            "%1$u day, %2$u hour, and %3$u minute before",
                            "%1$u day, %2$u hour, and %3$u minutes before",
                            minutes,
                        ),
                        ngettext(
                            "%1$u day, %2$u hours, and %3$u minute before",
                            "%1$u day, %2$u hours, and %3$u minutes before",
                            minutes,
                        ),
                        hours,
                    ),
                    ngettext(
                        ngettext(
                            "%1$u days, %2$u hour, and %3$u minute before",
                            "%1$u days, %2$u hour, and %3$u minutes before",
                            minutes,
                        ),
                        ngettext(
                            "%1$u days, %2$u hours, and %3$u minute before",
                            "%1$u days, %2$u hours, and %3$u minutes before",
                            minutes,
                        ),
                        hours,
                    ),
                    days,
                );
                c_format(&format, &[&days, &hours, &minutes])
            } else {
                // Translators: %1$u is days (in numbers) and %2$u is hours (in numbers). The full sentence would be "X
                // days and X hours before the event starts".
                let format = ngettext(
                    ngettext("%1$u day and %2$u hour before", "%1$u day and %2$u hours before", hours),
                    ngettext("%1$u days and %2$u hour before", "%1$u days and %2$u hours before", hours),
                    days,
                );
                c_format(&format, &[&days, &hours])
            }
        } else if minutes > 0 {
            // Translators: %1$u is days (in numbers) and %2$u is minutes (in numbers). The full sentence would be "X
            // days and X hours before the event starts".
            let format = ngettext(
                ngettext("%1$u day and %2$u minute before", "%1$u day and %2$u minutes before", minutes),
                ngettext("%1$u days and %2$u minute before", "%1$u days and %2$u minutes before", minutes),
                days,
            );
            c_format(&format, &[&days, &minutes])
        } else {
            // Translators: %1$u is days (in numbers). The full sentence would be "X days before the event starts".
            let format = ngettext("%1$u day before", "%1$u days before", days);
            c_format(&format, &[&days])
        }
    } else if hours > 0 {
        if minutes > 0 {
            // Translators: %1$u is hours (in numbers), and %2$u is minutes (in numbers). The full sentence would be
            // "X hours and X minutes before the event starts".
            let format = ngettext(
                ngettext("%1$u hour and %2$u minute before", "%1$u hour and %2$u minutes before", minutes),
                ngettext("%1$u hours and %2$u minute before", "%1$u hours and %2$u minutes before", minutes),
                hours,
            );
            c_format(&format, &[&hours, &minutes])
        } else {
            // Translators: %1$u is hours (in numbers). The full sentence would be "X hours before the event starts".
            let format = ngettext("%1$u hour before", "%1$u hours before", hours);
            c_format(&format, &[&hours])
        }
    } else if minutes > 0 {
        // Translators: %1$u is minutes (in numbers). The full sentence would be "X minutes before the event starts".
        let format = ngettext("%1$u minute before", "%1$u minutes before", minutes);
        c_format(&format, &[&minutes])
    } else {
        gettext("Event start time")
    }
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-alarm-row.ui")]
    pub struct GcalAlarmRow {
        pub(super) alarm: RefCell<Option<eds::ECalComponentAlarm>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalAlarmRow {
        const NAME: &'static str = "GcalAlarmRow";
        type Type = super::GcalAlarmRow;
        type ParentType = adw::ActionRow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalAlarmRow {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_remove_button_clicked_cb(_button: &gtk::Button, row: &super::GcalAlarmRow) {
            row.emit_by_name::<()>("remove-alarm", &[]);
        }
    }

    impl GcalAlarmRow {
        /*
         * Auxiliary methods
         */

        fn set_up_alarm(&self) {
            let duration = self
                .alarm
                .borrow()
                .as_ref()
                .and_then(|alarm| alarm.get_trigger())
                .and_then(|trigger| trigger.get_duration());
            let formatted_duration = format_alarm_duration(duration.as_ref());

            self.obj().set_title(&formatted_duration);
        }
    }

    impl ObjectImpl for GcalAlarmRow {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecPointer::builder("alarm")
                        .nick("Alarm")
                        .blurb("Alarm")
                        .construct_only()
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "alarm" => {
                    let alarm = self.alarm.borrow();
                    let ptr: *const eds::ffi::ECalComponentAlarm = alarm.as_ref().to_glib_none().0;
                    (ptr as glib::ffi::gpointer).to_value()
                }
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "alarm" => {
                    let ptr = value.get::<glib::ffi::gpointer>().expect("a pointer");

                    // GObject sets construct-only properties to NULL when they are not given.
                    if ptr.is_null() {
                        return;
                    }

                    assert!(self.alarm.borrow().is_none());

                    // SAFETY: "alarm" holds an ECalComponentAlarm; from_glib_none copies it,
                    // as e_cal_component_alarm_copy() does in C.
                    let alarm: eds::ECalComponentAlarm =
                        unsafe { from_glib_none(ptr as *const eds::ffi::ECalComponentAlarm) };
                    self.alarm.replace(Some(alarm));

                    self.set_up_alarm();
                }
                _ => unreachable!(),
            }
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![Signal::builder("remove-alarm").run_last().build(), Signal::builder("update-alarm").run_last().build()]
            })
        }
    }

    impl WidgetImpl for GcalAlarmRow {}
    impl ListBoxRowImpl for GcalAlarmRow {}
    impl PreferencesRowImpl for GcalAlarmRow {}
    impl ActionRowImpl for GcalAlarmRow {}
}

glib::wrapper! {
    pub struct GcalAlarmRow(ObjectSubclass<imp::GcalAlarmRow>)
        @extends adw::ActionRow, adw::PreferencesRow, gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalAlarmRow {
    /// A row showing a copy of `alarm`.
    pub fn new(alarm: &eds::ECalComponentAlarm) -> GcalAlarmRow {
        let ptr: *const eds::ffi::ECalComponentAlarm = alarm.to_glib_none().0;

        glib::Object::builder().property("alarm", ptr as glib::ffi::gpointer).build()
    }

    /// A copy of the row's alarm (C returns the row's own pointer).
    pub fn alarm(&self) -> eds::ECalComponentAlarm {
        self.imp().alarm.borrow().clone().expect("GcalAlarmRow is created with an alarm")
    }

    pub fn connect_remove_alarm<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "remove-alarm",
            false,
            glib::closure_local!(move |row: &GcalAlarmRow| {
                f(row);
            }),
        )
    }

    pub fn connect_update_alarm<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "update-alarm",
            false,
            glib::closure_local!(move |row: &GcalAlarmRow| {
                f(row);
            }),
        )
    }
}
