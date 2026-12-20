// gcal-search-hit-event.c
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

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;
use std::sync::OnceLock;

use crate::core::calendar::GcalCalendarExt;
use crate::core::event::GcalEvent;
use crate::i18n::{c_format, gettext};
use crate::search::search_hit::{GcalSearchHit, GcalSearchHitExt, GcalSearchHitImpl};
use crate::utils::utils::gcal_util_get_circle_paintable_from_color;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalSearchHitEvent {
        pub(super) event: RefCell<Option<GcalEvent>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalSearchHitEvent {
        const NAME: &'static str = "GcalSearchHitEvent";
        type Type = super::GcalSearchHitEvent;
        type ParentType = GcalSearchHit;
    }

    impl ObjectImpl for GcalSearchHitEvent {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecObject::builder::<GcalEvent>("event")
                        .nick("Event")
                        .blurb("Event")
                        .construct_only()
                        .explicit_notify()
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
                    assert!(self.event.borrow().is_none());
                    self.set_event(&value.get::<GcalEvent>().expect("GcalSearchHitEvent needs an event"));
                }
                _ => unreachable!(),
            }
        }
    }

    /*
     * GcalSearchHit overrides
     */

    impl GcalSearchHitImpl for GcalSearchHitEvent {
        fn activate(&self, _for_widget: &gtk::Widget) {
            let event_uid = self.obj().event().uid();

            let application = gio::Application::default().expect("no default GApplication");

            application.activate_action("open-event", Some(&event_uid.to_variant()));
        }

        fn priority(&self) -> i32 {
            0
        }

        fn compare(&self, b: &GcalSearchHit) -> i32 {
            let event_a = self.obj().event();
            let event_b = b.downcast_ref::<super::GcalSearchHitEvent>().expect("GcalSearchHitEvent").event();
            // time (NULL)
            let now_utc = glib::real_time() / 1_000_000;

            let result = event_a.compare_with_current(&event_b, now_utc);
            if result != 0 {
                return result;
            }

            let calendar_a = event_a.calendar().expect("event without calendar");
            let calendar_b = event_b.calendar().expect("event without calendar");

            // g_strcmp0 (name_b, name_a)
            calendar_b.name().cmp(&calendar_a.name()) as i32
        }
    }

    /*
     * Auxiliary methods
     */

    impl GcalSearchHitEvent {
        fn set_event(&self, event: &GcalEvent) {
            self.event.replace(Some(event.clone()));

            let search_hit = self.obj();
            search_hit.set_id(Some(&event.uid()));
            search_hit.set_title(Some(&event.summary()));

            let mut date_string = event.format_date().to_string();

            if event.has_recurrence() {
                date_string = if !date_string.is_empty() {
                    c_format(&gettext("%s • Recurring"), &[&date_string])
                } else {
                    gettext("Recurring")
                };
            }

            search_hit.set_subtitle(Some(&date_string));

            let calendar = event.calendar().expect("event without calendar");

            let color = calendar.color();
            let paintable = gcal_util_get_circle_paintable_from_color(&color, 16);
            search_hit.set_primary_icon(Some(&paintable));
        }
    }
}

glib::wrapper! {
    pub struct GcalSearchHitEvent(ObjectSubclass<imp::GcalSearchHitEvent>)
        @extends GcalSearchHit;
}

impl GcalSearchHitEvent {
    pub fn new(event: &GcalEvent) -> GcalSearchHitEvent {
        glib::Object::builder().property("event", event).build()
    }

    pub fn event(&self) -> GcalEvent {
        self.imp().event.borrow().clone().expect("GcalSearchHitEvent without event")
    }
}
