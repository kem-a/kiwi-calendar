// gcal-event-editor-section.c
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

//! An abstract class representing a section for an event editor dialog.
//!
//! Subclasses must implement [`GcalEventEditorSectionImpl::event_set_cb`] to update widgets, and
//! should call [`GcalEventEditorSectionExt::event`] to propagate changes.

use adw::prelude::*;
use adw::subclass::prelude::*;
use std::cell::RefCell;
use std::sync::OnceLock;

use crate::core::event::GcalEvent;

/// Class struct with the `GcalEventEditorSectionClass` vfuncs.
#[repr(C)]
pub struct GcalEventEditorSectionClass {
    pub parent_class: adw::ffi::AdwPreferencesGroupClass,
    pub event_set_cb: Option<fn(&GcalEventEditorSection, Option<&GcalEvent>)>,
}

unsafe impl ClassStruct for GcalEventEditorSectionClass {
    type Type = imp::GcalEventEditorSection;
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalEventEditorSection {
        pub(super) dialog: RefCell<Option<gtk::Widget>>,
        // The dialog's "notify::event" handler.
        pub(super) event_handler: RefCell<Option<glib::SignalHandlerId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalEventEditorSection {
        const NAME: &'static str = "GcalEventEditorSection";
        const ABSTRACT: bool = true;
        type Type = super::GcalEventEditorSection;
        type ParentType = adw::PreferencesGroup;
        type Class = super::GcalEventEditorSectionClass;

        fn class_init(klass: &mut Self::Class) {
            klass.event_set_cb = None;
        }
    }

    impl GcalEventEditorSection {
        /*
         * Callbacks
         */

        pub(super) fn on_event_set_cb(&self) {
            let obj = self.obj();
            let event = obj.event();

            let event_set_cb = obj.class().as_ref().event_set_cb.expect("event_set_cb is set");
            event_set_cb(&obj, event.as_ref());

            obj.notify("event");
        }
    }

    impl ObjectImpl for GcalEventEditorSection {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The event editor dialog.
                    //
                    // The dialog must have the `event` property.
                    // Each time `event` is set, event_set_cb is invoked.
                    glib::ParamSpecObject::builder::<gtk::Widget>("dialog").explicit_notify().build(),
                    // The #GcalEvent being edited.
                    glib::ParamSpecObject::builder::<GcalEvent>("event").read_only().explicit_notify().build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "dialog" => self.obj().dialog().to_value(),
                "event" => self.obj().event().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "dialog" => {
                    let dialog = value.get::<Option<gtk::Widget>>().expect("a GtkWidget");
                    self.obj().set_dialog(dialog.as_ref());
                }
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            assert!(self.obj().class().as_ref().event_set_cb.is_some());

            self.parent_constructed();
        }

        fn dispose(&self) {
            self.obj().set_dialog(None::<&gtk::Widget>);
        }
    }

    impl WidgetImpl for GcalEventEditorSection {}
    impl PreferencesGroupImpl for GcalEventEditorSection {}
}

glib::wrapper! {
    pub struct GcalEventEditorSection(ObjectSubclass<imp::GcalEventEditorSection>)
        @extends adw::PreferencesGroup, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

pub trait GcalEventEditorSectionExt: IsA<GcalEventEditorSection> + 'static {
    /// The event that is currently being edited (the dialog's "event"), or `None`.
    fn event(&self) -> Option<GcalEvent> {
        let dialog = self.upcast_ref::<GcalEventEditorSection>().imp().dialog.borrow().clone();

        // C calls g_object_get() on a NULL dialog with a critical.
        dialog.and_then(|dialog| dialog.property::<Option<GcalEvent>>("event"))
    }

    fn dialog(&self) -> Option<gtk::Widget> {
        self.upcast_ref::<GcalEventEditorSection>().imp().dialog.borrow().clone()
    }

    /// The dialog must have an `event` property; each change calls `event_set_cb`.
    fn set_dialog(&self, dialog: Option<&impl IsA<gtk::Widget>>) {
        let section = self.upcast_ref::<GcalEventEditorSection>();
        let imp = section.imp();
        let dialog = dialog.map(|dialog| dialog.as_ref().clone());

        if *imp.dialog.borrow() == dialog {
            return;
        }

        let old_dialog = imp.dialog.take();
        let old_handler = imp.event_handler.take();
        if let (Some(old_dialog), Some(old_handler)) = (old_dialog, old_handler) {
            old_dialog.disconnect(old_handler);
        }

        if let Some(dialog) = &dialog {
            // g_signal_connect_object (..., self, G_CONNECT_SWAPPED)
            let handler = dialog.connect_notify_local(
                Some("event"),
                glib::clone!(
                    #[weak]
                    section,
                    move |_, _| section.imp().on_event_set_cb()
                ),
            );
            imp.event_handler.replace(Some(handler));
        }

        imp.dialog.replace(dialog);

        section.notify("dialog");
    }
}

impl<O: IsA<GcalEventEditorSection>> GcalEventEditorSectionExt for O {}

/// The C base class leaves `event_set_cb` NULL and asserts subclasses set it,
/// so it is a required method here.
pub trait GcalEventEditorSectionImpl:
    PreferencesGroupImpl + ObjectSubclass<Type: IsA<GcalEventEditorSection>>
{
    /// Invoked when a new event has been set; update the children to reflect it.
    fn event_set_cb(&self, event: Option<&GcalEvent>);
}

unsafe impl<T: GcalEventEditorSectionImpl> IsSubclassable<T> for GcalEventEditorSection {
    fn class_init(class: &mut glib::Class<Self>) {
        Self::parent_class_init::<T>(class);
        class.as_mut().event_set_cb = Some(event_set_cb_trampoline::<T>);
    }
}

fn event_set_cb_trampoline<T: GcalEventEditorSectionImpl>(obj: &GcalEventEditorSection, event: Option<&GcalEvent>) {
    // SAFETY: the vfunc is only installed in the class of `T::Type`.
    unsafe { obj.unsafe_cast_ref::<T::Type>() }.imp().event_set_cb(event)
}
