// gcal-calendar-navigation-button.c
//
// Copyright 2025 Markus Göllnitz <camelcasenick@bewares.it>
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

use std::cell::{Cell, RefCell};

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::gui::common::date_chooser::GcalDateChooser;
use crate::i18n::gettext;

/// Puts the month name of a date format in bold markup.
pub fn bold_month(format: &str) -> String {
    let format = glib::markup_escape_text(format);
    let month = if format.contains("%OB") { "%OB" } else { "%B" };
    format.replacen(month, &format!("<b>{month}</b>"), 1)
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate, glib::Properties)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-calendar-navigation-button.ui")]
    #[properties(wrapper_type = super::GcalCalendarNavigationButton)]
    pub struct GcalCalendarNavigationButton {
        // The active/selected date
        #[property(get, set = Self::set_active_date, nullable)]
        pub(super) active_date: RefCell<Option<glib::DateTime>>,
        // Whether the date chooser is active, or a static date should be displayed
        #[property(get, set = Self::set_active, default = true)]
        pub(super) active: Cell<bool>,

        #[template_child]
        pub(super) button_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) static_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) stack: TemplateChild<gtk::Stack>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalCalendarNavigationButton {
        const NAME: &'static str = "GcalCalendarNavigationButton";
        type Type = super::GcalCalendarNavigationButton;
        type ParentType = adw::Bin;

        fn class_init(klass: &mut Self::Class) {
            // The template instantiates it by name.
            GcalDateChooser::ensure_type();

            klass.bind_template();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            // The pspec default, which the template's visible "active" page matches.
            // SAFETY: only the private struct is touched.
            unsafe { obj.as_ref() }.imp().active.set(true);

            obj.init_template();
        }
    }

    impl GcalCalendarNavigationButton {
        fn set_active_date(&self, active_date: Option<glib::DateTime>) {
            // Translators: %OB is the month name and %Y is the year.
            // More formats can be found on the doc:
            // https://docs.gtk.org/glib/method.DateTime.format.html
            let format = bold_month(&gettext("%OB %Y"));
            if let Some(Ok(markup)) = active_date.as_ref().map(|date| date.format(&format)) {
                self.button_label.set_markup(&markup);
                self.static_label.set_markup(&markup);
            }

            self.active_date.replace(active_date);
        }

        fn set_active(&self, active: bool) {
            self.active.set(active);
            self.stack.set_visible_child_name(if active { "active" } else { "inactive" });
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalCalendarNavigationButton {}

    impl WidgetImpl for GcalCalendarNavigationButton {}
    impl BinImpl for GcalCalendarNavigationButton {}
}

glib::wrapper! {
    pub struct GcalCalendarNavigationButton(ObjectSubclass<imp::GcalCalendarNavigationButton>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
