// gcal-clock.c
//
// Copyright (C) 2017 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use gio::prelude::*;
use glib::subclass::Signal;
use glib::subclass::prelude::*;
use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

const G_LOG_DOMAIN: &str = "GcalClock";

mod imp {
    use super::*;

    pub struct GcalClock {
        pub(super) timeout_id: Cell<Option<glib::SourceId>>,
        pub(super) current: RefCell<glib::DateTime>,
        pub(super) proxy: RefCell<Option<gio::DBusProxy>>,
        pub(super) cancellable: gio::Cancellable,
    }

    impl Default for GcalClock {
        fn default() -> Self {
            Self {
                timeout_id: Cell::new(None),
                current: RefCell::new(glib::DateTime::now_local().expect("current local time")),
                proxy: RefCell::new(None),
                cancellable: gio::Cancellable::new(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalClock {
        const NAME: &'static str = "GcalClock";
        type Type = super::GcalClock;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalClock {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("day-changed").run_last().build(),
                    Signal::builder("hour-changed").run_last().build(),
                    Signal::builder("minute-changed").run_last().build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let weak = obj.downgrade();

            gio::DBusProxy::for_bus(
                gio::BusType::System,
                gio::DBusProxyFlags::NONE,
                None,
                "org.freedesktop.login1",
                "/org/freedesktop/login1",
                "org.freedesktop.login1.Manager",
                Some(&self.cancellable),
                move |result| {
                    if let Some(obj) = weak.upgrade() {
                        login_proxy_acquired_cb(&obj, result);
                    }
                },
            );

            schedule_update_timeout(&obj);
        }

        fn dispose(&self) {
            self.cancellable.cancel();

            if let Some(id) = self.timeout_id.take() {
                id.remove();
            }

            self.proxy.replace(None);
        }
    }
}

glib::wrapper! {
    pub struct GcalClock(ObjectSubclass<imp::GcalClock>);
}

/*
 * Auxiliary methods
 */

fn update_current_date(clock: &GcalClock) {
    let imp = clock.imp();
    let now = glib::DateTime::now_local().expect("current local time");

    let (day_changed, hour_changed, minute_changed) = {
        let current = imp.current.borrow();

        let day_changed = now.year() != current.year() || now.day_of_year() != current.day_of_year();
        let hour_changed = day_changed || now.hour() != current.hour();
        let minute_changed = hour_changed || now.minute() != current.minute();

        (day_changed, hour_changed, minute_changed)
    };

    if day_changed {
        clock.emit_by_name::<()>("day-changed", &[]);
    }

    if hour_changed {
        clock.emit_by_name::<()>("hour-changed", &[]);
    }

    if minute_changed {
        clock.emit_by_name::<()>("minute-changed", &[]);
    }

    glib::g_debug!(G_LOG_DOMAIN, "Updating clock time");

    imp.current.replace(now);
}

fn schedule_update_timeout(clock: &GcalClock) {
    let imp = clock.imp();

    // Remove the previous timeout if we came from resume
    if let Some(id) = imp.timeout_id.take() {
        id.remove();
    }

    let now = glib::DateTime::now_local().expect("current local time");

    let seconds_between = (60 - now.second()) as u32;

    let weak = clock.downgrade();
    let id = glib::timeout_add_seconds_local_once(seconds_between, move || {
        if let Some(clock) = weak.upgrade() {
            timeout_cb(&clock);
        }
    });
    imp.timeout_id.set(Some(id));

    glib::g_debug!(G_LOG_DOMAIN, "Scheduling update for {} seconds", seconds_between);
}

/*
 * Callbacks
 */

fn timeout_cb(clock: &GcalClock) {
    // The one-shot source is finished, do not remove it again.
    drop(clock.imp().timeout_id.take());

    update_current_date(clock);
    schedule_update_timeout(clock);
}

fn logind_signal_received_cb(clock: &GcalClock, signal: &str, params: &glib::Variant) {
    if signal != "PrepareForSleep" {
        return;
    }

    let child = params.child_value(0);
    let resuming = !child.get::<bool>().unwrap_or(false);

    // Only emit :update when resuming
    if resuming {
        update_current_date(clock);
        schedule_update_timeout(clock);
    }
}

fn login_proxy_acquired_cb(clock: &GcalClock, result: Result<gio::DBusProxy, glib::Error>) {
    let proxy = match result {
        Ok(proxy) => proxy,
        Err(error) => {
            glib::g_warning!(G_LOG_DOMAIN, "Error acquiring logind DBus proxy: {}", error.message());
            return;
        }
    };

    let weak = clock.downgrade();
    proxy.connect_local("g-signal", false, move |args| {
        let clock = weak.upgrade()?;
        let signal = args[2].get::<&str>().ok()?;
        let params = args[3].get::<glib::Variant>().ok()?;

        logind_signal_received_cb(&clock, signal, &params);
        None
    });

    clock.imp().proxy.replace(Some(proxy));

    glib::g_debug!(G_LOG_DOMAIN, "Successfully acquired logind DBus proxy");
}

impl GcalClock {
    /// Creates a new #GcalClock.
    pub fn new() -> GcalClock {
        glib::Object::new()
    }

    pub fn connect_day_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("day-changed", false, move |args| {
            f(&args[0].get::<GcalClock>().unwrap());
            None
        })
    }

    pub fn connect_hour_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("hour-changed", false, move |args| {
            f(&args[0].get::<GcalClock>().unwrap());
            None
        })
    }

    pub fn connect_minute_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("minute-changed", false, move |args| {
            f(&args[0].get::<GcalClock>().unwrap());
            None
        })
    }
}

impl Default for GcalClock {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn clock_new_and_signals() {
        crate::testing::init();

        // A private context: the logind proxy callback must not run in a later test's thread.
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let clock = GcalClock::new();
                let hits = Rc::new(Cell::new(0));

                let counter = || {
                    let hits = hits.clone();
                    move |_: &GcalClock| hits.set(hits.get() + 1)
                };
                clock.connect_day_changed(counter());
                clock.connect_hour_changed(counter());
                clock.connect_minute_changed(counter());

                // A day change emits all three signals.
                clock.imp().current.replace(glib::DateTime::now_local().unwrap().add_days(-1).unwrap());
                update_current_date(&clock);
                assert_eq!(hits.get(), 3);

                drop(clock);
                while context.iteration(false) {}
            })
            .unwrap();
    }
}
