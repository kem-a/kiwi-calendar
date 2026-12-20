// gcal-overflow-bin-layout.c
//
// Copyright (C) 2022 Purism SPC
//
// gnome-calendar is free software: you can redistribute it and/or modify it
// under the terms of the GNU General Public License as published by the
// Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// gnome-calendar is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
// See the GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License along
// with this program.  If not, see <http://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::gui::overflow_bin_layout::GcalOverflowBinLayout;

mod imp {
    use super::*;

    pub struct GcalOverflowBin {
        pub(super) child: RefCell<Option<gtk::Widget>>,
        pub(super) request_mode: Cell<gtk::SizeRequestMode>,
    }

    impl Default for GcalOverflowBin {
        fn default() -> Self {
            Self {
                child: RefCell::default(),
                request_mode: Cell::new(gtk::SizeRequestMode::ConstantSize),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalOverflowBin {
        const NAME: &'static str = "GcalOverflowBin";
        type Type = super::GcalOverflowBin;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Buildable,);

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<GcalOverflowBinLayout>();
        }
    }

    impl ObjectImpl for GcalOverflowBin {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The child widget of the `GcalOverflowBin`.
                    glib::ParamSpecObject::builder::<gtk::Widget>("child").explicit_notify().build(),
                    // The size request mode of the `GcalOverflowBin`.
                    glib::ParamSpecEnum::builder_with_default("request-mode", gtk::SizeRequestMode::ConstantSize)
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            let obj = self.obj();
            match pspec.name() {
                "child" => obj.child().to_value(),
                "request-mode" => obj.upcast_ref::<gtk::Widget>().request_mode().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            let obj = self.obj();
            match pspec.name() {
                "child" => obj.set_child(value.get::<Option<gtk::Widget>>().unwrap().as_ref()),
                "request-mode" => obj.set_request_mode(value.get().unwrap()),
                _ => unreachable!(),
            }
        }

        fn dispose(&self) {
            if let Some(child) = self.child.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for GcalOverflowBin {
        fn compute_expand(&self, hexpand: &mut bool, vexpand: &mut bool) {
            let mut h = false;
            let mut v = false;

            let mut child = self.obj().first_child();
            while let Some(c) = child {
                h = h || c.compute_expand(gtk::Orientation::Horizontal);
                v = v || c.compute_expand(gtk::Orientation::Vertical);
                child = c.next_sibling();
            }

            *hexpand = h;
            *vexpand = v;
        }
    }

    impl BuildableImpl for GcalOverflowBin {
        fn add_child(&self, builder: &gtk::Builder, child: &glib::Object, type_: Option<&str>) {
            if let Some(widget) = child.downcast_ref::<gtk::Widget>() {
                self.obj().set_child(Some(widget));
            } else {
                self.parent_add_child(builder, child, type_);
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalOverflowBin(ObjectSubclass<imp::GcalOverflowBin>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalOverflowBin {
    pub fn new() -> GcalOverflowBin {
        glib::Object::new()
    }
}

impl Default for GcalOverflowBin {
    fn default() -> Self {
        Self::new()
    }
}

pub trait GcalOverflowBinExt: IsA<GcalOverflowBin> + 'static {
    fn child(&self) -> Option<gtk::Widget> {
        self.upcast_ref::<GcalOverflowBin>().imp().child.borrow().clone()
    }

    fn set_child(&self, child: Option<&impl IsA<gtk::Widget>>) {
        let this = self.upcast_ref::<GcalOverflowBin>();
        let imp = this.imp();
        let child = child.map(|c| c.upcast_ref::<gtk::Widget>());

        if imp.child.borrow().as_ref() == child {
            return;
        }

        if let Some(old) = imp.child.take() {
            old.unparent();
        }

        imp.child.replace(child.cloned());

        if let Some(child) = child {
            child.set_parent(this);
        }

        this.notify("child");
    }

    fn set_request_mode(&self, request_mode: gtk::SizeRequestMode) {
        let this = self.upcast_ref::<GcalOverflowBin>();
        let imp = this.imp();

        if imp.request_mode.get() == request_mode {
            return;
        }

        imp.request_mode.set(request_mode);

        let layout_manager = this.layout_manager().and_downcast::<GcalOverflowBinLayout>().unwrap();
        layout_manager.set_request_mode(request_mode);

        this.notify("request-mode");
    }
}

impl<O: IsA<GcalOverflowBin>> GcalOverflowBinExt for O {}

/// `GcalOverflowBinClass` has no vfuncs of its own.
pub trait GcalOverflowBinImpl: WidgetImpl + ObjectSubclass<Type: IsA<GcalOverflowBin>> {}

unsafe impl<T: GcalOverflowBinImpl> IsSubclassable<T> for GcalOverflowBin {}
