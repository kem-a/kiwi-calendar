// gcal-agenda-view-day.c
//
// Copyright 2026 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

// G_LOG_DOMAIN "GcalAgendaViewDay": the C file logs nothing.

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;

use gio::subclass::prelude::*;
use glib::translate::ToGlibPtr;
use gtk::prelude::*;

use crate::core::event::GcalEvent;
use crate::core::range::{GcalRange, GcalRangeType};
use crate::gui::views::agenda_view_item::GcalAgendaViewItem;

/// `g_set_date_time()`: the value is unchanged when it is the same instant with the same
/// timezone abbreviation (compared by pointer, as GLib does).
pub(super) fn set_date_time(slot: &RefCell<Option<glib::DateTime>>, new_date_time: Option<&glib::DateTime>) -> bool {
    let mut slot = slot.borrow_mut();

    let unchanged = match (slot.as_ref(), new_date_time) {
        (None, None) => true,
        (Some(old), Some(new)) => {
            let old_ptr: *mut glib::ffi::GDateTime = old.to_glib_none().0;
            let new_ptr: *mut glib::ffi::GDateTime = new.to_glib_none().0;

            // SAFETY: both pointers are valid GDateTimes borrowed for this call.
            old_ptr == new_ptr
                || (old == new && unsafe {
                    glib::ffi::g_date_time_get_timezone_abbreviation(old_ptr)
                        == glib::ffi::g_date_time_get_timezone_abbreviation(new_ptr)
                })
        }
        _ => false,
    };

    if unchanged {
        return false;
    }

    *slot = new_date_time.cloned();
    true
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalAgendaViewDay {
        pub(super) date: RefCell<Option<glib::DateTime>>,
        pub(super) range: RefCell<Option<GcalRange>>,

        pub(super) filtered_events: OnceCell<gtk::FilterListModel>,
        pub(super) map_model: OnceCell<gtk::MapListModel>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalAgendaViewDay {
        const NAME: &'static str = "GcalAgendaViewDay";
        type Type = super::GcalAgendaViewDay;
        type ParentType = glib::Object;
        type Interfaces = (gio::ListModel,);
    }

    impl ObjectImpl for GcalAgendaViewDay {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecBoxed::builder::<glib::DateTime>("date").explicit_notify().build(),
                    glib::ParamSpecObject::builder::<gio::ListModel>("model").explicit_notify().build(),
                    glib::ParamSpecUInt::builder("n-items").read_only().build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "date" => self.date.borrow().to_value(),
                "model" => self.obj().model().to_value(),
                "n-items" => self.filtered_events().n_items().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "date" => self.obj().set_date(value.get::<Option<glib::DateTime>>().unwrap().as_ref()),
                "model" => self.obj().set_model(value.get::<Option<gio::ListModel>>().unwrap().as_ref()),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            let filter = gtk::CustomFilter::new(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                false,
                move |item| obj.imp().filter_events_func(item)
            ));
            let filtered_events = gtk::FilterListModel::new(None::<gio::ListModel>, Some(filter));

            let map_model = gtk::MapListModel::new(Some(filtered_events.clone()), map_events_to_items_func);

            map_model.connect_items_changed(glib::clone!(
                #[weak]
                obj,
                move |_, position, removed, added| obj.imp().on_filtered_events_items_changed_cb(position, removed, added)
            ));

            self.filtered_events.set(filtered_events).unwrap();
            self.map_model.set(map_model).unwrap();
        }

        fn dispose(&self) {
            self.range.replace(None);
            self.date.replace(None);
        }
    }

    /*
     * GListModel interface
     */

    impl ListModelImpl for GcalAgendaViewDay {
        fn item_type(&self) -> glib::Type {
            GcalAgendaViewItem::static_type()
        }

        fn n_items(&self) -> u32 {
            self.map_model().n_items()
        }

        fn item(&self, position: u32) -> Option<glib::Object> {
            self.map_model().item(position)
        }
    }

    impl GcalAgendaViewDay {
        pub(super) fn filtered_events(&self) -> &gtk::FilterListModel {
            self.filtered_events.get().expect("constructed")
        }

        fn map_model(&self) -> &gtk::MapListModel {
            self.map_model.get().expect("constructed")
        }

        /*
         * Callbacks
         */

        fn on_filtered_events_items_changed_cb(&self, position: u32, removed: u32, added: u32) {
            let obj = self.obj();

            obj.items_changed(position, removed, added);
            if removed != added {
                obj.notify("n-items");
            }
        }

        fn filter_events_func(&self, item: &glib::Object) -> bool {
            let event = item.downcast_ref::<GcalEvent>().expect("a GcalEvent");

            match self.range.borrow().as_ref() {
                Some(range) => event.overlaps(range),
                None => false,
            }
        }
    }

    fn map_events_to_items_func(event: &glib::Object) -> glib::Object {
        glib::Object::builder::<GcalAgendaViewItem>()
            .property("event", event)
            .build()
            .upcast()
    }
}

glib::wrapper! {
    /// A list model of the events of one day, for the agenda view.
    pub struct GcalAgendaViewDay(ObjectSubclass<imp::GcalAgendaViewDay>)
        @implements gio::ListModel;
}

impl GcalAgendaViewDay {
    pub fn new() -> GcalAgendaViewDay {
        glib::Object::new()
    }

    /// `None` until `set_date` is called.
    pub fn date(&self) -> Option<glib::DateTime> {
        self.imp().date.borrow().clone()
    }

    pub fn set_date(&self, date: Option<&glib::DateTime>) {
        let imp = self.imp();

        if set_date_time(&imp.date, date) {
            imp.range.replace(None);

            if let Some(date) = date {
                let start = glib::DateTime::new(
                    &date.timezone(),
                    date.year(),
                    date.month(),
                    date.day_of_month(),
                    0,
                    0,
                    0.0,
                )
                .expect("date in the GDateTime range");
                let end = start.add_days(1).expect("date in the GDateTime range");

                imp.range.replace(GcalRange::new_take(start, end, GcalRangeType::Default));
            }

            let filter = imp.filtered_events().filter().expect("the filter set at construction");
            // FIXME: better filter change
            filter.changed(gtk::FilterChange::Different);

            self.notify("date");
        }
    }

    /// The unfiltered model of events, `None` until set.
    pub fn model(&self) -> Option<gio::ListModel> {
        self.imp().filtered_events().model()
    }

    pub fn set_model(&self, model: Option<&gio::ListModel>) {
        let filtered_events = self.imp().filtered_events();

        if filtered_events.model().as_ref() != model {
            filtered_events.set_model(model);
            self.notify("model");
        }
    }
}

impl Default for GcalAgendaViewDay {
    fn default() -> Self {
        Self::new()
    }
}
