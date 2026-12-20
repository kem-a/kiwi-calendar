// gcal-gizmo.c
//
// Copyright (C) 2020 Purism SPC
// Copyright 2025 Hari Rana <theevilskeleton@riseup.net>
//
// This file is free software; you can redistribute it and/or modify it
// under the terms of the GNU Lesser General Public License as
// published by the Free Software Foundation; either version 3 of the
// License, or (at your option) any later version.
//
// This file is distributed in the hope that it will be useful, but
// WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this program.  If not, see <http://www.gnu.org/licenses/>.
//
// SPDX-License-Identifier: LGPL-3.0-or-later

use std::cell::RefCell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::subclass::prelude::*;

type MeasureFunc = Rc<dyn Fn(&GcalGizmo, gtk::Orientation, i32) -> (i32, i32, i32, i32)>;
type SizeAllocateFunc = Rc<dyn Fn(&GcalGizmo, i32, i32, i32)>;
type SnapshotFunc = Rc<dyn Fn(&GcalGizmo, &gtk::Snapshot)>;
type FocusFunc = Rc<dyn Fn(&GcalGizmo, gtk::DirectionType) -> bool>;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalGizmo {
        pub(super) measure_func: RefCell<Option<MeasureFunc>>,
        pub(super) size_allocate_func: RefCell<Option<SizeAllocateFunc>>,
        pub(super) snapshot_func: RefCell<Option<SnapshotFunc>>,
        pub(super) focus_func: RefCell<Option<FocusFunc>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalGizmo {
        const NAME: &'static str = "GcalGizmo";
        type Type = super::GcalGizmo;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for GcalGizmo {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for GcalGizmo {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            // Without a function, GTK's initial values are left untouched.
            let func = self.measure_func.borrow().clone();
            match func {
                Some(func) => func(&self.obj(), orientation, for_size),
                None => (0, 0, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let func = self.size_allocate_func.borrow().clone();
            if let Some(func) = func {
                func(&self.obj(), width, height, baseline);
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let func = self.snapshot_func.borrow().clone();
            match func {
                Some(func) => func(&self.obj(), snapshot),
                None => self.parent_snapshot(snapshot),
            }
        }

        fn focus(&self, direction: gtk::DirectionType) -> bool {
            let func = self.focus_func.borrow().clone();
            match func {
                Some(func) => func(&self.obj(), direction),
                None => false,
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalGizmo(ObjectSubclass<imp::GcalGizmo>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalGizmo {
    pub fn new() -> GcalGizmo {
        glib::Object::new()
    }

    /// `f(gizmo, orientation, for_size)` returns `(minimum, natural, minimum_baseline,
    /// natural_baseline)`, as `WidgetImpl::measure`.
    pub fn set_measure_func<F>(&self, measure_func: F)
    where
        F: Fn(&GcalGizmo, gtk::Orientation, i32) -> (i32, i32, i32, i32) + 'static,
    {
        self.imp().measure_func.replace(Some(Rc::new(measure_func)));

        self.queue_resize();
    }

    /// `f(gizmo, width, height, baseline)`.
    pub fn set_size_allocate_func<F: Fn(&GcalGizmo, i32, i32, i32) + 'static>(&self, size_allocate_func: F) {
        self.imp().size_allocate_func.replace(Some(Rc::new(size_allocate_func)));

        self.queue_allocate();
    }

    pub fn set_snapshot_func<F: Fn(&GcalGizmo, &gtk::Snapshot) + 'static>(&self, snapshot_func: F) {
        self.imp().snapshot_func.replace(Some(Rc::new(snapshot_func)));

        self.queue_draw();
    }

    pub fn set_focus_func<F: Fn(&GcalGizmo, gtk::DirectionType) -> bool + 'static>(&self, focus_func: F) {
        self.imp().focus_func.replace(Some(Rc::new(focus_func)));
    }
}

impl Default for GcalGizmo {
    fn default() -> Self {
        Self::new()
    }
}
