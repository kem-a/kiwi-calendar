// gcal-timer.c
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

//! The C timer is a custom `GSource` driven by its ready time. glib-rs cannot create custom
//! sources, so the ready time is emulated with one-shot timeouts on the default main context.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

const G_LOG_DOMAIN: &str = "Timer";

/// Calls its callback every `default_duration` seconds while running.
/// Dropping it destroys the timer (C `gcal_timer_free()`).
pub struct GcalTimer(Rc<Inner>);

struct Inner {
    last_event: Cell<i64>,
    default_duration: Cell<i64>,
    /// The C source's ready time: -1 when stopped, else monotonic µs to dispatch at.
    ready_time: Cell<i64>,
    /// One-shot timeout for `ready_time`, `None` once it has fired.
    source: Cell<Option<glib::SourceId>>,
    callback: RefCell<Option<Rc<dyn Fn(&GcalTimer)>>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(source) = self.source.take() {
            source.remove();
        }
    }
}

/// `g_return_if_fail()` failure message.
fn return_if_fail_warning(function: &str, expression: &str) {
    glib::g_critical!(G_LOG_DOMAIN, "{}: assertion '{}' failed", function, expression);
}

/// `g_source_set_ready_time()`
fn set_ready_time(inner: &Rc<Inner>, ready_time: i64) {
    inner.ready_time.set(ready_time);

    if let Some(source) = inner.source.take() {
        source.remove();
    }

    if ready_time < 0 {
        return;
    }

    let delay = (ready_time - glib::monotonic_time()).max(0) as u64;
    let weak = Rc::downgrade(inner);
    let source = glib::timeout_add_local_once(Duration::from_micros(delay), move || {
        if let Some(inner) = weak.upgrade() {
            timer_source_dispatch(inner);
        }
    });
    inner.source.set(Some(source));
}

fn timer_source_dispatch(inner: Rc<Inner>) {
    // The one-shot source that called us is finished, do not remove it again.
    drop(inner.source.take());

    let callback = inner.callback.borrow().clone();
    if let Some(callback) = callback {
        callback(&GcalTimer(inner.clone()));
    }

    inner.last_event.set(glib::monotonic_time());
    schedule_next(&inner);
}

fn schedule_next(inner: &Rc<Inner>) {
    if inner.last_event.get() < 0 {
        return_if_fail_warning("schedule_next", "self->last_event >= 0");
        return;
    }

    let now = glib::monotonic_time();
    let next = inner.last_event.get() + inner.default_duration.get() * 1_000_000;

    if next > now {
        set_ready_time(inner, next);
    } else {
        set_ready_time(inner, 0);
    }
}

impl GcalTimer {
    /// Creates a new timer on the default main context, not running.
    /// `default_duration` is the duration (> 0) between two events in seconds.
    pub fn new(default_duration: i64) -> GcalTimer {
        assert!(default_duration > 0, "gcal_timer_new: default_duration > 0");

        GcalTimer(Rc::new(Inner {
            last_event: Cell::new(-1),
            default_duration: Cell::new(default_duration),
            ready_time: Cell::new(-1),
            source: Cell::new(None),
            callback: RefCell::new(None),
        }))
    }

    /// Starts this timer.
    pub fn start(&self) {
        if self.is_running() {
            return_if_fail_warning("gcal_timer_start", "!gcal_timer_is_running (self)");
            return;
        }

        self.0.last_event.set(glib::monotonic_time());
        schedule_next(&self.0);
    }

    /// Re-schedules next event.
    pub fn reset(&self) {
        if !self.is_running() {
            return_if_fail_warning("gcal_timer_reset", "gcal_timer_is_running (self)");
            return;
        }

        self.0.last_event.set(glib::monotonic_time());
        schedule_next(&self.0);
    }

    /// Stops a previously started timer.
    pub fn stop(&self) {
        if !self.is_running() {
            return_if_fail_warning("gcal_timer_stop", "gcal_timer_is_running (self)");
            return;
        }

        set_ready_time(&self.0, -1);
    }

    /// Whether this timer is running.
    pub fn is_running(&self) -> bool {
        self.0.ready_time.get() >= 0
    }

    /// Changes the duration between two events.
    pub fn set_default_duration(&self, duration: i64) {
        if duration <= 0 {
            return_if_fail_warning("gcal_timer_set_default_duration", "duration > 0");
            return;
        }

        let now = glib::monotonic_time();

        self.0.default_duration.set(duration);
        if !self.is_running() {
            // nothing to do (not running)
        } else if self.0.last_event.get() + duration * 1_000_000 < now {
            set_ready_time(&self.0, 0);
        } else {
            schedule_next(&self.0);
        }
    }

    pub fn default_duration(&self) -> i64 {
        self.0.default_duration.get()
    }

    /// Sets the callback to be triggered after each duration.
    pub fn set_callback<F: Fn(&GcalTimer) + 'static>(&self, func: F) {
        *self.0.callback.borrow_mut() = Some(Rc::new(func));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_runs_and_stops() {
        crate::testing::init();

        let timer = GcalTimer::new(1);
        let hits = Rc::new(Cell::new(0));
        let main_loop = glib::MainLoop::new(None, false);

        timer.set_callback({
            let hits = hits.clone();
            let main_loop = main_loop.clone();
            move |timer| {
                assert!(timer.is_running());
                hits.set(hits.get() + 1);
                main_loop.quit();
            }
        });

        assert!(!timer.is_running());
        timer.start();
        assert!(timer.is_running());

        main_loop.run();
        assert_eq!(hits.get(), 1);
        assert!(timer.is_running());

        timer.stop();
        assert!(!timer.is_running());

        timer.start();
        drop(timer);
        let context = glib::MainContext::default();
        while context.iteration(false) {}
        assert_eq!(hits.get(), 1);
    }

    #[test]
    fn set_default_duration_reschedules() {
        crate::testing::init();

        let timer = GcalTimer::new(3600);
        timer.start();

        // 10 ms since the last event, less than the new 60 s: reschedule
        let last_event = glib::monotonic_time() - 10_000;
        timer.0.last_event.set(last_event);
        timer.set_default_duration(60);
        assert_eq!(timer.0.ready_time.get(), last_event + 60 * 1_000_000);

        // 5 s since the last event, more than the new 2 s: fire now
        timer.0.last_event.set(glib::monotonic_time() - 5_000_000);
        timer.set_default_duration(2);
        assert_eq!(timer.0.ready_time.get(), 0);

        timer.stop();
    }
}
