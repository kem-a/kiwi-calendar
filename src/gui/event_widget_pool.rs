// gcal-event-widget-pool.c
//
// Copyright 2026 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

// GcalEventWidgetPool:
//
// A pool of event widgets.
//
// Instantiating widgets with templates is expensive, and in Calendar's
// case, we instantiate hundreds of GcalEventWidgets often. This takes
// a considerable time and affects the performance of the application.
//
// When GcalEventWidgetPool is created, it pre-allocates a number of
// GcalEventWidgets. Consumers can then take event widgets from the
// pool, and then return these event widgets back when they're unused.

use std::cell::RefCell;
use std::time::Instant;

use glib::subclass::prelude::*;
use gtk::prelude::*;

use crate::core::event::GcalEvent;
use crate::enums::GcalTimestampPolicy;
use crate::gui::event_widget::GcalEventWidget;

const G_LOG_DOMAIN: &str = "GcalEventWidgetPool";

const N_PREALLOCATED_EVENT_WIDGETS: usize = 600;

/// `GCAL_IS_MAIN_THREAD ()`: `gcal_is_main_thread()` is false under `cargo test`, so the
/// asserts check for GTK's thread instead.
fn is_main_thread() -> bool {
    gtk::is_initialized_main_thread()
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalEventWidgetPool {
        pub(super) event_widgets: RefCell<Vec<GcalEventWidget>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalEventWidgetPool {
        const NAME: &'static str = "GcalEventWidgetPool";
        type Type = super::GcalEventWidgetPool;
        type ParentType = glib::Object;
    }

    impl ObjectImpl for GcalEventWidgetPool {
        fn constructed(&self) {
            self.parent_constructed();

            let timer = Instant::now();

            let mut event_widgets = self.event_widgets.borrow_mut();
            event_widgets.reserve(N_PREALLOCATED_EVENT_WIDGETS);
            for _ in 0..N_PREALLOCATED_EVENT_WIDGETS {
                event_widgets.push(glib::Object::new::<GcalEventWidget>());
            }

            glib::g_debug!(
                G_LOG_DOMAIN,
                "Initialized {} event widgets in {:.6} seconds",
                N_PREALLOCATED_EVENT_WIDGETS,
                timer.elapsed().as_secs_f64()
            );
        }
    }
}

glib::wrapper! {
    pub struct GcalEventWidgetPool(ObjectSubclass<imp::GcalEventWidgetPool>);
}

impl GcalEventWidgetPool {
    pub fn new() -> GcalEventWidgetPool {
        assert!(is_main_thread());

        glib::Object::new()
    }

    /// A reclaimed widget set to `event`, or a new one.
    pub fn take_or_create(&self, event: &GcalEvent) -> GcalEventWidget {
        assert!(is_main_thread());

        let Some(event_widget) = self.imp().event_widgets.borrow_mut().pop() else {
            glib::g_debug!(
                G_LOG_DOMAIN,
                "Pool {:p} is empty, creating new event widget for event {}",
                self.as_ptr(),
                event.uid()
            );

            return GcalEventWidget::new(event);
        };

        glib::g_debug!(
            G_LOG_DOMAIN,
            "Taking cached event widget {:p} from pool for event {}",
            event_widget.as_ptr(),
            event.uid()
        );

        event_widget.set_event(Some(event));

        event_widget
    }

    /// `event_widget` must have no parent; its event is cleared.
    pub fn reclaim(&self, event_widget: &GcalEventWidget) {
        assert!(event_widget.parent().is_none());
        assert!(is_main_thread());

        glib::g_debug!(G_LOG_DOMAIN, "Reclaiming event widget {:p}", event_widget.as_ptr());

        event_widget.set_visible(true);
        event_widget.set_event(None);
        event_widget.set_timestamp_policy(GcalTimestampPolicy::None);

        self.imp().event_widgets.borrow_mut().push(event_widget.clone());
    }
}

impl Default for GcalEventWidgetPool {
    fn default() -> Self {
        Self::new()
    }
}
