// gcal-weather-service.c
//
// Copyright (C) 2017 - Florian Brosch <flo.brosch@gmail.com>
//
// This program is free software; you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation; either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program. If not, see <http://www.gnu.org/licenses/>.

//! This service listens to location and weather changes and reports them.
//!
//!  * Create a new instance with `GcalWeatherService::new()`.
//!  * Connect to ::weather-changed to catch weather information.
//!  * Use `start()` to start the service.
//!  * Use `stop()` when you are done.
//!
//! Make sure to stop this service before destroying it.

use eds::prelude::*;
use gio::prelude::*;
use glib::subclass::Signal;
use glib::subclass::prelude::*;
use glib::translate::*;
use std::cell::{Cell, RefCell};
use std::sync::OnceLock;
use std::time::Duration;

use crate::config::{APPLICATION_ID, PACKAGE_URL};
use crate::weather::weather_info::GcalWeatherInfo;

const G_LOG_DOMAIN: &str = "GcalWeatherService";

const GCAL_WEATHER_CHECK_INTERVAL_RENEW_DEFAULT: u32 = 3 * 60 * 60; // seconds
const GCAL_WEATHER_CHECK_INTERVAL_NEW_DEFAULT: u32 = 5 * 60; // seconds
const GCAL_WEATHER_VALID_TIMESPAN_DEFAULT: i64 = 24 * 60 * 60; // seconds
const GCAL_WEATHER_FORECAST_MAX_DAYS_DEFAULT: u32 = 5;

const DAY_SECONDS: i64 = 24 * 60 * 60;

/// Internal structure used to manage known weather icons.
struct GcalWeatherIconInfo {
    name: &'static str,
    night_support: bool,
}

/// `g_cancellable_reset()`, not bound by gio-rs.
fn cancellable_reset(cancellable: &gio::Cancellable) {
    unsafe { gio::ffi::g_cancellable_reset(cancellable.to_glib_none().0) }
}

/// `gweather_info_get_icon_name()`, which the C code treats as nullable.
fn gweather_icon_name(info: &gweather::Info) -> Option<glib::GString> {
    unsafe { from_glib_none(gweather::ffi::gweather_info_get_icon_name(info.to_glib_none().0)) }
}

/// `gweather_info_get_attribution()`, nullable for the C caller.
fn gweather_attribution(info: &gweather::Info) -> Option<glib::GString> {
    unsafe { from_glib_none(gweather::ffi::gweather_info_get_attribution(info.to_glib_none().0)) }
}

/// `gweather_info_get_location_name()`, NULL without a location name.
fn gweather_location_name(info: &gweather::Info) -> Option<glib::GString> {
    unsafe { from_glib_full(gweather::ffi::gweather_info_get_location_name(info.to_glib_none().0)) }
}

mod imp {
    use super::*;

    pub struct GcalWeatherService {
        pub(super) timezone: RefCell<Option<glib::TimeZone>>,

        pub(super) use_counter: Cell<u32>,

        // timer:
        pub(super) check_interval_new: Cell<u32>,
        pub(super) check_interval_renew: Cell<u32>,
        /// Seconds between two checks, one of the intervals above.
        pub(super) check_interval: Cell<u32>,
        /// The next check and the next midnight; `None` while the timers are stopped.
        pub(super) check_timeout: RefCell<Option<glib::SourceId>>,
        pub(super) midnight_timeout: RefCell<Option<glib::SourceId>>,

        // network monitoring
        pub(super) network_changed_sid: RefCell<Option<glib::SignalHandlerId>>,

        // locations:
        pub(super) location: RefCell<Option<gweather::Location>>,
        pub(super) location_service: RefCell<Option<eds::GClueSimple>>,
        pub(super) location_cancellable: gio::Cancellable,
        pub(super) location_service_running: Cell<bool>,

        // weather:
        pub(super) weather_infos: RefCell<Option<Vec<GcalWeatherInfo>>>,
        pub(super) weather_infos_upated: Cell<Option<i64>>,
        pub(super) valid_timespan: Cell<i64>,
        pub(super) gweather_info: RefCell<Option<gweather::Info>>,
        pub(super) gweather_info_updated_sid: RefCell<Option<glib::SignalHandlerId>>,
        pub(super) max_days: Cell<u32>,
        pub(super) weather_service_active: Cell<bool>,
        pub(super) weather_service_running: Cell<bool>,
        pub(super) weather_is_stale: Cell<bool>,
    }

    impl Default for GcalWeatherService {
        fn default() -> Self {
            Self {
                timezone: RefCell::new(None),
                use_counter: Cell::new(0),
                check_interval_new: Cell::new(GCAL_WEATHER_CHECK_INTERVAL_NEW_DEFAULT),
                check_interval_renew: Cell::new(GCAL_WEATHER_CHECK_INTERVAL_RENEW_DEFAULT),
                check_interval: Cell::new(GCAL_WEATHER_CHECK_INTERVAL_NEW_DEFAULT),
                check_timeout: RefCell::new(None),
                midnight_timeout: RefCell::new(None),
                network_changed_sid: RefCell::new(None),
                location: RefCell::new(None),
                location_service: RefCell::new(None),
                location_cancellable: gio::Cancellable::new(),
                location_service_running: Cell::new(false),
                weather_infos: RefCell::new(None),
                weather_infos_upated: Cell::new(None),
                valid_timespan: Cell::new(GCAL_WEATHER_VALID_TIMESPAN_DEFAULT),
                gweather_info: RefCell::new(None),
                gweather_info_updated_sid: RefCell::new(None),
                max_days: Cell::new(GCAL_WEATHER_FORECAST_MAX_DAYS_DEFAULT),
                weather_service_active: Cell::new(false),
                weather_service_running: Cell::new(false),
                weather_is_stale: Cell::new(false),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalWeatherService {
        const NAME: &'static str = "GcalWeatherService";
        type Type = super::GcalWeatherService;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalWeatherService {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            // Triggered on weather changes. Call weather_infos() to retrieve predictions.
            SIGNALS.get_or_init(|| vec![Signal::builder("weather-changed").run_last().build()])
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            let weak = obj.downgrade();
            let sid = gio::NetworkMonitor::default().connect_network_changed(move |monitor, available| {
                if let Some(obj) = weak.upgrade() {
                    on_network_changed_cb(&obj, monitor, available);
                }
            });
            self.network_changed_sid.replace(Some(sid));
        }

        fn dispose(&self) {
            stop_timer(&self.obj());

            self.location_cancellable.cancel();

            self.weather_infos.replace(None);

            if let Some(info) = self.gweather_info.take()
                && let Some(sid) = self.gweather_info_updated_sid.take()
            {
                info.disconnect(sid);
            }
            self.location_service.replace(None);

            if let Some(sid) = self.network_changed_sid.take() {
                gio::NetworkMonitor::default().disconnect(sid);
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalWeatherService(ObjectSubclass<imp::GcalWeatherService>);
}

/*
 * Auxiliary methods
 */

fn get_normalized_icon_name_len(s: &str) -> usize {
    let s = s.strip_suffix("-symbolic").unwrap_or(s);
    let s = s.strip_suffix("-night").unwrap_or(s);
    s.len()
}

fn get_normalized_icon_name(wi: &gweather::Info, is_night_icon: bool) -> Option<String> {
    let s = gweather_icon_name(wi)?;

    let normalized_size = get_normalized_icon_name_len(&s);

    let mut buffer = String::from(&s[..normalized_size]);

    if is_night_icon {
        buffer.push_str("-night");
    }

    buffer.push_str("-symbolic");

    Some(buffer)
}

fn has_valid_weather_infos(service: &GcalWeatherService) -> bool {
    let imp = service.imp();

    imp.gweather_info.borrow().is_some()
        && imp.weather_infos_upated.get().is_some_and(|updated| {
            (glib::monotonic_time() - updated) / 1_000_000 <= imp.valid_timespan.get()
        })
}

fn update_timeout_interval(service: &GcalWeatherService) {
    let imp = service.imp();

    let interval = if has_valid_weather_infos(service) {
        imp.check_interval_renew.get()
    } else {
        imp.check_interval_new.get()
    };

    imp.check_interval.set(interval);
}

/// The service's time zone, or the local one.
fn time_zone_or_local(service: &GcalWeatherService) -> glib::TimeZone {
    service.imp().timezone.borrow().clone().unwrap_or_else(glib::TimeZone::local)
}

/// Runs `callback` once in `seconds`, instead of what `timeout` was waiting for.
fn schedule(
    service: &GcalWeatherService,
    timeout: fn(&imp::GcalWeatherService) -> &RefCell<Option<glib::SourceId>>,
    seconds: u64,
    callback: fn(&GcalWeatherService),
) {
    let weak = service.downgrade();
    let source = glib::timeout_add_local_once(Duration::from_secs(seconds), move || {
        if let Some(service) = weak.upgrade() {
            // This source is finished, do not remove it again
            timeout(service.imp()).take();
            callback(&service);
        }
    });

    if let Some(old) = timeout(service.imp()).replace(Some(source)) {
        old.remove();
    }
}

fn schedule_check(service: &GcalWeatherService) {
    let interval = service.imp().check_interval.get();
    schedule(service, |imp| &imp.check_timeout, interval.into(), on_check_timeout);
}

fn schedule_midnight(service: &GcalWeatherService) {
    let zone = time_zone_or_local(service);
    let now = glib::DateTime::now(&zone).expect("current time");
    let tom = now.add_days(1).expect("tomorrow");
    let mid = glib::DateTime::new(&zone, tom.year(), tom.month(), tom.day_of_month(), 0, 0, 0.0).expect("midnight");

    let seconds = (mid.to_unix() - now.to_unix()).max(1) as u64;
    schedule(service, |imp| &imp.midnight_timeout, seconds, on_midnight_timeout);
}

fn start_timer(service: &GcalWeatherService) {
    if gio::NetworkMonitor::default().is_network_available() {
        update_timeout_interval(service);
        schedule_check(service);
        schedule_midnight(service);
    }
}

fn stop_timer(service: &GcalWeatherService) {
    let imp = service.imp();

    for timeout in [&imp.check_timeout, &imp.midnight_timeout] {
        if let Some(source) = timeout.take() {
            source.remove();
        }
    }
}

/// Returns the sort key (`None` when unknown) and whether the icon has a night variant.
fn get_icon_name_sortkey(icon_name: &str) -> (Option<usize>, bool) {
    const ICONS: [GcalWeatherIconInfo; 9] = [
        GcalWeatherIconInfo { name: "weather-clear", night_support: true },
        GcalWeatherIconInfo { name: "weather-few-clouds", night_support: true },
        GcalWeatherIconInfo { name: "weather-overcast", night_support: false },
        GcalWeatherIconInfo { name: "weather-fog", night_support: false },
        GcalWeatherIconInfo { name: "weather-showers-scattered", night_support: false },
        GcalWeatherIconInfo { name: "weather-showers", night_support: false },
        GcalWeatherIconInfo { name: "weather-snow", night_support: false },
        GcalWeatherIconInfo { name: "weather-storm", night_support: false },
        GcalWeatherIconInfo { name: "weather-severe-alert", night_support: false },
    ];

    let normalized_name = &icon_name[..get_normalized_icon_name_len(icon_name)];

    if let Some(i) = ICONS.iter().position(|icon| icon.name == normalized_name) {
        return (Some(i), ICONS[i].night_support);
    }

    glib::g_warning!(G_LOG_DOMAIN, "Unknown weather icon '{}'", icon_name);

    (None, false)
}

/// The start of today as a date and unix time, and the exact unix time now.
fn get_time_day_start(service: &GcalWeatherService) -> (glib::Date, i64, i64) {
    let zone = time_zone_or_local(service);

    let now = glib::DateTime::now(&zone).expect("current time");
    let day = glib::DateTime::new(&zone, now.year(), now.month(), now.day_of_month(), 0, 0, 0.0).expect("start of day");

    let date = glib::Date::from_dmy(
        day.day_of_month() as u8,
        unsafe { glib::DateMonth::from_glib(day.month()) },
        day.year() as u16,
    )
    .expect("valid date");

    (date, day.to_unix(), now.to_unix())
}

fn get_gweather_temperature(gwi: &gweather::Info) -> Option<f64> {
    // TODO: Extract temperatures in Celsius and catch implausible cases
    gwi.value_temp(gweather::TemperatureUnit::Default)
}

/// Returns the icon name and temperature of a day, `None` for an empty list.
fn compute_weather_info_data(samples: &[gweather::Info], is_today: bool) -> Option<(String, glib::GString)> {
    let mut phenomenon_gwi: Option<&gweather::Info> = None;
    let mut temp_gwi: Option<&gweather::Info> = None;
    let mut phenomenon_supports_night_icon = false;
    let mut has_daytime = false;
    let mut temp_val = f64::NAN;
    let mut phenomenon_val = None;

    // Note: I checked three different gweather consumers
    //   and they all pick different values. So here is my
    //   take: I pick up the worst weather for icons and
    //   the highest temperature. I basically want to know
    //   whether I need my umbrella for my appointment.
    //   Not sure about the right temperature. It is probably
    //   better to pick-up the median of all predictions
    //   during daytime.

    for gwi in samples {
        let mut phenomenon = None;
        let mut supports_night_icon = false;

        if let Some(icon_name) = gweather_icon_name(gwi) {
            (phenomenon, supports_night_icon) = get_icon_name_sortkey(&icon_name);
        }

        let temp = get_gweather_temperature(gwi);

        // None, an unknown icon, is the lowest
        if phenomenon > phenomenon_val {
            phenomenon_supports_night_icon = supports_night_icon;
            phenomenon_val = phenomenon;
            phenomenon_gwi = Some(gwi);
        }

        if let Some(temp) = temp
            && (temp_gwi.is_none() || temp > temp_val)
        {
            temp_val = temp;
            temp_gwi = Some(gwi);
        }

        if gwi.is_daytime() {
            has_daytime = true;
        }
    }

    // None: empty list
    let (phenomenon_gwi, temp_gwi) = (phenomenon_gwi?, temp_gwi?);

    let icon_name = get_normalized_icon_name(phenomenon_gwi, is_today && !has_daytime && phenomenon_supports_night_icon)?;
    let temperature = temp_gwi.temp_summary();

    Some((icon_name, temperature))
}

fn preprocess_gweather_reports(service: &GcalWeatherService, samples: &[gweather::Info]) -> Option<Vec<GcalWeatherInfo>> {
    // This function basically separates samples by date and calls compute_weather_info_data
    // for every bucket to build weather infos. Each bucket represents a single day.
    //
    // All gweather consumers I reviewed presume sorted samples. However, there is no documented
    // order. Lets assume the worst.

    let max_days = service.imp().max_days.get() as usize;

    if max_days == 0 {
        return None;
    }

    let (mut cur_gdate, today_unix, unix_now) = get_time_day_start(service);

    let mut result = Vec::with_capacity(max_days);
    let mut days: Vec<Vec<gweather::Info>> = vec![Vec::new(); max_days];
    let mut first_tomorrow: Option<gweather::Info> = None;
    let mut first_tomorrow_dtime: i64 = -1;

    // Split samples to max_days buckets:
    for gwi in samples {
        let Some(gwi_dtime) = gwi.value_update() else {
            continue;
        };
        let gwi_dtime = gwi_dtime as i64;

        if gwi_dtime >= 0 && gwi_dtime >= today_unix {
            let bucket = ((gwi_dtime - today_unix) / DAY_SECONDS) as usize;
            if bucket < max_days {
                days[bucket].insert(0, gwi.clone());
            }

            if bucket == 1 && (first_tomorrow.is_none() || first_tomorrow_dtime > gwi_dtime) {
                first_tomorrow_dtime = gwi_dtime;
                first_tomorrow = Some(gwi.clone());
            }
        } else {
            glib::g_debug!(G_LOG_DOMAIN, "Encountered historic weather information");
        }
    }

    if days[0].is_empty()
        && let Some(first_tomorrow) = first_tomorrow
    {
        // There is no data point left for today. Lets borrow one.
        let secs_left_today = DAY_SECONDS - (unix_now - today_unix);
        let secs_between = first_tomorrow_dtime - unix_now;

        if secs_left_today < 90 * 60 && secs_between <= 180 * 60 {
            days[0].insert(0, first_tomorrow);
        }
    }

    // Produce GcalWeatherInfo for each bucket:
    for (i, day) in days.iter().enumerate() {
        if let Some((icon_name, temperature)) = compute_weather_info_data(day, i == 0) {
            result.push(GcalWeatherInfo { date: cur_gdate.clone(), icon_name, temperature: temperature.into() });
        }

        let _ = cur_gdate.add_days(1);
    }

    Some(result)
}

fn update_weather(service: &GcalWeatherService, info: Option<&gweather::Info>, reuse_old_on_error: bool) {
    let imp = service.imp();
    let mut gwforecast: Vec<gweather::Info> = Vec::new();

    // Compute a list of newly received weather infos.
    match info {
        None => glib::g_debug!(G_LOG_DOMAIN, "Could not retrieve valid weather"),
        Some(info) if info.is_valid() => {
            glib::g_debug!(G_LOG_DOMAIN, "Received valid weather information");
            gwforecast = info.forecast_list();
        }
        Some(info) => {
            let location_name = gweather_location_name(info);
            glib::g_debug!(
                G_LOG_DOMAIN,
                "Could not retrieve valid weather for location '{}'",
                location_name.as_deref().unwrap_or("(null)")
            );
        }
    }

    if gwforecast.is_empty() && imp.weather_infos_upated.get().is_some() {
        if !reuse_old_on_error || !has_valid_weather_infos(service) {
            imp.weather_infos.replace(None);
            imp.weather_infos_upated.set(None);

            service.emit_by_name::<()>("weather-changed", &[]);
        }
    } else if !gwforecast.is_empty() {
        let weather_infos = preprocess_gweather_reports(service, &gwforecast);
        imp.weather_infos.replace(weather_infos);
        imp.weather_infos_upated.set(Some(glib::monotonic_time()));

        service.emit_by_name::<()>("weather-changed", &[]);
    }
}

fn update_location(service: &GcalWeatherService, location: Option<&gweather::Location>) {
    let imp = service.imp();

    stop_timer(service);

    if let Some(info) = imp.gweather_info.take()
        && let Some(sid) = imp.gweather_info_updated_sid.take()
    {
        info.disconnect(sid);
    }

    match location {
        None => {
            glib::g_debug!(G_LOG_DOMAIN, "Could not retrieve current location");
            update_weather(service, None, false);
        }
        Some(location) => {
            glib::g_debug!(
                G_LOG_DOMAIN,
                "Got new weather service location: '{}'",
                location.name().as_deref().unwrap_or("(null)")
            );

            let info = gweather::Info::new(Some(location));
            info.set_contact_info(PACKAGE_URL);

            info.set_enabled_providers(gweather::Provider::METAR | gweather::Provider::MET_NO | gweather::Provider::OWM);

            let weak = service.downgrade();
            let sid = info.connect_updated(move |info| {
                if let Some(service) = weak.upgrade() {
                    on_gweather_update_cb(&service, info);
                }
            });
            imp.gweather_info.replace(Some(info.clone()));
            imp.gweather_info_updated_sid.replace(Some(sid));

            // gweather_info_update might or might not trigger a
            // GWeatherInfo::update() signal. Therefore, we have to
            // remove weather information before querying new one.
            // This might result in icon flickering on screen.
            // We probably want to introduce a "unknown" or "loading"
            // state in gweather-info to soften the effect.
            update_weather(service, None, false);
            info.update();

            start_timer(service);
        }
    }
}

fn update_gclue_location(service: &GcalWeatherService, location: Option<&eds::GClueLocation>) {
    let wlocation = location.and_then(|location| {
        let latitude = location.get_latitude();
        let longitude = location.get_longitude();

        // nearest-city works more closely to gnome weather.
        let wworld = gweather::Location::world()?;
        Some(wworld.find_nearest_city(latitude, longitude))
    });

    update_location(service, wlocation.as_ref());
}

fn start_or_stop_weather_service(service: &GcalWeatherService) {
    let imp = service.imp();

    if imp.use_counter.get() > 0 && imp.weather_service_active.get() {
        service.start();
    } else {
        service.stop();
    }
}

/*
 * Callbacks
 */

fn on_network_changed_cb(service: &GcalWeatherService, _monitor: &gio::NetworkMonitor, available: bool) {
    let is_running = service.imp().check_timeout.borrow().is_some();

    if available && !is_running {
        let gweather_info = service.imp().gweather_info.borrow().clone();
        if let Some(info) = gweather_info {
            info.update();
        }

        start_timer(service);
    } else if !available && is_running {
        stop_timer(service);
    }
}

fn on_gclue_simple_creation_cb(service: &GcalWeatherService, result: Result<eds::GClueSimple, glib::Error>) {
    let imp = service.imp();

    let simple = match result {
        Ok(simple) => simple,
        Err(error) => {
            imp.location_service.replace(None);

            let access_denied = gio::DBusError::is_remote_error(&error)
                && gio::DBusError::remote_error(&error).as_deref() == Some("org.freedesktop.DBus.Error.AccessDenied");

            if !error.matches(gio::IOErrorEnum::Cancelled) && !access_denied {
                glib::g_warning!(G_LOG_DOMAIN, "Could not create GCLueSimple: {}", error.message());
            }

            return;
        }
    };

    imp.location_service.replace(Some(simple.clone()));

    let location = simple.get_location();
    let client = simple.get_client();

    if let Some(location) = location {
        update_gclue_location(service, Some(&location));
    }

    // "location" is a GClueSimple property; GClueLocation has none
    let weak = service.downgrade();
    simple.connect_notify_local(Some("location"), move |simple, _| {
        if let Some(service) = weak.upgrade() {
            on_gclue_location_changed_cb(&service, simple);
        }
    });

    if let Some(client) = client {
        let weak = service.downgrade();
        client.connect_notify_local(Some("active"), move |_, _| {
            if let Some(service) = weak.upgrade() {
                on_gclue_client_activity_changed_cb(&service);
            }
        });
    }
}

fn on_gclue_location_changed_cb(service: &GcalWeatherService, simple: &eds::GClueSimple) {
    // Not from a location service that stop() already let go
    if service.imp().location_service.borrow().as_ref() != Some(simple) {
        return;
    }

    update_gclue_location(service, simple.get_location().as_ref());
}

fn on_gclue_client_activity_changed_cb(service: &GcalWeatherService) {
    // Notify listeners about unknown locations:
    update_location(service, None);
}

fn on_gclue_client_stopped_cb(result: Result<(), glib::Error>, simple: eds::GClueSimple) {
    if let Err(error) = result {
        glib::g_warning!(G_LOG_DOMAIN, "Could not stop location service: {}", error.message());
    }

    drop(simple);
}

fn on_gweather_update_cb(service: &GcalWeatherService, info: &gweather::Info) {
    update_weather(service, Some(info), true);
}

fn on_check_timeout(service: &GcalWeatherService) {
    let gweather_info = service.imp().gweather_info.borrow().clone();
    if let Some(info) = gweather_info {
        info.update();
    }

    schedule_check(service);
}

fn on_midnight_timeout(service: &GcalWeatherService) {
    let gweather_info = service.imp().gweather_info.borrow().clone();
    if let Some(info) = gweather_info {
        info.update();
    }

    schedule_check(service);
    schedule_midnight(service);
}

impl GcalWeatherService {
    /// Creates a new #GcalWeatherService. This service listens
    /// to location and weather changes and reports them.
    pub fn new() -> GcalWeatherService {
        glib::Object::new()
    }

    /// Getter for #GcalWeatherService:location.
    pub fn location(&self) -> Option<gweather::Location> {
        self.imp().location.borrow().clone()
    }

    /// Setter for #GcalWeatherInfos:location.
    pub fn set_location(&self, value: Option<&gweather::Location>) {
        if self.imp().location.borrow().as_ref() == value {
            return;
        }

        self.imp().location.replace(value.cloned());

        self.start();
    }

    /// Getter for #GcalWeatherService:time-zone.
    pub fn time_zone(&self) -> Option<glib::TimeZone> {
        self.imp().timezone.borrow().clone()
    }

    /// Setter for #GcalWeatherInfos:time-zone.
    pub fn set_time_zone(&self, value: Option<&glib::TimeZone>) {
        let imp = self.imp();

        if imp.timezone.borrow().as_ref().map(|z| z.as_ptr()) == value.map(|z| z.as_ptr()) {
            return;
        }

        imp.timezone.replace(value.cloned());

        // make sure we provide correct weather infos
        let gweather_info = imp.gweather_info.borrow().clone();
        if let Some(info) = gweather_info {
            info.update();
        }

        // make sure midnight is timed correctly:
        if imp.midnight_timeout.borrow().is_some() {
            schedule_midnight(self);
        }
    }

    /// Retrieves the available weather information for `date`.
    pub fn weather_info_for_date(&self, date: &glib::Date) -> Option<GcalWeatherInfo> {
        let weather_infos = self.imp().weather_infos.borrow();

        weather_infos.as_ref()?.iter().find(|info| info.date == *date).cloned()
    }

    /// Known weather reports.
    pub fn weather_infos(&self) -> Vec<GcalWeatherInfo> {
        self.imp().weather_infos.borrow().clone().unwrap_or_default()
    }

    /// Returns weather service attribution.
    pub fn attribution(&self) -> Option<glib::GString> {
        self.imp().gweather_info.borrow().as_ref().and_then(gweather_attribution)
    }

    /// Tries to update weather reports.
    pub fn update(&self) {
        let imp = self.imp();

        if !imp.weather_service_running.get() {
            imp.weather_is_stale.set(true);
            return;
        } else {
            imp.weather_is_stale.set(false);
        }

        let gweather_info = imp.gweather_info.borrow().clone();
        if let Some(info) = gweather_info {
            info.update();
            update_timeout_interval(self);

            if imp.check_timeout.borrow().is_some() {
                schedule_check(self);
            }
        }
    }

    /// Activates weather service if needed.
    /// Use ::weather-changed to catch responses.
    pub fn activate(&self) {
        self.imp().weather_service_active.set(true);

        start_or_stop_weather_service(self);
    }

    /// Stops the service.
    pub fn deactivate(&self) {
        self.imp().weather_service_active.set(false);

        start_or_stop_weather_service(self);
    }

    /// Starts to monitor location and weather changes.
    /// Use ::weather-changed to catch responses.
    pub fn start(&self) {
        let imp = self.imp();

        if imp.location_service_running.get() && imp.weather_service_running.get() {
            return;
        }

        glib::g_debug!(G_LOG_DOMAIN, "Starting weather service");

        imp.weather_service_running.set(true);

        let location = imp.location.borrow().clone();
        match location {
            None => {
                // Start location and weather service:
                imp.location_service_running.set(true);

                imp.location_cancellable.cancel();
                cancellable_reset(&imp.location_cancellable);

                let weak = self.downgrade();
                eds::GClueSimple::new(
                    APPLICATION_ID,
                    eds::ffi::GCLUE_ACCURACY_LEVEL_CITY,
                    Some(&imp.location_cancellable),
                    move |result| {
                        if let Some(service) = weak.upgrade() {
                            on_gclue_simple_creation_cb(&service, result);
                        }
                    },
                );
            }
            Some(location) => {
                imp.location_service_running.set(false);

                // TODO: stop running location service

                // _update_location starts timer if necessary
                update_location(self, Some(&location));
            }
        }

        if imp.weather_is_stale.get() {
            self.update();
        }
    }

    /// Stops the service. Returns gracefully if service is not running.
    pub fn stop(&self) {
        let imp = self.imp();

        if !imp.location_service_running.get() && !imp.weather_service_running.get() {
            return;
        }

        glib::g_debug!(G_LOG_DOMAIN, "Stopping weather service");

        imp.location_service_running.set(false);
        imp.weather_service_running.set(false);

        // Notify all listeners about unknown location
        update_location(self, None);

        let location_service = imp.location_service.take();
        match location_service {
            None => {
                // location service is under construction. Cancel creation.
                imp.location_cancellable.cancel();
            }
            Some(simple) => {
                if let Some(client) = simple.get_client() {
                    let simple = simple.clone();
                    client.call_stop(Some(&imp.location_cancellable), move |result| {
                        on_gclue_client_stopped_cb(result, simple);
                    });
                }
            }
        }
    }

    /// Mark the service as in use by increasing its use counter.
    pub fn hold(&self) {
        let imp = self.imp();

        imp.use_counter.set(imp.use_counter.get() + 1);

        start_or_stop_weather_service(self);
    }

    /// Mark the use the of service to be over by decreasing its use counter.
    /// A call to this function is expected to be paired with a previous
    /// call to `hold()`.
    pub fn release(&self) {
        let imp = self.imp();

        if imp.use_counter.get() == 0 {
            glib::g_critical!(G_LOG_DOMAIN, "GcalWeatherService released more often than held");
            return;
        }

        imp.use_counter.set(imp.use_counter.get() - 1);

        start_or_stop_weather_service(self);
    }

    pub fn connect_weather_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("weather-changed", false, move |args| {
            f(&args[0].get::<GcalWeatherService>().unwrap());
            None
        })
    }
}

impl Default for GcalWeatherService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fog(date: &glib::Date) -> Vec<GcalWeatherInfo> {
        vec![GcalWeatherInfo {
            date: date.clone(),
            icon_name: "weather-fog-symbolic".into(),
            temperature: "3 °C".into(),
        }]
    }

    #[test]
    fn weather_service_timers() {
        crate::testing::init();

        let service = GcalWeatherService::new();
        let imp = service.imp();
        assert!(imp.check_timeout.borrow().is_none());

        // A stopped timer is not started by a new time zone.
        service.set_time_zone(Some(&glib::TimeZone::utc()));
        assert!(imp.midnight_timeout.borrow().is_none());

        // Each check schedules the next one, and stop_timer() ends that.
        imp.check_interval.set(0);
        schedule_check(&service);
        schedule_midnight(&service);
        let context = glib::MainContext::default();
        for _ in 0..3 {
            assert!(imp.check_timeout.borrow().is_some());
            context.iteration(true);
        }
        assert!(imp.midnight_timeout.borrow().is_some());

        stop_timer(&service);
        assert!(imp.check_timeout.borrow().is_none() && imp.midnight_timeout.borrow().is_none());

        // A running timer goes away with the service.
        schedule_check(&service);
        let weak = service.downgrade();
        drop(service);
        assert!(weak.upgrade().is_none());
        while context.iteration(false) {}
    }

    #[test]
    fn weather_service_new() {
        crate::testing::init();

        let service = GcalWeatherService::new();

        assert!(service.weather_infos().is_empty());
        assert!(service.attribution().is_none());
        assert!(service.location().is_none());
        assert!(service.time_zone().is_none());

        // Not running: update only marks the weather as stale.
        service.update();
        assert!(service.imp().weather_is_stale.get());

        // stop() without start() returns gracefully.
        service.stop();

        // The stub setter signatures; both return early on a fresh service.
        service.set_time_zone(None);
        service.set_location(None);

        // Property round-trip; with no weather info this only reschedules midnight.
        service.set_time_zone(Some(&glib::TimeZone::utc()));
        assert_eq!(service.time_zone().unwrap().identifier(), "UTC");
        service.set_time_zone(None);
        assert!(service.time_zone().is_none());
        assert!(service.location().is_none());
    }

    #[test]
    fn weather_service_weather_changed_on_missing_location() {
        crate::testing::init();

        let service = GcalWeatherService::new();
        let date = glib::Date::from_dmy(19, glib::DateMonth::December, 2026).unwrap();
        service.imp().weather_infos.replace(Some(fog(&date)));
        service.imp().weather_infos_upated.set(Some(glib::monotonic_time()));

        assert_eq!(service.weather_info_for_date(&date).unwrap().icon_name, "weather-fog-symbolic");

        let changed = std::rc::Rc::new(Cell::new(0));
        let counter = changed.clone();
        service.connect_weather_changed(move |service| {
            assert!(service.weather_infos().is_empty());
            counter.set(counter.get() + 1);
        });

        update_location(&service, None);
        assert_eq!(changed.get(), 1);
        assert!(service.weather_info_for_date(&date).is_none());
    }

    #[test]
    fn weather_service_follows_gclue_simple_location() {
        crate::testing::init();

        let service = GcalWeatherService::new();
        let date = glib::Date::from_dmy(19, glib::DateMonth::December, 2026).unwrap();
        let set_weather = || {
            service.imp().weather_infos.replace(Some(fog(&date)));
            service.imp().weather_infos_upated.set(Some(glib::monotonic_time()));
        };

        let changed = std::rc::Rc::new(Cell::new(0));
        let counter = changed.clone();
        service.connect_weather_changed(move |_| counter.set(counter.get() + 1));

        // Never initialized, so no D-Bus and no location. glib::Object::new() refuses AsyncInitable types.
        let simple: eds::GClueSimple = unsafe {
            from_glib_full(glib::gobject_ffi::g_object_new_with_properties(
                eds::GClueSimple::static_type().into_glib(),
                0,
                std::ptr::null_mut(),
                std::ptr::null(),
            ) as *mut eds::ffi::GClueSimple)
        };
        on_gclue_simple_creation_cb(&service, Ok(simple.clone()));

        set_weather();
        simple.notify("location");
        assert_eq!(changed.get(), 1);

        // Ignored once the service no longer owns the location service
        service.imp().location_service.replace(None);
        set_weather();
        simple.notify("location");
        assert_eq!(changed.get(), 1);
    }

    #[test]
    fn weather_icon_names() {
        assert_eq!(get_normalized_icon_name_len("weather-clear-night-symbolic"), "weather-clear".len());
        assert_eq!(get_normalized_icon_name_len("weather-fog"), "weather-fog".len());
        assert_eq!(get_normalized_icon_name_len("-night"), 0);

        assert_eq!(get_icon_name_sortkey("weather-clear-night-symbolic"), (Some(0), true));
        assert_eq!(get_icon_name_sortkey("weather-showers-symbolic"), (Some(5), false));
        assert_eq!(get_icon_name_sortkey("weather-severe-alert"), (Some(8), false));
    }
}
