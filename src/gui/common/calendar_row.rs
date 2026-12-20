// gcal-calendar-row.c
//
// Copyright 2024 Diego Iván M.E <diegoivan.mae@gmail.com>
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
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use gtk::gdk;

use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::i18n::gettext;
use crate::utils::utils::gcal_util_get_circle_paintable_from_color;

const G_LOG_DOMAIN: &str = "GcalCalendarRow";

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/common/gcal-calendar-row.ui")]
    pub struct GcalCalendarRow {
        #[template_child]
        pub(super) suffix: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) header_box: TemplateChild<gtk::Box>,
        #[template_child]
        pub(super) color_image: TemplateChild<gtk::Image>,
        #[template_child]
        pub(super) visibility_image: TemplateChild<gtk::Image>,
        pub(super) calendar: RefCell<Option<GcalCalendar>>,
        // C uses g_signal_connect_object(), which disconnects when the row goes away.
        pub(super) visible_handler: RefCell<Option<glib::SignalHandlerId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalCalendarRow {
        const NAME: &'static str = "GcalCalendarRow";
        type Type = super::GcalCalendarRow;
        type ParentType = adw::PreferencesRow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for GcalCalendarRow {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![glib::ParamSpecObject::builder::<GcalCalendar>("calendar")
                    .nick("Calendar")
                    .blurb("Calendar")
                    .construct_only()
                    .explicit_notify()
                    .build()]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "calendar" => self.calendar.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "calendar" => {
                    assert!(self.calendar.borrow().is_none());
                    self.set_calendar(value.get::<Option<GcalCalendar>>().unwrap());
                }
                _ => unreachable!(),
            }
        }

        fn dispose(&self) {
            if let (Some(calendar), Some(handler)) = (self.calendar.borrow().as_ref(), self.visible_handler.take()) {
                calendar.disconnect(handler);
            }
        }
    }

    impl WidgetImpl for GcalCalendarRow {}
    impl ListBoxRowImpl for GcalCalendarRow {}
    impl PreferencesRowImpl for GcalCalendarRow {}

    impl GcalCalendarRow {
        fn updated_visibility_cb(&self) {
            let obj = self.obj();
            let visible = self.calendar.borrow().as_ref().unwrap().visible();

            self.visibility_image.set_visible(!visible);

            if !visible {
                obj.update_property(&[gtk::accessible::Property::Description(&gettext("This calendar is hidden"))]);
            } else {
                // C sets a NULL description.
                obj.reset_property(gtk::AccessibleProperty::Description);
            }
        }

        fn set_calendar(&self, calendar: Option<GcalCalendar>) {
            let Some(calendar) = calendar else {
                glib::g_critical!(G_LOG_DOMAIN, "set_calendar: assertion 'GCAL_IS_CALENDAR (calendar)' failed");
                return;
            };
            let obj = self.obj();

            self.calendar.replace(Some(calendar.clone()));

            calendar
                .bind_property("color", &*self.color_image, "paintable")
                .transform_to(|_, rgba: gdk::RGBA| Some(gcal_util_get_circle_paintable_from_color(&rgba, 16)))
                .sync_create()
                .build();

            let handler = calendar.connect_notify_local(
                Some("visible"),
                glib::clone!(
                    #[weak]
                    obj,
                    move |_, _| obj.imp().updated_visibility_cb()
                ),
            );
            self.visible_handler.replace(Some(handler));

            calendar.bind_property("name", &*obj, "title").sync_create().build();

            self.updated_visibility_cb();
        }
    }
}

glib::wrapper! {
    pub struct GcalCalendarRow(ObjectSubclass<imp::GcalCalendarRow>)
        @extends adw::PreferencesRow, gtk::ListBoxRow, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalCalendarRow {
    pub fn new(calendar: &GcalCalendar) -> GcalCalendarRow {
        glib::Object::builder().property("calendar", calendar).build()
    }

    pub fn calendar(&self) -> GcalCalendar {
        self.imp().calendar.borrow().clone().expect("GcalCalendarRow built without a calendar")
    }

    /// `widget` must have no parent.
    pub fn add_suffix(&self, widget: &impl IsA<gtk::Widget>) {
        let imp = self.imp();

        if widget.parent().is_some() {
            glib::g_critical!(
                G_LOG_DOMAIN,
                "gcal_calendar_row_add_suffix: assertion 'gtk_widget_get_parent (widget) == NULL' failed"
            );
            return;
        }

        imp.suffix.set_visible(true);
        imp.suffix.append(widget);
    }

    pub fn first_suffix_child(&self) -> Option<gtk::Widget> {
        self.imp().suffix.first_child()
    }

    pub fn add_header_class(&self) {
        self.imp().header_box.add_css_class("header");
    }

    pub fn remove_header_class(&self) {
        self.imp().header_box.remove_css_class("header");
    }
}
