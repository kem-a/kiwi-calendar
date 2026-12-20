// gcal-timeline-subscriber.c
//
// Copyright 2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use glib::prelude::*;
use glib::subclass::prelude::*;
use glib::subclass::Signal;
use std::sync::OnceLock;

use crate::core::range::GcalRange;

pub mod iface {
    use super::*;

    #[derive(Copy, Clone)]
    #[repr(C)]
    pub struct GcalTimelineSubscriberInterface {
        parent: glib::gobject_ffi::GTypeInterface,
        pub(super) get_range: Option<fn(&super::GcalTimelineSubscriber) -> GcalRange>,
        pub(super) set_model: Option<fn(&super::GcalTimelineSubscriber, &gio::ListModel)>,
    }

    unsafe impl InterfaceStruct for GcalTimelineSubscriberInterface {
        type Type = GcalTimelineSubscriber;
    }

    pub enum GcalTimelineSubscriber {}

    #[glib::object_interface]
    impl ObjectInterface for GcalTimelineSubscriber {
        const NAME: &'static str = "GcalTimelineSubscriber";
        type Prerequisites = (glib::Object,);
        type Interface = GcalTimelineSubscriberInterface;

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("range-changed").run_last().build()])
        }
    }
}

glib::wrapper! {
    pub struct GcalTimelineSubscriber(ObjectInterface<iface::GcalTimelineSubscriber>);
}

/// Implemented by objects that receive events from a `GcalTimeline`.
pub trait GcalTimelineSubscriberImpl: ObjectImpl + ObjectSubclass<Type: IsA<GcalTimelineSubscriber>> {
    /// The range of events the subscriber wants (`get_range` vfunc).
    fn range(&self) -> GcalRange;

    /// Called by `GcalTimeline` with the sorted model of events in the range. Optional.
    fn set_model(&self, _model: &gio::ListModel) {}
}

pub trait GcalTimelineSubscriberExt: IsA<GcalTimelineSubscriber> + 'static {
    fn range(&self) -> GcalRange {
        let iface = self.interface::<GcalTimelineSubscriber>().unwrap();
        let get_range = iface.as_ref().get_range.expect("GcalTimelineSubscriber::get_range not implemented");
        get_range(self.upcast_ref())
    }

    /// Emits "range-changed". Only implementations are expected to call this.
    fn range_changed(&self) {
        self.emit_by_name::<()>("range-changed", &[]);
    }

    /// Only `GcalTimeline` calls this. Does nothing if the implementation has no `set_model`.
    fn set_model(&self, model: &gio::ListModel) {
        let iface = self.interface::<GcalTimelineSubscriber>().unwrap();
        if let Some(set_model) = iface.as_ref().set_model {
            set_model(self.upcast_ref(), model);
        }
    }

    fn connect_range_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("range-changed", false, move |args| {
            let obj = args[0].get::<GcalTimelineSubscriber>().unwrap();
            // SAFETY: the signal is emitted on the instance `f` was connected to.
            f(unsafe { obj.unsafe_cast_ref::<Self>() });
            None
        })
    }
}

impl<O: IsA<GcalTimelineSubscriber>> GcalTimelineSubscriberExt for O {}

unsafe impl<T: GcalTimelineSubscriberImpl> IsImplementable<T> for GcalTimelineSubscriber {
    fn interface_init(iface: &mut glib::Interface<Self>) {
        let iface = iface.as_mut();
        iface.get_range = Some(get_range_trampoline::<T>);
        iface.set_model = Some(set_model_trampoline::<T>);
    }
}

fn get_range_trampoline<T: GcalTimelineSubscriberImpl>(obj: &GcalTimelineSubscriber) -> GcalRange {
    // SAFETY: the vfunc is only installed on instances of `T::Type`.
    unsafe { obj.unsafe_cast_ref::<T::Type>() }.imp().range()
}

fn set_model_trampoline<T: GcalTimelineSubscriberImpl>(obj: &GcalTimelineSubscriber, model: &gio::ListModel) {
    // SAFETY: the vfunc is only installed on instances of `T::Type`.
    unsafe { obj.unsafe_cast_ref::<T::Type>() }.imp().set_model(model)
}
