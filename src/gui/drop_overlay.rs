// gcal-drop-overlay.c
//
// Copyright 2024 Diego Iván <diegoivan.mae@gmail.com>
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

// A drop overlay widget, based on Loupe's LpDragOverlay
// https://gitlab.gnome.org/GNOME/loupe/-/blob/692997ff0ee10ea187469c9da328010e1733dd6f/src/widgets/drag_overlay.rs

use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::Duration;

use adw::prelude::*;
use adw::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalDropOverlay {
        pub(super) overlay: gtk::Overlay,
        pub(super) revealer: gtk::Revealer,
        pub(super) drop_target: RefCell<Option<gtk::DropTarget>>,
        pub(super) drop_target_handler: RefCell<Option<glib::SignalHandlerId>>,

        pub(super) hide_timeout_id: RefCell<Option<glib::SourceId>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalDropOverlay {
        const NAME: &'static str = "GcalDropOverlay";
        type Type = super::GcalDropOverlay;
        type ParentType = adw::Bin;
    }

    impl ObjectImpl for GcalDropOverlay {
        // "child" shadows AdwBin:child and is the overlay's child.
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecObject::builder::<gtk::Widget>("child").build(),
                    glib::ParamSpecObject::builder::<gtk::Widget>("overlayed").build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "child" => self.overlay.child().to_value(),
                "overlayed" => self.revealer.child().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "child" => self.overlay.set_child(value.get::<Option<gtk::Widget>>().unwrap().as_ref()),
                "overlayed" => self.revealer.set_child(value.get::<Option<gtk::Widget>>().unwrap().as_ref()),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            self.overlay.add_overlay(&self.revealer);
            self.revealer.set_visible(false);
            self.revealer.set_can_target(false);
            self.revealer.set_transition_type(gtk::RevealerTransitionType::Crossfade);
            self.revealer.set_reveal_child(false);

            self.obj().upcast_ref::<adw::Bin>().set_child(Some(&self.overlay));
        }

        fn dispose(&self) {
            self.drop_target.replace(None);
            if let Some(id) = self.hide_timeout_id.take() {
                id.remove();
            }
        }
    }

    impl WidgetImpl for GcalDropOverlay {}
    impl BinImpl for GcalDropOverlay {}

    impl GcalDropOverlay {
        pub(super) fn on_current_drop_notify_cb(&self) {
            let Some(drop_target) = self.drop_target.borrow().clone() else {
                return;
            };
            let current_drop = drop_target.current_drop();

            if let Some(id) = self.hide_timeout_id.take() {
                id.remove();
            }

            if current_drop.is_some() {
                self.revealer.set_visible(true);
                self.revealer.set_reveal_child(true);
                if let Some(child) = self.overlay.child() {
                    child.add_css_class("blurred");
                }
            } else {
                // Hide the internal overlay only when the hide animations has been completed
                let duration = Duration::from_millis(self.revealer.transition_duration().into());
                let obj = self.obj();
                let id = glib::timeout_add_local(
                    duration,
                    glib::clone!(
                        #[weak]
                        obj,
                        #[upgrade_or]
                        glib::ControlFlow::Break,
                        move || {
                            let this = obj.imp();
                            this.revealer.set_visible(false);
                            this.hide_timeout_id.replace(None);
                            glib::ControlFlow::Break
                        }
                    ),
                );
                self.hide_timeout_id.replace(Some(id));

                self.revealer.set_reveal_child(false);
                if let Some(child) = self.overlay.child() {
                    child.remove_css_class("blurred");
                }
            }

            self.revealer.set_reveal_child(current_drop.is_some());
        }
    }
}

glib::wrapper! {
    pub struct GcalDropOverlay(ObjectSubclass<imp::GcalDropOverlay>)
        @extends adw::Bin, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalDropOverlay {
    pub fn set_drop_target(&self, drop_target: &gtk::DropTarget) {
        let imp = self.imp();

        if let (Some(old_drop_target), Some(handler)) = (imp.drop_target.take(), imp.drop_target_handler.take()) {
            old_drop_target.disconnect(handler);
        }

        imp.drop_target.replace(Some(drop_target.clone()));

        let handler = drop_target.connect_current_drop_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.imp().on_current_drop_notify_cb()
        ));
        imp.drop_target_handler.replace(Some(handler));
    }
}
