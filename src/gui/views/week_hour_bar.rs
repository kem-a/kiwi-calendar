// gcal-week-hour-bar.c
//
// Copyright 2022 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::enums::GcalTimeFormat;
use crate::gui::views::week_view_common::gcal_week_view_common_snapshot_hour_lines;
use crate::i18n::gettext;
use crate::utils::utils::gcal_default_application;

/// The label of hour `i` (0 to 23).
fn hour_label(i: i32, time_format: GcalTimeFormat) -> String {
    if time_format == GcalTimeFormat::Format24h {
        format!("{:02}:00", i)
    } else {
        format!(
            "{} {}",
            if i % 12 == 0 { 12 } else { i % 12 },
            if i >= 12 { gettext("PM") } else { gettext("AM") }
        )
    }
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalWeekHourBar {
        pub(super) labels: RefCell<Vec<gtk::Label>>,

        // g_signal_connect_object() on the context
        pub(super) time_format_handler: RefCell<Option<(glib::WeakRef<glib::Object>, glib::SignalHandlerId)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalWeekHourBar {
        const NAME: &'static str = "GcalWeekHourBar";
        type Type = super::GcalWeekHourBar;
        type ParentType = gtk::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("weekhourbar");
        }
    }

    impl GcalWeekHourBar {
        pub(super) fn update_labels(&self) {
            let context = gcal_default_application().context();

            let time_format = context.time_format();

            for (i, label) in self.labels.borrow().iter().enumerate() {
                label.set_label(&hour_label(i as i32, time_format));
            }
        }
    }

    impl ObjectImpl for GcalWeekHourBar {
        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let context = gcal_default_application().context();

            obj.set_orientation(gtk::Orientation::Vertical);
            obj.set_homogeneous(true);
            obj.set_spacing(1);

            for _ in 0..24 {
                let label = gtk::Label::new(Some(""));

                label.add_css_class("dimmed");
                label.set_vexpand(true);
                label.set_yalign(0.0);
                obj.append(&label);

                self.labels.borrow_mut().push(label);
            }

            let weak = obj.downgrade();
            let handler = context.connect_notify_local(Some("time-format"), move |_, _| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().update_labels();
                }
            });
            self.time_format_handler.replace(Some((context.upcast_ref::<glib::Object>().downgrade(), handler)));

            self.update_labels();
        }

        fn dispose(&self) {
            if let Some((context, handler)) = self.time_format_handler.take() {
                if let Some(context) = context.upgrade() {
                    context.disconnect(handler);
                }
            }
        }
    }

    impl WidgetImpl for GcalWeekHourBar {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();

            gcal_week_view_common_snapshot_hour_lines(
                &*widget,
                snapshot,
                gtk::Orientation::Vertical,
                widget.width(),
                widget.height(),
            );

            let mut child = widget.first_child();
            while let Some(c) = child {
                widget.snapshot_child(&c, snapshot);
                child = c.next_sibling();
            }
        }
    }

    impl BoxImpl for GcalWeekHourBar {}
}

glib::wrapper! {
    pub struct GcalWeekHourBar(ObjectSubclass<imp::GcalWeekHourBar>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hour_labels() {
        assert_eq!(hour_label(0, GcalTimeFormat::Format24h), "00:00");
        assert_eq!(hour_label(9, GcalTimeFormat::Format24h), "09:00");
        assert_eq!(hour_label(23, GcalTimeFormat::Format24h), "23:00");

        assert_eq!(hour_label(0, GcalTimeFormat::Format12h), "12 AM");
        assert_eq!(hour_label(1, GcalTimeFormat::Format12h), "1 AM");
        assert_eq!(hour_label(11, GcalTimeFormat::Format12h), "11 AM");
        assert_eq!(hour_label(12, GcalTimeFormat::Format12h), "12 PM");
        assert_eq!(hour_label(13, GcalTimeFormat::Format12h), "1 PM");
        assert_eq!(hour_label(23, GcalTimeFormat::Format12h), "11 PM");
    }
}
