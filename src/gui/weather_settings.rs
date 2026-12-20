// gcal-weather-settings.c
//
// Copyright © 2018 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use std::cell::{Cell, RefCell};

use glib::translate::{FromGlibPtrFull, ToGlibPtr};
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::utils::utils::gcal_default_application;

const G_LOG_DOMAIN: &str = "GcalWeatherSettings";

/// `gweather_location_deserialize()`, which returns NULL for an unknown location (the
/// binding assumes it never does).
fn deserialize_location(world: &gweather::Location, serialized: &glib::Variant) -> Option<gweather::Location> {
    // SAFETY: both pointers are valid for the call, which returns a new reference or NULL.
    unsafe {
        Option::from_glib_full(gweather::ffi::gweather_location_deserialize(
            world.to_glib_none().0,
            serialized.to_glib_none().0,
        ))
    }
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-weather-settings.ui")]
    pub struct GcalWeatherSettings {
        #[template_child]
        pub(super) show_weather_switch: TemplateChild<gtk::Switch>,
        #[template_child]
        pub(super) weather_auto_location_switch: TemplateChild<gtk::Switch>,
        #[template_child]
        pub(super) weather_location_entry: TemplateChild<gtk::Entry>,

        pub(super) location: RefCell<Option<gweather::Location>>,

        // Replaces g_signal_handlers_block_by_func() on the template callbacks
        pub(super) block_callbacks: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalWeatherSettings {
        const NAME: &'static str = "GcalWeatherSettings";
        type Type = super::GcalWeatherSettings;
        type ParentType = gtk::Box;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalWeatherSettings {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_show_weather_changed_cb(_wswitch: &gtk::Switch, _pspec: &glib::ParamSpec, settings: &super::GcalWeatherSettings) {
            let imp = settings.imp();

            if imp.block_callbacks.get() {
                return;
            }

            imp.save_weather_settings();
            imp.update_menu_weather_sensitivity();
            imp.manage_weather_service();
        }

        #[template_callback]
        fn on_weather_auto_location_changed_cb(
            _lswitch: &gtk::Switch,
            _pspec: &glib::ParamSpec,
            settings: &super::GcalWeatherSettings,
        ) {
            let imp = settings.imp();

            if imp.block_callbacks.get() {
                return;
            }

            imp.save_weather_settings();
            imp.update_menu_weather_sensitivity();
            imp.manage_weather_service();
        }

        #[template_callback]
        fn on_weather_location_searchbox_changed_cb(entry: &gtk::Entry, settings: &super::GcalWeatherSettings) {
            let imp = settings.imp();

            if imp.block_callbacks.get() {
                return;
            }

            imp.save_weather_settings();

            let auto_location = imp.weather_auto_location_switch.is_active();
            let location = imp.get_checked_fixed_location();

            // C unrefs the NULL location in the else branch, a critical
            if location.is_none() && !auto_location && entry.text_length() > 0 {
                imp.weather_location_entry.add_css_class("error");
            } else {
                imp.weather_location_entry.remove_css_class("error");
                imp.manage_weather_service();
            }
        }
    }

    impl GcalWeatherSettings {
        /*
         * Auxiliary methods
         */

        fn load_weather_settings(&self) {
            let context = gcal_default_application().context();
            let settings = context.settings();

            let value = settings.value("weather-settings");

            let (show_weather, auto_location, location_name, location) =
                value.get::<(bool, bool, String, Option<glib::Variant>)>().expect("a (bbsmv) setting");

            self.block_callbacks.set(true);

            self.show_weather_switch.set_active(show_weather);
            self.weather_auto_location_switch.set_active(auto_location);

            if location.is_none() && !auto_location {
                self.weather_location_entry.set_text(&location_name);
                self.weather_location_entry.add_css_class("error");
            } else {
                let world = gweather::Location::world();
                let weather_location = match (&world, &location) {
                    (Some(world), Some(location)) => deserialize_location(world, location),
                    _ => None,
                };

                self.location.replace(weather_location);

                let name = self.location.borrow().as_ref().and_then(|location| location.name());
                self.weather_location_entry.set_text(name.as_deref().unwrap_or(""));
            }

            self.block_callbacks.set(false);
        }

        fn save_weather_settings(&self) {
            let context = gcal_default_application().context();

            let vlocation = self.location.borrow().as_ref().map(|location| location.serialize());

            let settings = context.settings();
            let value = (
                self.show_weather_switch.is_active(),
                self.weather_auto_location_switch.is_active(),
                self.weather_location_entry.text().to_string(),
                vlocation,
            )
                .to_variant();

            if settings.set_value("weather-settings", &value).is_err() {
                glib::g_warning!(G_LOG_DOMAIN, "Could not persist weather settings");
            }
        }

        fn update_menu_weather_sensitivity(&self) {
            let weather_enabled = self.show_weather_switch.is_active();
            let autoloc_enabled = self.weather_auto_location_switch.is_active();

            self.weather_auto_location_switch.set_sensitive(weather_enabled);
            self.weather_location_entry.set_sensitive(weather_enabled && !autoloc_enabled);
        }

        fn get_checked_fixed_location(&self) -> Option<gweather::Location> {
            // NOTE: This check feels shabby. However, I couldn't find a better
            // one without iterating the model. has-custom-text does not work
            // properly. Lets go with it for now.
            self.location.borrow().clone().filter(|location| location.name().is_some())
        }

        fn manage_weather_service(&self) {
            let context = gcal_default_application().context();

            let weather_service = context.weather_service();

            if self.show_weather_switch.is_active() {
                let mut location = None;

                if !self.weather_auto_location_switch.is_active() {
                    location = self.get_checked_fixed_location();

                    if location.is_none() {
                        glib::g_warning!(
                            G_LOG_DOMAIN,
                            "Unknown location '{}' selected",
                            self.weather_location_entry.text()
                        );
                    }
                }

                weather_service.set_location(location.as_ref());
                weather_service.activate();
            } else {
                weather_service.deactivate();
            }
        }
    }

    impl ObjectImpl for GcalWeatherSettings {
        fn constructed(&self) {
            self.parent_constructed();

            self.load_weather_settings();
            self.update_menu_weather_sensitivity();
            self.manage_weather_service();
        }
    }

    impl WidgetImpl for GcalWeatherSettings {}
    impl BoxImpl for GcalWeatherSettings {}
}

glib::wrapper! {
    pub struct GcalWeatherSettings(ObjectSubclass<imp::GcalWeatherSettings>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}
