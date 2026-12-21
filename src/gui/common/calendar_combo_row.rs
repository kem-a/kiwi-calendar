// gcal-calendar-combo-row.c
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

use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::core::calendar::GcalCalendar;
use crate::gui::common::calendar_row::GcalCalendarRow;

// Keys of the widgets C stores on each list item with g_object_set_data().
const BOX_KEY: &str = "box";
const CHECKMARK_KEY: &str = "checkmark";
// The calendar row of the bound item, removed again on unbind.
const CALENDAR_ROW_KEY: &str = "gcal-calendar-combo-row-calendar-row";
// Stands in for g_signal_handlers_disconnect_by_func (row, on_calendar_selected_cb, item).
const SELECTED_HANDLER_KEY: &str = "gcal-calendar-combo-row-selected-handler";

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/common/gcal-calendar-combo-row.ui")]
    pub struct GcalCalendarComboRow {}

    #[glib::object_subclass]
    impl ObjectSubclass for GcalCalendarComboRow {
        const NAME: &'static str = "GcalCalendarComboRow";
        type Type = super::GcalCalendarComboRow;
        type ParentType = adw::ComboRow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalCalendarComboRow {
        /*
         * Callbacks
         */

        #[template_callback]
        fn calendar_item_setup_cb(_factory: &gtk::SignalListItemFactory, item: &gtk::ListItem) {
            let box_ = gtk::Box::new(gtk::Orientation::Horizontal, 0);

            let checkmark = glib::Object::builder::<gtk::Image>()
                .property("accessible-role", gtk::AccessibleRole::Presentation)
                .property("icon-name", "object-select-symbolic")
                .build();
            box_.append(&checkmark);

            // SAFETY: these keys are only read back with the same types below.
            unsafe {
                item.set_data(BOX_KEY, box_.clone());
                item.set_data(CHECKMARK_KEY, checkmark);
            }

            item.set_child(Some(&box_));
        }

        #[template_callback]
        fn calendar_item_bind_cb(
            _factory: &gtk::SignalListItemFactory,
            item: &gtk::ListItem,
            this: &super::GcalCalendarComboRow,
        ) {
            let row = this.upcast_ref::<adw::ComboRow>();

            let data = item.item().and_downcast::<GcalCalendar>().unwrap();

            // SAFETY: set in calendar_item_setup_cb with these types.
            let (box_, checkmark) = unsafe {
                (
                    item.data::<gtk::Box>(BOX_KEY).unwrap().as_ref().clone(),
                    item.data::<gtk::Image>(CHECKMARK_KEY).unwrap().as_ref().clone(),
                )
            };

            let calendar_row = GcalCalendarRow::new(&data);

            box_.insert_child_after(&calendar_row, None::<&gtk::Widget>);
            // SAFETY: only read back as a GcalCalendarRow in calendar_item_unbind_cb.
            unsafe { item.set_data(CALENDAR_ROW_KEY, calendar_row) };

            let popup = box_.ancestor(gtk::Popover::static_type());
            if popup.is_some_and(|popup| popup.is_ancestor(row)) {
                box_.set_spacing(0);
                checkmark.set_visible(true);

                let handler = row.connect_selected_item_notify(glib::clone!(
                    #[weak]
                    item,
                    move |row| on_calendar_selected_cb(row, &item)
                ));
                // SAFETY: only read back as a SignalHandlerId in calendar_item_unbind_cb.
                unsafe { item.set_data(SELECTED_HANDLER_KEY, handler) };

                on_calendar_selected_cb(row, item);
            } else {
                box_.set_spacing(6);
                checkmark.set_visible(false);
            }
        }

        #[template_callback]
        fn calendar_item_unbind_cb(
            _factory: &gtk::SignalListItemFactory,
            item: &gtk::ListItem,
            this: &super::GcalCalendarComboRow,
        ) {
            // SAFETY: set in calendar_item_bind_cb as a SignalHandlerId.
            if let Some(handler) = unsafe { item.steal_data::<glib::SignalHandlerId>(SELECTED_HANDLER_KEY) } {
                this.disconnect(handler);
            }

            // SAFETY: set in calendar_item_bind_cb as a GcalCalendarRow.
            if let Some(calendar_row) = unsafe { item.steal_data::<GcalCalendarRow>(CALENDAR_ROW_KEY) } {
                calendar_row.unparent();
            }
        }
    }

    fn on_calendar_selected_cb(row: &adw::ComboRow, item: &gtk::ListItem) {
        // SAFETY: set in calendar_item_setup_cb as a GtkImage.
        let checkmark = unsafe { item.data::<gtk::Image>(CHECKMARK_KEY).unwrap().as_ref().clone() };

        if row.selected_item() == item.item() {
            checkmark.set_opacity(1.0);
        } else {
            checkmark.set_opacity(0.0);
        }
    }

    impl ObjectImpl for GcalCalendarComboRow {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The selected calendar of the combo row.
                    glib::ParamSpecObject::builder::<GcalCalendar>("calendar")
                        .nick("Calendar of the combo row")
                        .blurb("The selected calendar from the combo row")
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "calendar" => self.obj().calendar().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "calendar" => self.obj().set_calendar(value.get::<Option<GcalCalendar>>().unwrap().as_ref()),
                _ => unreachable!(),
            }
        }
    }

    impl WidgetImpl for GcalCalendarComboRow {}
    impl ListBoxRowImpl for GcalCalendarComboRow {}
    impl PreferencesRowImpl for GcalCalendarComboRow {}
    impl ActionRowImpl for GcalCalendarComboRow {}
    impl ComboRowImpl for GcalCalendarComboRow {}
}

glib::wrapper! {
    pub struct GcalCalendarComboRow(ObjectSubclass<imp::GcalCalendarComboRow>)
        @extends adw::ComboRow, adw::ActionRow, adw::PreferencesRow, gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalCalendarComboRow {
    pub fn new() -> GcalCalendarComboRow {
        glib::Object::new()
    }

    /// The selected calendar, `None` without a model or selection.
    pub fn calendar(&self) -> Option<GcalCalendar> {
        self.selected_item().and_downcast::<GcalCalendar>()
    }

    /// Selects `calendar` if the model has it.
    pub fn set_calendar(&self, calendar: Option<&GcalCalendar>) {
        let Some(model) = self.model() else {
            return;
        };

        for i in 0..model.n_items() {
            let aux = model.item(i);
            if aux.as_ref() == calendar.map(|c| c.upcast_ref::<glib::Object>()) {
                self.set_selected(i);
                self.notify("calendar");
                break;
            }
        }
    }
}

impl Default for GcalCalendarComboRow {
    fn default() -> Self {
        Self::new()
    }
}
