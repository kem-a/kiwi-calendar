// GTK - The GIMP Toolkit
//
// Copyright (C) 2015 Red Hat, Inc.
// Copyright (C) 2022 Purism SPC
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library. If not, see <http://www.gnu.org/licenses/>.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;
use std::marker::PhantomData;

use crate::i18n::gettext;
use crate::utils::date_time_utils::gcal_date_time_compare_date;
use crate::utils::utils::gcal_util_is_workday;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/common/gcal-date-chooser-day.ui")]
    #[properties(wrapper_type = super::GcalDateChooserDay)]
    pub struct GcalDateChooserDay {
        #[template_child]
        pub(super) dot_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub(super) label: TemplateChild<gtk::Label>,

        pub(super) date: RefCell<Option<glib::DateTime>>,

        // Whether the day has a dot or not. If the day has a dot, the label will be excentered
        // to leave room for the dot, it will be centered otherwise.
        #[property(
            name = "has-dot",
            get = Self::has_dot,
            set = Self::set_has_dot,
            explicit_notify,
            nick = "Has dot",
            blurb = "Whether the day has a dot or not",
        )]
        has_dot: PhantomData<bool>,
        // Whether the dot is visible or not. There will be no visible dot if "has-dot" is false.
        #[property(
            name = "dot-visible",
            get = Self::dot_visible,
            set = Self::set_dot_visible,
            explicit_notify,
            nick = "Dot visible",
            blurb = "Whether the dot is visible or not",
        )]
        dot_visible: PhantomData<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalDateChooserDay {
        const NAME: &'static str = "GcalDateChooserDay";
        type Type = super::GcalDateChooserDay;
        type ParentType = gtk::Button;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl GcalDateChooserDay {
        fn has_dot(&self) -> bool {
            self.dot_revealer.is_visible()
        }

        fn set_has_dot(&self, has_dot: bool) {
            if self.dot_revealer.is_visible() == has_dot {
                return;
            }

            self.dot_revealer.set_visible(has_dot);

            self.obj().notify_has_dot();
        }

        fn dot_visible(&self) -> bool {
            self.dot_revealer.reveals_child()
        }

        fn set_dot_visible(&self, dot_visible: bool) {
            if self.dot_revealer.reveals_child() == dot_visible {
                return;
            }

            self.dot_revealer.set_reveal_child(dot_visible);

            self.obj().notify_dot_visible();
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalDateChooserDay {
        fn dispose(&self) {
            self.date.replace(None);
        }
    }

    impl WidgetImpl for GcalDateChooserDay {}
    impl ButtonImpl for GcalDateChooserDay {}
}

glib::wrapper! {
    pub struct GcalDateChooserDay(ObjectSubclass<imp::GcalDateChooserDay>)
        @extends gtk::Button, gtk::Widget,
        @implements gtk::Accessible, gtk::Actionable, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalDateChooserDay {
    pub fn new() -> GcalDateChooserDay {
        glib::Object::new()
    }

    /// `None` until `set_date` is called.
    pub fn date(&self) -> Option<glib::DateTime> {
        self.imp().date.borrow().clone()
    }

    pub fn set_date(&self, date: &glib::DateTime) {
        let imp = self.imp();

        imp.date.replace(Some(date.clone()));

        let now = glib::DateTime::now(&date.timezone()).expect("current time");
        let today = gcal_date_time_compare_date(Some(date), Some(&now)) == 0;
        let weekday = date.day_of_week();

        if today {
            self.add_css_class("today");
        } else {
            self.remove_css_class("today");
        }

        if gcal_util_is_workday(weekday as u32) {
            self.remove_css_class("non-workday");
        } else {
            self.add_css_class("non-workday");
        }

        let text = format!("{}", date.day_of_month());
        imp.label.set_label(&text);

        // Translators: %B is the month name, and %e is the day as a number.
        // More formats can be found on the doc:
        // https://docs.gtk.org/glib/method.DateTime.format.html
        let accessible_label = date.format(&gettext("%B %e")).unwrap_or_default();
        self.update_property(&[gtk::accessible::Property::Label(&accessible_label)]);
    }

    pub fn set_other_month(&self, other_month: bool) {
        if other_month {
            self.add_css_class("other-month");
        } else {
            self.remove_css_class("other-month");
        }
    }

    pub fn set_selected(&self, selected: bool) {
        if selected {
            self.set_state_flags(gtk::StateFlags::SELECTED, false);
            self.remove_css_class("flat");
        } else {
            self.unset_state_flags(gtk::StateFlags::SELECTED);
            self.add_css_class("flat");
        }
    }
}

impl Default for GcalDateChooserDay {
    fn default() -> Self {
        Self::new()
    }
}
