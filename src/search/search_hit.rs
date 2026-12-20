// gcal-search-hit.c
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

//! Properties are written by hand: the Properties derive's accessors would clash with
//! `GcalSearchHitExt`.

use gtk::gdk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::RefCell;
use std::sync::OnceLock;

/// Class struct with the `GcalSearchHitClass` vfuncs.
#[repr(C)]
pub struct GcalSearchHitClass {
    pub parent_class: glib::gobject_ffi::GObjectClass,
    pub activate: Option<fn(&GcalSearchHit, &gtk::Widget)>,
    pub get_priority: Option<fn(&GcalSearchHit) -> i32>,
    pub compare: Option<fn(&GcalSearchHit, &GcalSearchHit) -> i32>,
}

unsafe impl ClassStruct for GcalSearchHitClass {
    type Type = imp::GcalSearchHit;
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalSearchHit {
        pub(super) id: RefCell<Option<String>>,
        pub(super) title: RefCell<Option<String>>,
        pub(super) subtitle: RefCell<Option<String>>,

        pub(super) primary_icon: RefCell<Option<gdk::Paintable>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalSearchHit {
        const NAME: &'static str = "GcalSearchHit";
        type Type = super::GcalSearchHit;
        type ParentType = glib::Object;
        type Class = super::GcalSearchHitClass;

        fn class_init(klass: &mut Self::Class) {
            // gcal_search_hit_real_*
            klass.activate = Some(|_, _| {});
            klass.get_priority = Some(|_| 0);
            klass.compare = Some(|_, _| 0);
        }
    }

    impl ObjectImpl for GcalSearchHit {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecString::builder("id")
                        .nick("Id")
                        .blurb("The suggestion identifier")
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecString::builder("title")
                        .nick("Title")
                        .blurb("The title of the suggestion")
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecString::builder("subtitle")
                        .nick("Subtitle")
                        .blurb("The subtitle of the suggestion")
                        .explicit_notify()
                        .build(),
                    // Read-only in C too, although it has a public setter.
                    glib::ParamSpecObject::builder::<gdk::Paintable>("primary-icon")
                        .nick("Primary icon")
                        .blurb("The primary icon for the suggestion")
                        .read_only()
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "id" => self.id.borrow().to_value(),
                "title" => self.title.borrow().to_value(),
                "subtitle" => self.subtitle.borrow().to_value(),
                "primary-icon" => self.primary_icon.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            let value = value.get::<Option<&str>>().unwrap();
            match pspec.name() {
                "id" => self.set_string(&self.id, value, "id"),
                "title" => self.set_string(&self.title, value, "title"),
                "subtitle" => self.set_string(&self.subtitle, value, "subtitle"),
                _ => unreachable!(),
            }
        }
    }

    impl GcalSearchHit {
        pub(super) fn set_string(&self, field: &RefCell<Option<String>>, value: Option<&str>, property: &str) {
            if field.borrow().as_deref() != value {
                field.replace(value.map(str::to_owned));
                self.obj().notify(property);
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalSearchHit(ObjectSubclass<imp::GcalSearchHit>);
}

impl GcalSearchHit {
    pub fn new() -> GcalSearchHit {
        glib::Object::new()
    }
}

impl Default for GcalSearchHit {
    fn default() -> Self {
        Self::new()
    }
}

pub trait GcalSearchHitExt: IsA<GcalSearchHit> + 'static {
    fn id(&self) -> Option<glib::GString> {
        self.upcast_ref::<GcalSearchHit>().imp().id.borrow().as_deref().map(Into::into)
    }

    fn set_id(&self, id: Option<&str>) {
        let imp = self.upcast_ref::<GcalSearchHit>().imp();
        imp.set_string(&imp.id, id, "id");
    }

    fn title(&self) -> Option<glib::GString> {
        self.upcast_ref::<GcalSearchHit>().imp().title.borrow().as_deref().map(Into::into)
    }

    fn set_title(&self, title: Option<&str>) {
        let imp = self.upcast_ref::<GcalSearchHit>().imp();
        imp.set_string(&imp.title, title, "title");
    }

    fn subtitle(&self) -> Option<glib::GString> {
        self.upcast_ref::<GcalSearchHit>().imp().subtitle.borrow().as_deref().map(Into::into)
    }

    fn set_subtitle(&self, subtitle: Option<&str>) {
        let imp = self.upcast_ref::<GcalSearchHit>().imp();
        imp.set_string(&imp.subtitle, subtitle, "subtitle");
    }

    fn primary_icon(&self) -> Option<gdk::Paintable> {
        self.upcast_ref::<GcalSearchHit>().imp().primary_icon.borrow().clone()
    }

    fn set_primary_icon(&self, paintable: Option<&impl IsA<gdk::Paintable>>) {
        let obj = self.upcast_ref::<GcalSearchHit>();
        let paintable = paintable.map(|p| p.upcast_ref::<gdk::Paintable>().clone());

        if *obj.imp().primary_icon.borrow() != paintable {
            obj.imp().primary_icon.replace(paintable);
            obj.notify("primary-icon");
        }
    }

    fn activate(&self, for_widget: &impl IsA<gtk::Widget>) {
        let obj = self.upcast_ref::<GcalSearchHit>();
        let klass: &GcalSearchHitClass = obj.class().as_ref();
        let activate = klass.activate.expect("GcalSearchHit::activate");
        activate(obj, for_widget.upcast_ref());
    }

    fn priority(&self) -> i32 {
        let obj = self.upcast_ref::<GcalSearchHit>();
        let klass: &GcalSearchHitClass = obj.class().as_ref();
        let get_priority = klass.get_priority.expect("GcalSearchHit::get_priority");
        get_priority(obj)
    }

    fn compare(&self, b: &impl IsA<GcalSearchHit>) -> i32 {
        let obj = self.upcast_ref::<GcalSearchHit>();
        let klass: &GcalSearchHitClass = obj.class().as_ref();
        let compare = klass.compare.expect("GcalSearchHit::compare");
        compare(obj, b.upcast_ref())
    }
}

impl<O: IsA<GcalSearchHit>> GcalSearchHitExt for O {}

pub trait GcalSearchHitImpl: ObjectImpl + ObjectSubclass<Type: IsA<GcalSearchHit>> {
    fn activate(&self, for_widget: &gtk::Widget) {
        self.parent_activate(for_widget)
    }

    fn priority(&self) -> i32 {
        self.parent_priority()
    }

    fn compare(&self, b: &GcalSearchHit) -> i32 {
        self.parent_compare(b)
    }
}

pub trait GcalSearchHitImplExt: GcalSearchHitImpl {
    fn parent_activate(&self, for_widget: &gtk::Widget) {
        if let Some(f) = parent_class::<Self>().activate {
            f(self.obj().upcast_ref(), for_widget)
        }
    }

    fn parent_priority(&self) -> i32 {
        parent_class::<Self>().get_priority.map_or(0, |f| f(self.obj().upcast_ref()))
    }

    fn parent_compare(&self, b: &GcalSearchHit) -> i32 {
        parent_class::<Self>().compare.map_or(0, |f| f(self.obj().upcast_ref(), b))
    }
}

impl<T: GcalSearchHitImpl> GcalSearchHitImplExt for T {}

fn parent_class<T: GcalSearchHitImpl>() -> &'static GcalSearchHitClass {
    // SAFETY: every parent of a GcalSearchHit subclass has a GcalSearchHitClass prefix,
    // and class structs live for the whole process.
    unsafe { &*(T::type_data().as_ref().parent_class() as *const GcalSearchHitClass) }
}

unsafe impl<T: GcalSearchHitImpl> IsSubclassable<T> for GcalSearchHit {
    fn class_init(class: &mut glib::Class<Self>) {
        Self::parent_class_init::<T>(class);
        let klass = class.as_mut();
        klass.activate = Some(activate_trampoline::<T>);
        klass.get_priority = Some(priority_trampoline::<T>);
        klass.compare = Some(compare_trampoline::<T>);
    }
}

fn activate_trampoline<T: GcalSearchHitImpl>(obj: &GcalSearchHit, for_widget: &gtk::Widget) {
    // SAFETY: the vfunc is only installed in the class of `T::Type`.
    unsafe { obj.unsafe_cast_ref::<T::Type>() }.imp().activate(for_widget)
}

fn priority_trampoline<T: GcalSearchHitImpl>(obj: &GcalSearchHit) -> i32 {
    // SAFETY: as above.
    unsafe { obj.unsafe_cast_ref::<T::Type>() }.imp().priority()
}

fn compare_trampoline<T: GcalSearchHitImpl>(a: &GcalSearchHit, b: &GcalSearchHit) -> i32 {
    // SAFETY: as above.
    unsafe { a.unsafe_cast_ref::<T::Type>() }.imp().compare(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn search_hit_defaults() {
        crate::testing::init();

        let hit = GcalSearchHit::new();

        assert!(hit.id().is_none());
        assert!(hit.title().is_none());
        assert!(hit.subtitle().is_none());
        assert!(hit.primary_icon().is_none());
        assert_eq!(hit.priority(), 0);
        assert_eq!(hit.compare(&GcalSearchHit::new()), 0);
    }

    #[test]
    fn search_hit_properties_notify_on_change() {
        crate::testing::init();

        let hit = GcalSearchHit::new();
        let notified = Rc::new(Cell::new(0));
        hit.connect_notify_local(None, {
            let notified = notified.clone();
            move |_, _| notified.set(notified.get() + 1)
        });

        hit.set_id(Some("uid"));
        hit.set_title(Some("Title"));
        hit.set_subtitle(Some("Subtitle"));
        assert_eq!(notified.get(), 3);
        assert_eq!(hit.id().as_deref(), Some("uid"));
        assert_eq!(hit.title().as_deref(), Some("Title"));
        assert_eq!(hit.subtitle().as_deref(), Some("Subtitle"));

        // Same values: no notification
        hit.set_id(Some("uid"));
        hit.set_title(Some("Title"));
        hit.set_subtitle(Some("Subtitle"));
        hit.set_primary_icon(None::<&gdk::Paintable>);
        assert_eq!(notified.get(), 3);

        hit.set_property("title", "Other");
        assert_eq!(notified.get(), 4);
        assert_eq!(hit.property::<Option<String>>("title").as_deref(), Some("Other"));

        hit.set_subtitle(None);
        assert_eq!(notified.get(), 5);
        assert!(hit.subtitle().is_none());

        assert!(!hit.find_property("primary-icon").unwrap().flags().contains(glib::ParamFlags::WRITABLE));
    }
}
