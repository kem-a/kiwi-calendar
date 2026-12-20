// gcal-reminders-section.c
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

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;

use crate::core::event::GcalEvent;
use crate::gui::event_editor::alarm_row::GcalAlarmRow;
use crate::gui::event_editor::event_editor_section::{
    GcalEventEditorSection, GcalEventEditorSectionExt, GcalEventEditorSectionImpl,
};
use crate::utils::utils::gcal_util_get_alarm_trigger_minutes;

/// Minutes of each alarm button, in `minutes_buttons()` order.
const MINUTES: [i32; 10] = [0, 5, 10, 15, 30, 60, 1440, 2880, 4320, 10080];

/*
 * Auxiliary methods
 */

fn create_alarm(minutes: u32) -> eds::ECalComponentAlarm {
    let duration = eds::ICalDuration::new_null_duration().expect("a null duration");
    duration.set_is_neg(true);
    duration.set_minutes(minutes);

    let trigger =
        eds::ECalComponentAlarmTrigger::new_relative(eds::ffi::E_CAL_COMPONENT_ALARM_TRIGGER_RELATIVE_START, &duration);

    let alarm = eds::ECalComponentAlarm::new().expect("an alarm");
    alarm.take_trigger(trigger);

    // ONLY create "DISPLAY" alarm types. Don't expose "AUDIO" as an alarm type possibility for users to create;
    // they're mutually independent from "DISPLAY" in RFC5545, and audio-only alarms are useless for users in practice.
    // Furthermore, some other applications don't even allow creating/viewing/editing audio-only alarms on events!
    // We should instead expect alarm notification systems to automatically play sounds when displaying notifications.
    alarm.set_action(eds::ffi::E_CAL_COMPONENT_ALARM_DISPLAY);

    alarm
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-reminders-section.ui")]
    pub struct GcalRemindersSection {
        #[template_child]
        pub(super) alarms_listbox: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub(super) alarms_popover: TemplateChild<gtk::Popover>,
        #[template_child]
        pub(super) new_alarm_row: TemplateChild<adw::ButtonRow>,

        // GtkModelButtons (a private GTK type).
        #[template_child]
        pub(super) event_start_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) five_minutes_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) ten_minutes_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) fifteen_minutes_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) thirty_minutes_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) one_hour_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) one_day_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) two_days_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) three_days_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) one_week_button: TemplateChild<gtk::Widget>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalRemindersSection {
        const NAME: &'static str = "GcalRemindersSection";
        type Type = super::GcalRemindersSection;
        type ParentType = GcalEventEditorSection;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalRemindersSection {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_add_alarm_button_clicked_cb(button: &gtk::Widget, section: &super::GcalRemindersSection) {
            let imp = section.imp();
            let event = section.event();

            // Search for the button minute
            let Some(minutes) = imp.minutes_buttons().iter().position(|b| *b == button).map(|i| MINUTES[i]) else {
                return;
            };

            let alarm = create_alarm(minutes as u32);

            let row = imp.create_alarm_row(&alarm);
            imp.alarms_listbox.append(&row);
            if let Some(event) = event {
                event.add_alarm(&alarm);
            }

            button.set_sensitive(false);

            imp.update_new_alarm_icon();
        }

        #[template_callback]
        fn on_alarms_listbox_row_activated_cb(
            _alarms_listbox: &gtk::ListBox,
            row: &gtk::ListBoxRow,
            section: &super::GcalRemindersSection,
        ) {
            let imp = section.imp();

            if row == imp.new_alarm_row.upcast_ref::<gtk::ListBoxRow>() {
                imp.alarms_popover.popup();
            }
        }
    }

    impl GcalRemindersSection {
        /*
         * Auxiliary methods
         */

        fn minutes_buttons(&self) -> [&gtk::Widget; 10] {
            [
                &self.event_start_button,
                &self.five_minutes_button,
                &self.ten_minutes_button,
                &self.fifteen_minutes_button,
                &self.thirty_minutes_button,
                &self.one_hour_button,
                &self.one_day_button,
                &self.two_days_button,
                &self.three_days_button,
                &self.one_week_button,
            ]
        }

        fn get_row_for_alarm_trigger_minutes(&self, minutes: i32) -> Option<&gtk::Widget> {
            MINUTES.iter().position(|m| *m == minutes).map(|i| self.minutes_buttons()[i])
        }

        fn update_new_alarm_icon(&self) {
            let first_row = self.alarms_listbox.row_at_index(0);

            if first_row.as_ref() == Some(self.new_alarm_row.upcast_ref::<gtk::ListBoxRow>()) {
                self.new_alarm_row.set_start_icon_name(Some("add-reminder-symbolic"));
            } else {
                self.new_alarm_row.set_start_icon_name(Some("list-add-symbolic"));
            }
        }

        fn clear_alarms(&self) {
            let new_alarm_row = self.new_alarm_row.upcast_ref::<gtk::Widget>();
            let mut child = self.alarms_listbox.first_child();

            while let Some(c) = child {
                let next = c.next_sibling();

                if &c != new_alarm_row {
                    self.alarms_listbox.remove(&c);
                }

                child = next;
            }

            self.update_new_alarm_icon();
        }

        fn create_alarm_row(&self, alarm: &eds::ECalComponentAlarm) -> GcalAlarmRow {
            let row = GcalAlarmRow::new(alarm);
            row.connect_remove_alarm(glib::clone!(
                #[weak(rename_to = obj)]
                self.obj(),
                move |row| obj.imp().on_remove_alarm_cb(row)
            ));

            row
        }

        fn set_up_alarms(&self, event: Option<&GcalEvent>) {
            self.clear_alarms();

            for button in self.minutes_buttons() {
                button.set_sensitive(true);
            }

            let Some(event) = event else {
                return;
            };

            for alarm in event.alarms() {
                // Make already-added alarm buttons insensitive
                let minutes = gcal_util_get_alarm_trigger_minutes(event, &alarm);

                for (j, button) in self.minutes_buttons().into_iter().enumerate() {
                    if MINUTES[j] == minutes {
                        button.set_sensitive(false);
                    }
                }

                // Add the row
                let row = self.create_alarm_row(&alarm);
                self.alarms_listbox.append(&row);
            }

            self.update_new_alarm_icon();
        }

        fn sort_alarms_func(&self, a: &gtk::ListBoxRow, b: &gtk::ListBoxRow) -> gtk::Ordering {
            let new_alarm_row = self.new_alarm_row.upcast_ref::<gtk::ListBoxRow>();

            if a == new_alarm_row {
                return gtk::Ordering::Larger;
            } else if b == new_alarm_row {
                return gtk::Ordering::Smaller;
            }

            // C reads the event before the checks above; it is only needed from here on.
            let Some(event) = self.obj().event() else {
                return gtk::Ordering::Equal;
            };

            let alarm_a = a.downcast_ref::<GcalAlarmRow>().expect("an alarm row").alarm();
            let minutes_a = gcal_util_get_alarm_trigger_minutes(&event, &alarm_a);

            let alarm_b = b.downcast_ref::<GcalAlarmRow>().expect("an alarm row").alarm();
            let minutes_b = gcal_util_get_alarm_trigger_minutes(&event, &alarm_b);

            (minutes_a - minutes_b).cmp(&0).into()
        }

        fn on_remove_alarm_cb(&self, alarm_row: &GcalAlarmRow) {
            let Some(event) = self.obj().event() else {
                return;
            };

            let alarm = alarm_row.alarm();
            let trigger_minutes = gcal_util_get_alarm_trigger_minutes(&event, &alarm);
            event.remove_alarm(trigger_minutes as u32);

            // Make the button sensitive again
            if let Some(alarm_button) = self.get_row_for_alarm_trigger_minutes(trigger_minutes) {
                alarm_button.set_sensitive(true);
            }

            self.alarms_listbox.remove(alarm_row);

            self.update_new_alarm_icon();
        }
    }

    impl ObjectImpl for GcalRemindersSection {
        fn constructed(&self) {
            self.parent_constructed();

            // C does this in init; the sort func needs a weak reference to the object.
            let obj = self.obj();
            self.alarms_listbox.set_sort_func(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                gtk::Ordering::Equal,
                move |a, b| obj.imp().sort_alarms_func(a, b)
            ));
            self.alarms_popover.set_parent(&*self.new_alarm_row);
        }

        fn dispose(&self) {
            self.alarms_popover.unparent();
        }
    }

    impl WidgetImpl for GcalRemindersSection {}
    impl PreferencesGroupImpl for GcalRemindersSection {}

    impl GcalEventEditorSectionImpl for GcalRemindersSection {
        fn event_set_cb(&self, event: Option<&GcalEvent>) {
            self.set_up_alarms(event);
        }
    }
}

glib::wrapper! {
    pub struct GcalRemindersSection(ObjectSubclass<imp::GcalRemindersSection>)
        @extends GcalEventEditorSection, adw::PreferencesGroup, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
