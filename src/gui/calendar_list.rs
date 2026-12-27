// gcal-calendar-list.c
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

use std::cell::OnceCell;

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;
use gtk::gdk;

use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::utils::utils::{gcal_default_application, gcal_util_get_circle_paintable_from_color};

mod imp {
    use super::*;

    /// A row that knows its calendar.
    #[derive(Default)]
    pub struct GcalCalendarListRow {
        pub(super) calendar: OnceCell<GcalCalendar>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalCalendarListRow {
        const NAME: &'static str = "GcalCalendarListRow";
        type Type = super::GcalCalendarListRow;
        type ParentType = gtk::ListBoxRow;
    }

    impl ObjectImpl for GcalCalendarListRow {}
    impl WidgetImpl for GcalCalendarListRow {}
    impl ListBoxRowImpl for GcalCalendarListRow {}

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-calendar-list.ui")]
    pub struct GcalCalendarList {
        #[template_child]
        pub(super) calendar_listbox: TemplateChild<gtk::ListBox>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalCalendarList {
        const NAME: &'static str = "GcalCalendarList";
        type Type = super::GcalCalendarList;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalCalendarList {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_listbox_row_activated_cb(_listbox: &gtk::ListBox, row: &gtk::ListBoxRow, _this: &super::GcalCalendarList) {
            let calendar = row_calendar(row);

            calendar.set_visible(!calendar.visible());

            row.update_state(&[gtk::accessible::State::Checked(tristate(calendar.visible()))]);
        }
    }

    impl ObjectImpl for GcalCalendarList {
        fn constructed(&self) {
            self.parent_constructed();

            let calendars_model = create_sorted_calendars_model();

            self.calendar_listbox.bind_model(Some(&calendars_model), create_row_func);
            self.calendar_listbox.set_header_func(update_header_func);
        }
    }

    impl WidgetImpl for GcalCalendarList {}
    impl BinImpl for GcalCalendarList {}
}

glib::wrapper! {
    pub struct GcalCalendarListRow(ObjectSubclass<imp::GcalCalendarListRow>)
        @extends gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

glib::wrapper! {
    pub struct GcalCalendarList(ObjectSubclass<imp::GcalCalendarList>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/*
 * Auxiliary methods
 */

/// C passes a gboolean where GTK expects a GtkAccessibleTristate.
fn tristate(checked: bool) -> gtk::AccessibleTristate {
    if checked {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    }
}

fn row_calendar(row: &gtk::ListBoxRow) -> &GcalCalendar {
    let row = row.downcast_ref::<GcalCalendarListRow>().expect("made by create_row_func");
    row.imp().calendar.get().expect("set in create_row_func")
}

fn create_row_func(data: &glib::Object) -> gtk::Widget {
    let calendar = data.downcast_ref::<GcalCalendar>().unwrap();

    let row: GcalCalendarListRow = glib::Object::new();
    row.imp().calendar.set(calendar.clone()).expect("a new row");

    // main box
    let box_ = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    box_.set_margin_start(6);
    box_.set_margin_end(6);

    // source color icon
    let icon = gtk::Image::new();
    icon.add_css_class("calendar-color-image");
    calendar
        .bind_property("color", &icon, "paintable")
        .transform_to(|_, rgba: gdk::RGBA| Some(gcal_util_get_circle_paintable_from_color(&rgba, 16)))
        .sync_create()
        .build();

    // source name label, following renames
    let label = gtk::Label::new(None);
    label.set_xalign(0.0);
    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    label.set_hexpand(true);
    calendar.bind_property("name", &label, "label").sync_create().build();
    calendar.bind_property("name", &label, "tooltip-text").sync_create().build();

    let image = gtk::Image::from_icon_name("checkmark-small-symbolic");
    calendar.bind_property("visible", &image, "visible").sync_create().build();

    box_.append(&icon);
    box_.append(&label);
    box_.append(&image);
    row.set_child(Some(&box_));

    row.set_property("accessible-role", gtk::AccessibleRole::Checkbox);
    row.update_state(&[gtk::accessible::State::Checked(tristate(calendar.visible()))]);

    // The checked state follows the calendar, however its visibility changes
    calendar.connect_closure(
        "notify::visible",
        false,
        glib::closure_local!(
            #[watch]
            row,
            move |calendar: GcalCalendar, _: glib::ParamSpec| {
                row.update_state(&[gtk::accessible::State::Checked(tristate(calendar.visible()))]);
            }
        ),
    );

    row.upcast()
}

fn create_sorted_calendars_model() -> gio::ListModel {
    let context = gcal_default_application().context();
    let manager = context.manager();

    let sorter = gtk::StringSorter::new(Some(gtk::PropertyExpression::new(
        eds::ESource::static_type(),
        Some(gtk::PropertyExpression::new(
            GcalCalendar::static_type(),
            None::<gtk::Expression>,
            "parent-source",
        )),
        "display-name",
    )));
    let sort_model = gtk::SortListModel::new(Some(manager.calendars_model()), Some(sorter));

    sort_model.upcast()
}

fn update_header_func(row: &gtk::ListBoxRow, before: Option<&gtk::ListBoxRow>) {
    let calendar = row_calendar(row);
    let parent = calendar.parent_source();
    let parent_name = parent.as_ref().and_then(|p| p.get_display_name());

    let header = match before {
        Some(before) => {
            let before_calendar = row_calendar(before);
            let before_parent = before_calendar.parent_source();
            let before_parent_name = before_parent.as_ref().and_then(|p| p.get_display_name());

            if parent_name != before_parent_name {
                Some(
                    gtk::Label::builder()
                        .label(parent_name.as_deref().unwrap_or(""))
                        .css_classes(["heading"])
                        .ellipsize(gtk::pango::EllipsizeMode::End)
                        .xalign(0.0)
                        .margin_top(18)
                        .margin_bottom(6)
                        .margin_start(18)
                        .margin_end(18)
                        .build(),
                )
            } else {
                None
            }
        }
        None => Some(
            gtk::Label::builder()
                .label(parent_name.as_deref().unwrap_or(""))
                .css_classes(["heading"])
                .xalign(0.0)
                .margin_top(18)
                .margin_bottom(6)
                .margin_start(18)
                .margin_end(18)
                .build(),
        ),
    };

    row.set_header(header.as_ref());
}
