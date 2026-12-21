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
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;

use crate::gui::common::date_chooser::GcalDateChooser;
use crate::i18n::gettext;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-calendar-navigation-button.ui")]
    pub struct GcalCalendarNavigationButton {
        pub(super) active_date: RefCell<Option<glib::DateTime>>,
        pub(super) active: Cell<bool>,

        #[template_child]
        pub(super) button: TemplateChild<gtk::MenuButton>,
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

    impl ObjectImpl for GcalCalendarNavigationButton {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecBoxed::builder::<glib::DateTime>("active-date")
                        .blurb("The active/selected date")
                        .build(),
                    glib::ParamSpecBoolean::builder("active")
                        .blurb("Whether the date chooser is active, or a static date should be displayed")
                        .default_value(true)
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "active-date" => self.active_date.borrow().to_value(),
                "active" => self.active.get().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "active-date" => {
                    let active_date = value.get::<Option<glib::DateTime>>().unwrap();
                    self.active_date.replace(active_date.clone());

                    // C dereferences NULL here; Rust keeps the label.
                    let Some(active_date) = active_date else {
                        return;
                    };

                    // Translators: %OB is the month name and %Y is the year.
                    // More formats can be found on the doc:
                    // https://docs.gtk.org/glib/method.DateTime.format.html
                    if let Ok(format) = active_date.format(&gettext("%OB %Y")) {
                        self.button.set_label(&format);
                    }
                }
                "active" => {
                    let active = value.get::<bool>().unwrap();
                    self.active.set(active);
                    self.stack.set_visible_child_name(if active { "active" } else { "inactive" });
                }
                _ => unreachable!(),
            }
        }
    }

    impl WidgetImpl for GcalCalendarNavigationButton {}
    impl BinImpl for GcalCalendarNavigationButton {}
}

glib::wrapper! {
    pub struct GcalCalendarNavigationButton(ObjectSubclass<imp::GcalCalendarNavigationButton>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}
