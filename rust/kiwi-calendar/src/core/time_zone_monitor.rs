// gcal-time-zone-monitor.c
//
// Copyright 2019-2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use gio::prelude::*;
use glib::subclass::prelude::*;
use std::cell::RefCell;

const G_LOG_DOMAIN: &str = "GcalTimeZoneMonitor";

mod imp {
    use super::*;

    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::GcalTimeZoneMonitor)]
    pub struct GcalTimeZoneMonitor {
        /// System timezone
        #[property(name = "timezone", get = Self::timezone, type = glib::TimeZone, explicit_notify)]
        pub(super) timezone: RefCell<Option<glib::TimeZone>>,

        pub(super) timedate1_proxy: RefCell<Option<gio::DBusProxy>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalTimeZoneMonitor {
        const NAME: &'static str = "GcalTimeZoneMonitor";
        type Type = super::GcalTimeZoneMonitor;
        type ParentType = glib::Object;
    }

    #[glib::derived_properties]
    impl ObjectImpl for GcalTimeZoneMonitor {
        fn constructed(&self) {
            self.parent_constructed();

            self.timezone.replace(Some(glib::TimeZone::local()));

            let Ok(connection) = gio::bus_get_sync(gio::BusType::System, gio::Cancellable::NONE) else {
                return;
            };

            let Ok(proxy) = gio::DBusProxy::new_sync(
                &connection,
                gio::DBusProxyFlags::GET_INVALIDATED_PROPERTIES,
                None,
                Some("org.freedesktop.timedate1"),
                "/org/freedesktop/timedate1",
                "org.freedesktop.timedate1",
                gio::Cancellable::NONE,
            ) else {
                return;
            };

            glib::g_debug!(G_LOG_DOMAIN, "Created Time Zone monitor");

            let weak = self.obj().downgrade();
            proxy.connect_local("g-properties-changed", false, move |args| {
                let monitor = weak.upgrade()?;
                let proxy = args[0].get::<gio::DBusProxy>().ok()?;
                on_timedate1_proxy_properties_changed_cb(&monitor, &proxy);
                None
            });

            self.timedate1_proxy.replace(Some(proxy.clone()));

            on_timedate1_proxy_properties_changed_cb(&self.obj(), &proxy);
        }
    }

    impl GcalTimeZoneMonitor {
        fn timezone(&self) -> glib::TimeZone {
            self.timezone.borrow().clone().unwrap_or_else(glib::TimeZone::local)
        }
    }
}

glib::wrapper! {
    pub struct GcalTimeZoneMonitor(ObjectSubclass<imp::GcalTimeZoneMonitor>);
}

/*
 * Callbacks
 */

fn on_timedate1_proxy_properties_changed_cb(monitor: &GcalTimeZoneMonitor, proxy: &gio::DBusProxy) {
    let timezone_variant = proxy.cached_property("Timezone");

    // NULL timezone_variant means NULL timezone_identifier, which falls back
    // to regularly checking /etc/localtime
    let timezone_identifier = timezone_variant.as_ref().and_then(|v| v.str());

    // g_time_zone_new_identifier() only fails on an invalid identifier; keep a valid zone then.
    let timezone = glib::TimeZone::from_identifier(timezone_identifier).unwrap_or_else(glib::TimeZone::local);

    glib::g_debug!(G_LOG_DOMAIN, "System timezone is {}", timezone.identifier());

    monitor.imp().timezone.replace(Some(timezone));

    monitor.notify_timezone();
}

impl GcalTimeZoneMonitor {
    pub fn new() -> GcalTimeZoneMonitor {
        glib::Object::new()
    }
}

impl Default for GcalTimeZoneMonitor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_zone_monitor_new() {
        crate::testing::init();

        let monitor = GcalTimeZoneMonitor::new();
        let timezone = monitor.timezone();

        assert!(!timezone.identifier().is_empty());
        assert_eq!(monitor.property::<glib::TimeZone>("timezone").identifier(), timezone.identifier());
    }
}
