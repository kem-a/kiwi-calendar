// gcal-view.c
//
// Copyright (C) 2015 - Erick Pérez Castellanos
//               2016 - Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

// The C interface struct also has `create_event` and `create_event_detailed` signal
// class-handler slots; no view sets them, so they are plain signals here.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use glib::subclass::Signal;
use std::sync::OnceLock;

use crate::core::range::GcalRange;
use crate::core::recurrence::GcalRecurrenceModType;
use crate::gui::event_widget::GcalEventWidget;

pub mod iface {
    use super::*;

    #[derive(Copy, Clone)]
    #[repr(C)]
    pub struct GcalViewInterface {
        parent: glib::gobject_ffi::GTypeInterface,
        pub(super) get_date: Option<fn(&super::GcalView) -> glib::DateTime>,
        pub(super) set_date: Option<fn(&super::GcalView, &glib::DateTime)>,
        pub(super) get_next_date: Option<fn(&super::GcalView) -> glib::DateTime>,
        pub(super) get_previous_date: Option<fn(&super::GcalView) -> glib::DateTime>,
        pub(super) zoom_in: Option<fn(&super::GcalView)>,
        pub(super) zoom_out: Option<fn(&super::GcalView)>,
        pub(super) clear_marks: Option<fn(&super::GcalView)>,
        pub(super) get_children_by_uuid:
            Option<fn(&super::GcalView, GcalRecurrenceModType, &str) -> Vec<GcalEventWidget>>,
        pub(super) first_weekday_changed: Option<fn(&super::GcalView)>,
    }

    unsafe impl InterfaceStruct for GcalViewInterface {
        type Type = GcalView;
    }

    pub enum GcalView {}

    #[glib::object_interface]
    impl ObjectInterface for GcalView {
        const NAME: &'static str = "GcalView";
        type Prerequisites = (gtk::Widget,);
        type Interface = GcalViewInterface;

        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The active date of the view.
                    glib::ParamSpecBoxed::builder::<glib::DateTime>("active-date")
                        .nick("The active date")
                        .blurb("The active/selected date in the view")
                        .build(),
                    // Orientation determining in which direction time is going for the view.
                    glib::ParamSpecEnum::builder_with_default("time-direction", gtk::Orientation::Vertical)
                        .read_only()
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    // Emitted when the view wants to create an event.
                    Signal::builder("create-event")
                        .run_last()
                        .param_types([GcalRange::static_type(), f64::static_type(), f64::static_type()])
                        .build(),
                    // Emitted when the view wants to create an event and immediately edit it.
                    Signal::builder("create-event-detailed")
                        .run_last()
                        .param_types([GcalRange::static_type()])
                        .build(),
                    // Emitted when an event widget inside the view is activated.
                    Signal::builder("event-activated")
                        .run_last()
                        .param_types([GcalEventWidget::static_type()])
                        .build(),
                ]
            })
        }
    }
}

glib::wrapper! {
    pub struct GcalView(ObjectInterface<iface::GcalView>) @requires gtk::Widget;
}

fn view_iface<O: IsA<GcalView>>(obj: &O) -> iface::GcalViewInterface {
    *obj.interface::<GcalView>().unwrap().as_ref()
}

/// Vfuncs of `GcalViewInterface`. `zoom_in`/`zoom_out` are optional, the rest required.
pub trait GcalViewImpl: WidgetImpl + ObjectSubclass<Type: IsA<GcalView>> {
    fn date(&self) -> glib::DateTime;
    fn set_date(&self, date: &glib::DateTime);
    fn next_date(&self) -> glib::DateTime;
    fn previous_date(&self) -> glib::DateTime;
    fn zoom_in(&self) {}
    fn zoom_out(&self) {}
    fn clear_marks(&self);
    fn children_by_uuid(&self, mod_: GcalRecurrenceModType, uuid: &str) -> Vec<GcalEventWidget>;
    fn first_weekday_changed(&self);
}

pub trait GcalViewExt: IsA<GcalView> + 'static {
    fn set_date(&self, date: &glib::DateTime) {
        let f = view_iface(self).set_date.expect("GcalView::set_date not implemented");
        f(self.upcast_ref(), date)
    }

    fn date(&self) -> glib::DateTime {
        let f = view_iface(self).get_date.expect("GcalView::get_date not implemented");
        f(self.upcast_ref())
    }

    fn time_direction(&self) -> gtk::Orientation {
        self.property("time-direction")
    }

    /// Clears any marking the view had drawn.
    fn clear_marks(&self) {
        let f = view_iface(self).clear_marks.expect("GcalView::clear_marks not implemented");
        f(self.upcast_ref())
    }

    /// Every event widget with `uuid`, plus related instances depending on `mod_`.
    fn children_by_uuid(&self, mod_: GcalRecurrenceModType, uuid: &str) -> Vec<GcalEventWidget> {
        let f = view_iface(self)
            .get_children_by_uuid
            .expect("GcalView::get_children_by_uuid not implemented");
        f(self.upcast_ref(), mod_, uuid)
    }

    fn next_date(&self) -> glib::DateTime {
        let f = view_iface(self).get_next_date.expect("GcalView::get_next_date not implemented");
        f(self.upcast_ref())
    }

    fn previous_date(&self) -> glib::DateTime {
        let f = view_iface(self)
            .get_previous_date
            .expect("GcalView::get_previous_date not implemented");
        f(self.upcast_ref())
    }

    fn zoom_in(&self) {
        if let Some(f) = view_iface(self).zoom_in {
            f(self.upcast_ref())
        }
    }

    fn zoom_out(&self) {
        if let Some(f) = view_iface(self).zoom_out {
            f(self.upcast_ref())
        }
    }

    fn first_weekday_changed(&self) {
        let f = view_iface(self)
            .first_weekday_changed
            .expect("GcalView::first_weekday_changed not implemented");
        f(self.upcast_ref())
    }

    /// Emits "create-event" (gcal-view-private.h).
    fn create_event(&self, range: &GcalRange, x: f64, y: f64) {
        self.emit_by_name::<()>("create-event", &[range, &x, &y]);
    }

    /// Emits "create-event-detailed" (gcal-view-private.h).
    fn create_event_detailed(&self, range: &GcalRange) {
        self.emit_by_name::<()>("create-event-detailed", &[range]);
    }

    /// Emits "event-activated" (gcal-view-private.h).
    fn event_activated(&self, event_widget: &GcalEventWidget) {
        self.emit_by_name::<()>("event-activated", &[event_widget]);
    }

    fn connect_create_event<F: Fn(&Self, &GcalRange, f64, f64) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("create-event", false, move |args| {
            let obj = args[0].get::<GcalView>().unwrap();
            let range = args[1].get::<GcalRange>().unwrap();
            let x = args[2].get::<f64>().unwrap();
            let y = args[3].get::<f64>().unwrap();
            // SAFETY: the signal is emitted on the instance `f` was connected to.
            f(unsafe { obj.unsafe_cast_ref::<Self>() }, &range, x, y);
            None
        })
    }

    fn connect_create_event_detailed<F: Fn(&Self, &GcalRange) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("create-event-detailed", false, move |args| {
            let obj = args[0].get::<GcalView>().unwrap();
            let range = args[1].get::<GcalRange>().unwrap();
            // SAFETY: as above.
            f(unsafe { obj.unsafe_cast_ref::<Self>() }, &range);
            None
        })
    }

    fn connect_event_activated<F: Fn(&Self, &GcalEventWidget) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("event-activated", false, move |args| {
            let obj = args[0].get::<GcalView>().unwrap();
            let event_widget = args[1].get::<GcalEventWidget>().unwrap();
            // SAFETY: as above.
            f(unsafe { obj.unsafe_cast_ref::<Self>() }, &event_widget);
            None
        })
    }
}

impl<O: IsA<GcalView>> GcalViewExt for O {}

unsafe impl<T: GcalViewImpl> IsImplementable<T> for GcalView {
    fn interface_init(iface: &mut glib::Interface<Self>) {
        let iface = iface.as_mut();
        iface.get_date = Some(|obj| imp::<T>(obj).date());
        iface.set_date = Some(|obj, date| imp::<T>(obj).set_date(date));
        iface.get_next_date = Some(|obj| imp::<T>(obj).next_date());
        iface.get_previous_date = Some(|obj| imp::<T>(obj).previous_date());
        iface.zoom_in = Some(|obj| imp::<T>(obj).zoom_in());
        iface.zoom_out = Some(|obj| imp::<T>(obj).zoom_out());
        iface.clear_marks = Some(|obj| imp::<T>(obj).clear_marks());
        iface.get_children_by_uuid = Some(|obj, mod_, uuid| imp::<T>(obj).children_by_uuid(mod_, uuid));
        iface.first_weekday_changed = Some(|obj| imp::<T>(obj).first_weekday_changed());
    }
}

fn imp<T: GcalViewImpl>(obj: &GcalView) -> &T {
    // SAFETY: the vfuncs are only installed on instances of `T::Type`.
    unsafe { obj.unsafe_cast_ref::<T::Type>() }.imp()
}
