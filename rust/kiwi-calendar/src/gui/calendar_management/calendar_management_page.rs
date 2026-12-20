// gcal-calendar-management-page.c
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

// The C interface struct also has a `switch_page` signal class-handler slot; no page sets
// it, so "switch-page" is a plain signal here.
//
// `GcalCalendarManagementPageExt::activate` has the same name as `gtk::WidgetExt::activate`;
// call it as `GcalCalendarManagementPageExt::activate(&page, calendar)`.

use adw::prelude::*;
use adw::subclass::prelude::*;
use glib::subclass::Signal;
use std::sync::OnceLock;

use crate::core::calendar::GcalCalendar;

pub mod iface {
    use super::*;

    #[derive(Copy, Clone)]
    #[repr(C)]
    pub struct GcalCalendarManagementPageInterface {
        parent: glib::gobject_ffi::GTypeInterface,
        pub(super) activate: Option<fn(&super::GcalCalendarManagementPage, Option<&GcalCalendar>)>,
        pub(super) deactivate: Option<fn(&super::GcalCalendarManagementPage)>,
    }

    unsafe impl InterfaceStruct for GcalCalendarManagementPageInterface {
        type Type = GcalCalendarManagementPage;
    }

    pub enum GcalCalendarManagementPage {}

    #[glib::object_interface]
    impl ObjectInterface for GcalCalendarManagementPage {
        const NAME: &'static str = "GcalCalendarManagementPage";
        type Prerequisites = (adw::NavigationPage,);
        type Interface = GcalCalendarManagementPageInterface;

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("switch-page")
                        .run_last()
                        .param_types([String::static_type(), GcalCalendar::static_type()])
                        .build(),
                ]
            })
        }
    }
}

glib::wrapper! {
    pub struct GcalCalendarManagementPage(ObjectInterface<iface::GcalCalendarManagementPage>)
        @requires adw::NavigationPage, gtk::Widget;
}

/// Both vfuncs are optional.
pub trait GcalCalendarManagementPageImpl:
    NavigationPageImpl + ObjectSubclass<Type: IsA<GcalCalendarManagementPage>>
{
    fn activate(&self, _calendar: Option<&GcalCalendar>) {}
    fn deactivate(&self) {}
}

pub trait GcalCalendarManagementPageExt: IsA<GcalCalendarManagementPage> + 'static {
    fn activate(&self, calendar: Option<&GcalCalendar>) {
        let iface = *self.interface::<GcalCalendarManagementPage>().unwrap().as_ref();
        if let Some(f) = iface.activate {
            glib::g_debug!("GcalCalendarManagementPage", "Activating {}", self.type_().name());
            f(self.upcast_ref(), calendar);
        }
    }

    fn deactivate(&self) {
        let iface = *self.interface::<GcalCalendarManagementPage>().unwrap().as_ref();
        if let Some(f) = iface.deactivate {
            glib::g_debug!("GcalCalendarManagementPage", "Deactivating {}", self.type_().name());
            f(self.upcast_ref());
        }
    }

    /// Emits "switch-page".
    fn switch_page(&self, page_name: &str, calendar: Option<&GcalCalendar>) {
        self.emit_by_name::<()>("switch-page", &[&page_name, &calendar]);
    }

    fn connect_switch_page<F: Fn(&Self, &str, Option<&GcalCalendar>) + 'static>(
        &self,
        f: F,
    ) -> glib::SignalHandlerId {
        self.connect_local("switch-page", false, move |args| {
            let obj = args[0].get::<GcalCalendarManagementPage>().unwrap();
            let page_name = args[1].get::<&str>().unwrap();
            let calendar = args[2].get::<Option<GcalCalendar>>().unwrap();
            // SAFETY: the signal is emitted on the instance `f` was connected to.
            f(unsafe { obj.unsafe_cast_ref::<Self>() }, page_name, calendar.as_ref());
            None
        })
    }
}

impl<O: IsA<GcalCalendarManagementPage>> GcalCalendarManagementPageExt for O {}

unsafe impl<T: GcalCalendarManagementPageImpl> IsImplementable<T> for GcalCalendarManagementPage {
    fn interface_init(iface: &mut glib::Interface<Self>) {
        let iface = iface.as_mut();
        iface.activate = Some(|obj, calendar| imp::<T>(obj).activate(calendar));
        iface.deactivate = Some(|obj| imp::<T>(obj).deactivate());
    }
}

fn imp<T: GcalCalendarManagementPageImpl>(obj: &GcalCalendarManagementPage) -> &T {
    // SAFETY: the vfuncs are only installed on instances of `T::Type`.
    unsafe { obj.unsafe_cast_ref::<T::Type>() }.imp()
}
