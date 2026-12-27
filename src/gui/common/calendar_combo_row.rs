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

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::core::calendar::GcalCalendar;
use crate::gui::common::calendar_row::GcalCalendarRow;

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

            item.set_child(Some(&box_));
        }

        #[template_callback]
        fn calendar_item_bind_cb(
            _factory: &gtk::SignalListItemFactory,
            item: &gtk::ListItem,
            this: &super::GcalCalendarComboRow,
        ) {
            let row = this.upcast_ref::<adw::ComboRow>();

            let calendar = item.item().and_downcast::<GcalCalendar>().unwrap();
            let box_ = item.child().expect("set in calendar_item_setup_cb").downcast::<gtk::Box>().unwrap();
            let checkmark = box_.last_child().unwrap();

            let calendar_row = GcalCalendarRow::new(&calendar);
            box_.prepend(&calendar_row);

            let popup = box_.ancestor(gtk::Popover::static_type());
            if popup.is_some_and(|popup| popup.is_ancestor(row)) {
                box_.set_spacing(0);
                checkmark.set_visible(true);

                // Disconnected when unbinding drops the calendar row
                row.connect_closure(
                    "notify::selected-item",
                    false,
                    glib::closure_local!(
                        #[watch]
                        calendar_row,
                        move |row: adw::ComboRow, _: glib::ParamSpec| update_checkmark(&row, calendar_row)
                    ),
                );

                update_checkmark(row, &calendar_row);
            } else {
                box_.set_spacing(6);
                checkmark.set_visible(false);
            }
        }

        #[template_callback]
        fn calendar_item_unbind_cb(_factory: &gtk::SignalListItemFactory, item: &gtk::ListItem) {
            let box_ = item.child().and_downcast::<gtk::Box>();
            let calendar_row = box_.as_ref().and_then(|box_| box_.first_child()).and_downcast::<GcalCalendarRow>();

            if let (Some(box_), Some(calendar_row)) = (box_, calendar_row) {
                box_.remove(&calendar_row);
            }
        }
    }

    /// Shows the checkmark next to `calendar_row` when its calendar is the selected one.
    fn update_checkmark(row: &adw::ComboRow, calendar_row: &GcalCalendarRow) {
        let selected = row.selected_item().and_downcast::<GcalCalendar>();

        if let Some(checkmark) = calendar_row.next_sibling() {
            checkmark.set_opacity(if selected == Some(calendar_row.calendar()) { 1.0 } else { 0.0 });
        }
    }

    impl ObjectImpl for GcalCalendarComboRow {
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
