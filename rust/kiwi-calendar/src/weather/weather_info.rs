// gcal-weather-info.c
//
// Copyright (C) 2017 Florian Brosch <flo.brosch@gmail.com>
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

//! Weather information for one day. Properties are written by hand: the C class keeps a
//! cleared (invalid) `GDate` until construction sets one, which the Properties derive cannot express.

use glib::prelude::*;
use glib::subclass::prelude::*;
use glib::translate::*;
use std::cell::RefCell;
use std::sync::OnceLock;

const G_LOG_DOMAIN: &str = "Weather";

/// `g_return_if_fail()` failure message.
fn return_if_fail_warning(function: &str, expression: &str) {
    glib::g_critical!(G_LOG_DOMAIN, "{}: assertion '{}' failed", function, expression);
}

/// A cleared, invalid `GDate`, as after `g_date_clear()`.
fn cleared_date() -> glib::Date {
    unsafe { from_glib_full(glib::ffi::g_date_new()) }
}

mod imp {
    use super::*;

    pub struct GcalWeatherInfo {
        pub(super) date: RefCell<glib::Date>,
        pub(super) icon_name: RefCell<Option<glib::GString>>,
        pub(super) temperature: RefCell<Option<glib::GString>>,
    }

    impl Default for GcalWeatherInfo {
        fn default() -> Self {
            Self {
                date: RefCell::new(cleared_date()),
                icon_name: RefCell::new(None),
                temperature: RefCell::new(None),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalWeatherInfo {
        const NAME: &'static str = "GcalWeatherInfo";
        type Type = super::GcalWeatherInfo;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalWeatherInfo {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The non-nullable date weather information belongs to.
                    glib::ParamSpecBoxed::builder::<glib::Date>("date").nick("date").blurb("date").construct_only().build(),
                    // Non-nullable Icon name representing the weather.
                    glib::ParamSpecString::builder("icon-name")
                        .nick("icon-name")
                        .blurb("icon-name")
                        .construct_only()
                        .build(),
                    // The temperature as string or %NULL.
                    glib::ParamSpecString::builder("temperature")
                        .nick("temperature")
                        .blurb("temperature")
                        .construct_only()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "date" => self.date.borrow().to_value(),
                "icon-name" => self.icon_name.borrow().to_value(),
                "temperature" => self.temperature.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "date" => self.set_date(value.get::<Option<glib::Date>>().unwrap()),
                "icon-name" => self.set_icon_name(value.get::<Option<&str>>().unwrap()),
                "temperature" => self.set_temperature(value.get::<Option<&str>>().unwrap()),
                _ => unreachable!(),
            }
        }
    }

    impl GcalWeatherInfo {
        /// Setter for :date.
        fn set_date(&self, date: Option<glib::Date>) {
            let Some(date) = date else {
                return_if_fail_warning("gcal_weather_info_set_date", "date != NULL");
                return;
            };

            *self.date.borrow_mut() = date;
        }

        /// Setter for #GcalWeatherInfo:temperature.
        fn set_temperature(&self, temperature: Option<&str>) {
            let Some(temperature) = temperature else {
                return_if_fail_warning("gcal_weather_info_set_temperature", "temperature != NULL");
                return;
            };

            if self.temperature.borrow().as_deref() != Some(temperature) {
                *self.temperature.borrow_mut() = Some(temperature.into());
                self.obj().notify("temperature");
            }
        }

        /// Setter for #GcalWeatherInfo:icon_name.
        fn set_icon_name(&self, icon_name: Option<&str>) {
            let Some(icon_name) = icon_name else {
                return_if_fail_warning("gcal_weather_info_set_icon_name", "icon_name != NULL");
                return;
            };

            if self.icon_name.borrow().as_deref() != Some(icon_name) {
                *self.icon_name.borrow_mut() = Some(icon_name.into());
                self.obj().notify("icon-name");
            }
        }
    }
}

glib::wrapper! {
    /// Data type holding weather information.
    pub struct GcalWeatherInfo(ObjectSubclass<imp::GcalWeatherInfo>);
}

impl GcalWeatherInfo {
    /// Creates a new #GcalWeatherInfo for `date` with the icon name indicating the weather
    /// and the temperature to display.
    pub fn new(date: &glib::Date, icon_name: &str, temperature: &str) -> GcalWeatherInfo {
        glib::Object::builder()
            .property("date", date)
            .property("icon-name", icon_name)
            .property("temperature", temperature)
            .build()
    }

    /// The day this information belongs to (C out-parameter).
    pub fn date(&self) -> glib::Date {
        self.imp().date.borrow().clone()
    }

    pub fn icon_name(&self) -> glib::GString {
        self.imp().icon_name.borrow().clone().unwrap_or_default()
    }

    pub fn temperature(&self) -> glib::GString {
        self.imp().temperature.borrow().clone().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_info_new_and_getters() {
        crate::testing::init();

        let date = glib::Date::from_dmy(19, glib::DateMonth::December, 2026).unwrap();
        let info = GcalWeatherInfo::new(&date, "weather-clear-symbolic", "21 °C");

        assert_eq!(info.date(), date);
        assert_eq!(info.icon_name(), "weather-clear-symbolic");
        assert_eq!(info.temperature(), "21 °C");

        assert_eq!(info.property::<glib::Date>("date"), date);
        assert_eq!(info.property::<String>("icon-name"), "weather-clear-symbolic");
        assert_eq!(info.property::<String>("temperature"), "21 °C");
    }
}
