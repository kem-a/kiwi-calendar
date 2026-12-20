// gcal-context.c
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

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::OnceLock;

use gio::prelude::*;
use glib::subclass::prelude::*;

use crate::core::clock::GcalClock;
use crate::core::manager::GcalManager;
use crate::core::time_zone_monitor::GcalTimeZoneMonitor;
use crate::enums::GcalTimeFormat;
use crate::search::search_engine::GcalSearchEngine;
use crate::utils::utils::gcal_util_get_first_weekday_iso;
use crate::weather::weather_service::GcalWeatherService;

const G_LOG_DOMAIN: &str = "GcalContext";

const DESKTOP_SETTINGS_INTERFACE_NAMESPACE: &str = "org.gnome.desktop.interface";
const DESKTOP_SETTINGS_CALENDAR_NAMESPACE: &str = "org.gnome.desktop.calendar";
const CLOCK_FORMAT_KEY: &str = "clock-format";
const CALENDAR_WEEK_START_DAY_KEY: &str = "week-start-day";

/// `GDesktopWeekday` from gsettings-desktop-schemas (header only, so no crate provides it).
/// C registers it with glib-mkenums; the nicks match the GSettings enum nicks.
#[derive(Debug, Eq, PartialEq, Clone, Copy, Default, glib::Enum)]
#[enum_type(name = "GDesktopWeekday")]
#[repr(i32)]
pub enum GDesktopWeekday {
    #[default]
    #[enum_value(name = "G_DESKTOP_WEEKDAY_DEFAULT", nick = "default")]
    Default = 0,
    #[enum_value(name = "G_DESKTOP_WEEKDAY_MONDAY", nick = "monday")]
    Monday = 1,
    #[enum_value(name = "G_DESKTOP_WEEKDAY_TUESDAY", nick = "tuesday")]
    Tuesday = 2,
    #[enum_value(name = "G_DESKTOP_WEEKDAY_WEDNESDAY", nick = "wednesday")]
    Wednesday = 3,
    #[enum_value(name = "G_DESKTOP_WEEKDAY_THURSDAY", nick = "thursday")]
    Thursday = 4,
    #[enum_value(name = "G_DESKTOP_WEEKDAY_FRIDAY", nick = "friday")]
    Friday = 5,
    #[enum_value(name = "G_DESKTOP_WEEKDAY_SATURDAY", nick = "saturday")]
    Saturday = 6,
    #[enum_value(name = "G_DESKTOP_WEEKDAY_SUNDAY", nick = "sunday")]
    Sunday = 7,
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalContext {
        pub(super) settings_portal: OnceCell<gio::DBusProxy>,

        pub(super) clock: OnceCell<GcalClock>,
        pub(super) manager: OnceCell<GcalManager>,
        pub(super) search_engine: RefCell<Option<GcalSearchEngine>>,
        pub(super) settings: OnceCell<gio::Settings>,
        pub(super) time_format: Cell<GcalTimeFormat>,
        pub(super) weather_service: OnceCell<GcalWeatherService>,

        pub(super) timezone_monitor: OnceCell<GcalTimeZoneMonitor>,
        pub(super) week_start_day: Cell<GDesktopWeekday>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalContext {
        const NAME: &'static str = "GcalContext";
        type Type = super::GcalContext;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalContext {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecObject::builder::<GcalClock>("clock")
                        .nick("Wall clock")
                        .blurb("Main clock driving the calendar timeline")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecObject::builder::<GcalManager>("manager")
                        .nick("Data manager")
                        .blurb("Data manager of the application")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecObject::builder::<GcalSearchEngine>("search-engine")
                        .nick("Search engine")
                        .blurb("Search engine")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecObject::builder::<gio::Settings>("settings")
                        .nick("Kiwi Calendar settings")
                        .blurb("Kiwi Calendar settings")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecEnum::builder_with_default("time-format", GcalTimeFormat::Format24h)
                        .nick("Time format")
                        .blurb("System time format")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecBoxed::builder::<glib::TimeZone>("timezone")
                        .nick("Timezone")
                        .blurb("System timezone")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecObject::builder::<GcalWeatherService>("weather-service")
                        .nick("Weather service")
                        .blurb("Weather service")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecEnum::builder_with_default(
                        "week-start-day",
                        weekday_from_value(gcal_util_get_first_weekday_iso()),
                    )
                    .read_only()
                    .explicit_notify()
                    .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            let obj = self.obj();
            match pspec.name() {
                "clock" => obj.clock().to_value(),
                "manager" => obj.manager().to_value(),
                "search-engine" => self.search_engine.borrow().to_value(),
                "settings" => obj.settings().to_value(),
                "time-format" => obj.time_format().to_value(),
                "timezone" => obj.timezone().to_value(),
                "weather-service" => obj.weather_service().to_value(),
                "week-start-day" => obj.week_start_day().to_value(),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            let _ = self.clock.set(GcalClock::new());
            let _ = self.settings.set(gio::Settings::new("io.github.kem_a.kiwicalendar"));
            let _ = self.weather_service.set(GcalWeatherService::new());
            self.time_format.set(GcalTimeFormat::Format24h);

            let timezone_monitor = GcalTimeZoneMonitor::new();
            let weak = obj.downgrade();
            timezone_monitor.connect_notify_local(Some("timezone"), move |_, _| {
                if let Some(context) = weak.upgrade() {
                    on_timezone_changed_cb(&context);
                }
            });
            let _ = self.timezone_monitor.set(timezone_monitor);

            // Time format
            let settings_portal = gio::DBusProxy::for_bus_sync(
                gio::BusType::Session,
                gio::DBusProxyFlags::NONE,
                None,
                "org.freedesktop.portal.Desktop",
                "/org/freedesktop/portal/desktop",
                "org.freedesktop.portal.Settings",
                gio::Cancellable::NONE,
            );

            match settings_portal {
                Ok(settings_portal) => {
                    let _ = self.settings_portal.set(settings_portal);
                }
                Err(error) => {
                    glib::g_error!(G_LOG_DOMAIN, "Failed to load portals: {}. Aborting...", error.message());
                }
            }

            let _ = self.manager.set(GcalManager::new());
        }
    }

    impl Drop for GcalContext {
        fn drop(&mut self) {
            if let Some(weather_service) = self.weather_service.get() {
                weather_service.stop();
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalContext(ObjectSubclass<imp::GcalContext>);
}

/*
 * Auxiliary methods
 */

fn weekday_from_value(value: i32) -> GDesktopWeekday {
    glib::EnumClass::new::<GDesktopWeekday>()
        .to_value(value)
        .and_then(|value| value.get().ok())
        .expect("a GDesktopWeekday value")
}

/// The weekday of a "week-start-day" nick; "default" is resolved to the locale's first weekday.
fn week_start_day_from_nick(weekday_nick: &str) -> GDesktopWeekday {
    // extract the day as enum value by name
    let weekday = glib::EnumClass::new::<GDesktopWeekday>()
        .to_value_by_nick(weekday_nick)
        .and_then(|value| value.get::<GDesktopWeekday>().ok())
        .expect("a GDesktopWeekday nick");

    // find the actual 'default' from locale
    if weekday == GDesktopWeekday::Default {
        return weekday_from_value(gcal_util_get_first_weekday_iso());
    }

    weekday
}

fn set_time_format_from_variant(context: &GcalContext, variant: &glib::Variant) {
    assert!(variant.is::<String>());

    let time_format = if variant.str() == Some("12h") {
        GcalTimeFormat::Format12h
    } else {
        GcalTimeFormat::Format24h
    };

    let imp = context.imp();

    if imp.time_format.get() == time_format {
        return;
    }

    imp.time_format.set(time_format);

    let enum_format = glib::EnumClass::new::<GcalTimeFormat>()
        .value(time_format as i32)
        .map(|value| value.name().to_owned())
        .unwrap_or_default();
    glib::g_debug!(G_LOG_DOMAIN, "Setting time format to {}", enum_format);

    context.notify("time-format");
}

fn set_week_start_day_from_variant(context: &GcalContext, variant: &glib::Variant) {
    assert!(variant.is::<String>());

    let weekday_nick = variant.str().unwrap_or_default();
    let weekday = week_start_day_from_nick(weekday_nick);

    let imp = context.imp();

    if imp.week_start_day.get() == weekday {
        return;
    }

    imp.week_start_day.set(weekday);
    glib::g_debug!(G_LOG_DOMAIN, "Setting week start day to {}", weekday_nick);

    context.notify("week-start-day");
}

fn read_variant_from_settings_portal(context: &GcalContext, namespace: &str, key: &str) -> Result<glib::Variant, glib::Error> {
    let settings_portal = context.imp().settings_portal.get().expect("settings portal");

    let ret = settings_portal.call_sync(
        "ReadOne",
        Some(&(namespace, key).to_variant()),
        gio::DBusCallFlags::NONE,
        i32::MAX,
        gio::Cancellable::NONE,
    )?;

    Ok(ret.child_value(0).as_variant().expect("a (v) reply"))
}

fn read_time_format(context: &GcalContext) -> bool {
    match read_variant_from_settings_portal(context, DESKTOP_SETTINGS_INTERFACE_NAMESPACE, CLOCK_FORMAT_KEY) {
        Ok(value) => {
            set_time_format_from_variant(context, &value);
            true
        }
        Err(error) => {
            glib::g_warning!(
                G_LOG_DOMAIN,
                "Failed to read the clock-format setting through the settings portal: {}",
                error.message()
            );
            false
        }
    }
}

fn read_week_start_day(context: &GcalContext) -> bool {
    match read_variant_from_settings_portal(context, DESKTOP_SETTINGS_CALENDAR_NAMESPACE, CALENDAR_WEEK_START_DAY_KEY) {
        Ok(value) => {
            set_week_start_day_from_variant(context, &value);
            true
        }
        Err(error) => {
            glib::g_warning!(
                G_LOG_DOMAIN,
                "Failed to read the week-start-day setting through the settings portal: {}",
                error.message()
            );
            false
        }
    }
}

/*
 * Callbacks
 */

fn on_portal_proxy_signal_cb(context: &GcalContext, signal_name: &str, parameters: &glib::Variant) {
    if signal_name != "SettingChanged" {
        return;
    }

    let Some((namespace, name, value)) = parameters.get::<(String, String, glib::Variant)>() else {
        return;
    };

    if namespace == DESKTOP_SETTINGS_INTERFACE_NAMESPACE && name == CLOCK_FORMAT_KEY {
        set_time_format_from_variant(context, &value);
    }

    if namespace == DESKTOP_SETTINGS_CALENDAR_NAMESPACE && name == CALENDAR_WEEK_START_DAY_KEY {
        set_week_start_day_from_variant(context, &value);
    }
}

fn on_timezone_changed_cb(context: &GcalContext) {
    context.notify("timezone");
}

impl GcalContext {
    /// Only one context must be available during the application lifetime.
    pub fn new() -> GcalContext {
        glib::Object::new()
    }

    pub fn clock(&self) -> GcalClock {
        self.imp().clock.get().expect("constructed").clone()
    }

    pub fn manager(&self) -> GcalManager {
        self.imp().manager.get().expect("constructed").clone()
    }

    /// Created by `startup()`; do not call before it.
    pub fn search_engine(&self) -> GcalSearchEngine {
        self.imp().search_engine.borrow().clone().expect("GcalContext::startup() not called")
    }

    pub fn settings(&self) -> gio::Settings {
        self.imp().settings.get().expect("constructed").clone()
    }

    pub fn time_format(&self) -> GcalTimeFormat {
        self.imp().time_format.get()
    }

    /// The "week-start-day" desktop setting, kept in sync through the settings portal; a
    /// `default` setting is resolved to the locale's first weekday. As in C, this is
    /// `Default` until `startup()` reads the setting, and stays so if the portal fails.
    pub fn week_start_day(&self) -> GDesktopWeekday {
        self.imp().week_start_day.get()
    }

    pub fn timezone(&self) -> glib::TimeZone {
        self.imp().timezone_monitor.get().expect("constructed").timezone()
    }

    pub fn weather_service(&self) -> GcalWeatherService {
        self.imp().weather_service.get().expect("constructed").clone()
    }

    pub fn startup(&self) {
        let time_format_available = read_time_format(self);
        let week_start_day_available = read_week_start_day(self);

        // NOTE: can't inline because of short-circuiting
        if time_format_available || week_start_day_available {
            let weak = self.downgrade();
            let settings_portal = self.imp().settings_portal.get().expect("settings portal");
            settings_portal.connect_local("g-signal", false, move |args| {
                let context = weak.upgrade()?;
                let signal_name = args[2].get::<String>().ok()?;
                let parameters = args[3].get::<glib::Variant>().ok()?;
                on_portal_proxy_signal_cb(&context, &signal_name, &parameters);
                None
            });
        }

        self.manager().startup();

        assert!(gio::Application::default().is_some());
        self.imp().search_engine.replace(Some(GcalSearchEngine::new()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn week_start_day_resolves_default() {
        crate::testing::init();

        let locale_first_weekday = weekday_from_value(gcal_util_get_first_weekday_iso());

        assert_ne!(locale_first_weekday, GDesktopWeekday::Default);
        assert_eq!(week_start_day_from_nick("default"), locale_first_weekday);
        assert_eq!(week_start_day_from_nick("monday"), GDesktopWeekday::Monday);
        assert_eq!(week_start_day_from_nick("sunday"), GDesktopWeekday::Sunday);
    }
}
