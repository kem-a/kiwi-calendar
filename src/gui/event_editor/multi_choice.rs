// gcal-multi-choice.c
//
// GTK - The GIMP Toolkit
//
// Copyright (C) 2015 Red Hat, Inc.
//
// This library is free software; you can redistribute it and/or
// modify it under the terms of the GNU Lesser General Public
// License as published by the Free Software Foundation; either
// version 2 of the License, or (at your option) any later version.
//
// This library is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
// Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public
// License along with this library. If not, see <http://www.gnu.org/licenses/>.

// gcal-multi-choice.h also declares gcal_multi_choice_set_choices, which C never defines.

use gtk::gdk;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use glib::subclass::Signal;
use glib::translate::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;

use crate::gui::common::stack_label::GcalStackLabel;
use crate::utils::utils::gcal_util_create_activate_signal_and_shortcuts;

// GtkPopoverBin is GTK 4.22; the gtk4 crate only exposes it with its `v4_22` feature.
mod ffi {
    use gtk::ffi::GtkWidget;

    #[link(name = "gtk-4")]
    unsafe extern "C" {
        pub fn gtk_popover_bin_get_popover(popover_bin: *mut GtkWidget) -> *mut GtkWidget;
        pub fn gtk_popover_bin_set_popover(popover_bin: *mut GtkWidget, popover: *mut GtkWidget);
        pub fn gtk_popover_bin_popup(popover_bin: *mut GtkWidget);
    }
}

/// `WRAP (value, min, max)`.
fn wrap(value: i32, min: i32, max: i32) -> i32 {
    (((value - min) % (max + 1 - min)) + (max + 1 - min)) % (max + 1 - min) + min
}

type FormatCallback = Rc<dyn Fn(&GcalMultiChoice, i32) -> String>;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-multi-choice.ui")]
    pub struct GcalMultiChoice {
        #[template_child]
        pub(super) down_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) button: TemplateChild<adw::Bin>,
        #[template_child]
        pub(super) up_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) label: TemplateChild<GcalStackLabel>,
        // A GtkPopoverBin.
        #[template_child]
        pub(super) popover_bin: TemplateChild<gtk::Widget>,

        pub(super) value: Cell<i32>,
        pub(super) min_value: Cell<i32>,
        pub(super) max_value: Cell<i32>,
        pub(super) category: RefCell<Option<String>>,
        pub(super) previous_button_tooltip: RefCell<Option<String>>,
        pub(super) next_button_tooltip: RefCell<Option<String>>,

        pub(super) string_list: RefCell<Option<gtk::StringList>>,

        pub(super) format_cb: RefCell<Option<FormatCallback>>,
        pub(super) prev_cb: Cell<Option<fn(i32) -> i32>>,
        pub(super) next_cb: Cell<Option<fn(i32) -> i32>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalMultiChoice {
        const NAME: &'static str = "GcalMultiChoice";
        type Type = super::GcalMultiChoice;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::AccessibleRange,);

        fn class_init(klass: &mut Self::Class) {
            GcalStackLabel::ensure_type();

            klass.install_action("multi-choice.up", None, |obj, _, _| obj.imp().up_action_activated());
            klass.install_action("multi-choice.down", None, |obj, _, _| obj.imp().down_action_activated());

            klass.add_binding_action(gdk::Key::Up, gdk::ModifierType::empty(), "multi-choice.up");
            klass.add_binding_action(gdk::Key::Down, gdk::ModifierType::empty(), "multi-choice.down");

            // Registers "activate"; do not declare it in signals().
            gcal_util_create_activate_signal_and_shortcuts(klass);

            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("navigator");

            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalMultiChoice {
        #[template_callback]
        fn on_gesture_click_released(&self, _n_press: i32, x: f64, y: f64, gesture: &gtk::GestureClick) {
            let obj = self.obj();

            if obj.contains(x, y) {
                if !obj.grab_focus() {
                    unreachable!();
                }

                obj.activate();
            }

            gesture.set_state(gtk::EventSequenceState::None);
        }

        // Also the state_flags_changed vfunc of the multi choice.
        #[template_callback]
        pub(super) fn gcal_multi_choice_state_flags_changed(&self) {
            let obj = self.obj();

            if let Some(popover) = self.popover_bin_popover() {
                if popover.is_mapped() {
                    self.button.set_state_flags(gtk::StateFlags::CHECKED, false);
                } else {
                    self.button.unset_state_flags(gtk::StateFlags::CHECKED);
                }
            } else {
                self.button.set_state_flags(gtk::StateFlags::NORMAL, true);
            }

            let state_flags = obj.state_flags();
            if state_flags.contains(gtk::StateFlags::FOCUSED) {
                obj.set_state_flags(gtk::StateFlags::FOCUS_VISIBLE, false);
            }
        }
    }

    impl GcalMultiChoice {
        /*
         * GtkPopoverBin
         */

        pub(super) fn popover_bin_popover(&self) -> Option<gtk::Widget> {
            // SAFETY: popover_bin is the template's GtkPopoverBin.
            unsafe { from_glib_none(ffi::gtk_popover_bin_get_popover(self.popover_bin.to_glib_none().0)) }
        }

        fn popover_bin_set_popover(&self, popover: Option<&gtk::Widget>) {
            // SAFETY: popover_bin is the template's GtkPopoverBin.
            unsafe { ffi::gtk_popover_bin_set_popover(self.popover_bin.to_glib_none().0, popover.to_glib_none().0) }
        }

        fn popover_bin_popup(&self) {
            // SAFETY: popover_bin is the template's GtkPopoverBin.
            unsafe { ffi::gtk_popover_bin_popup(self.popover_bin.to_glib_none().0) }
        }

        /*
         * Auxiliary methods
         */

        fn string_list_get_n_items(&self) -> u32 {
            self.string_list.borrow().as_ref().map_or(0, |list| list.n_items())
        }

        fn get_value_string(&self, value: i32) -> String {
            let format_cb = self.format_cb.borrow().clone();

            if let Some(format_cb) = format_cb {
                format_cb(&self.obj(), value)
            } else if 0 <= value && (value as u32) < self.string_list_get_n_items() {
                let string_list = self.string_list.borrow();
                string_list.as_ref().and_then(|list| list.string(value as u32)).map(String::from).unwrap_or_default()
            } else {
                format!("{value}")
            }
        }

        pub(super) fn apply_value(&self) {
            let text = self.get_value_string(self.value.get());

            self.label.set_label(&text);
            self.obj().update_property(&[gtk::accessible::Property::ValueText(&text)]);
        }

        fn action_activated(&self, value: i32) {
            let obj = self.obj();

            let wrapped_value = wrap(value, self.min_value.get(), self.max_value.get());

            obj.set_value(wrapped_value);

            if wrapped_value != value {
                obj.emit_by_name::<()>("wrapped", &[]);
            }

            obj.grab_focus();

            obj.emit_by_name::<()>("user-changed", &[]);
        }

        fn up_action_activated(&self) {
            let current = self.value.get();
            let value = match self.next_cb.get() {
                Some(next_cb) => next_cb(current),
                None => current + 1,
            };
            assert!(value > current, "assertion failed (value > self->value): ({value} > {current})");

            self.action_activated(value);
        }

        fn down_action_activated(&self) {
            let current = self.value.get();
            let value = match self.prev_cb.get() {
                Some(prev_cb) => prev_cb(current),
                None => current - 1,
            };
            assert!(value < current, "assertion failed (value < self->value): ({value} < {current})");

            self.action_activated(value);
        }

        pub(super) fn update_sensitivity(&self) {
            let obj = self.obj();
            let popover = self.popover_bin_popover();

            self.button.set_can_target(popover.is_some());

            obj.update_property(&[gtk::accessible::Property::HasPopup(popover.is_some())]);

            if let Some(popover) = popover {
                obj.update_relation(&[gtk::accessible::Relation::Controls(&[popover.upcast_ref()])]);
            } else {
                obj.reset_relation(gtk::AccessibleRelation::Controls);
            }
        }

        fn on_widget_activated(&self) {
            let obj = self.obj();

            if self.popover_bin_popover().is_some() {
                self.popover_bin_popup();
                obj.update_state(&[gtk::accessible::State::Expanded(Some(true))]);
            } else {
                obj.reset_state(gtk::AccessibleState::Expanded);
            }
        }

        pub(super) fn set_string_list(&self, string_list: Option<&gtk::StringList>) {
            if self.string_list.borrow().as_ref() == string_list {
                return;
            }

            self.string_list.replace(string_list.cloned());

            if let Some(string_list) = string_list {
                self.label.compute_labels(string_list);
            }

            self.obj().notify("string-list");
        }

        pub(super) fn set_popover(&self, popover: Option<&gtk::Widget>) {
            assert!(popover.is_none_or(|popover| popover.is::<gtk::Popover>()));

            if self.popover_bin_popover().as_ref() == popover {
                return;
            }

            self.popover_bin_set_popover(popover);

            self.update_sensitivity();

            self.obj().notify("popover");
        }
    }

    impl ObjectImpl for GcalMultiChoice {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The current value.
                    glib::ParamSpecInt::builder("value")
                        .minimum(i32::MIN)
                        .maximum(i32::MAX)
                        .default_value(0)
                        .explicit_notify()
                        .build(),
                    // The minimum value.
                    glib::ParamSpecInt::builder("min-value")
                        .minimum(i32::MIN)
                        .maximum(i32::MAX)
                        .default_value(0)
                        .explicit_notify()
                        .build(),
                    // The maximum value.
                    glib::ParamSpecInt::builder("max-value")
                        .minimum(i32::MIN)
                        .maximum(i32::MAX)
                        .default_value(0)
                        .explicit_notify()
                        .build(),
                    // The string list.
                    glib::ParamSpecObject::builder::<gtk::StringList>("string-list")
                        .explicit_notify()
                        .build(),
                    // The popover widget.
                    glib::ParamSpecObject::builder::<gtk::Popover>("popover").explicit_notify().build(),
                    // The category representing this GcalMultiChoice.
                    glib::ParamSpecString::builder("category")
                        .default_value(Some(""))
                        .explicit_notify()
                        .build(),
                    // The tooltip text of the previous button.
                    glib::ParamSpecString::builder("previous-button-tooltip")
                        .explicit_notify()
                        .build(),
                    // The tooltip text of the next button.
                    glib::ParamSpecString::builder("next-button-tooltip")
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    // Emitted when the value wraps
                    Signal::builder("wrapped").run_last().build(),
                    // Emitted when the user explicitly changes the value using up and down buttons.
                    Signal::builder("user-changed").run_last().build(),
                ]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            let obj = self.obj();

            match pspec.name() {
                "value" => obj.set_value(value.get().unwrap()),
                "min-value" => obj.set_min_value(value.get().unwrap()),
                "max-value" => obj.set_max_value(value.get().unwrap()),
                "string-list" => self.set_string_list(value.get::<Option<gtk::StringList>>().unwrap().as_ref()),
                "popover" => self.set_popover(value.get::<Option<gtk::Widget>>().unwrap().as_ref()),
                "category" => obj.set_category(value.get().unwrap()),
                "previous-button-tooltip" => obj.set_previous_button_tooltip(value.get().unwrap()),
                "next-button-tooltip" => obj.set_next_button_tooltip(value.get().unwrap()),
                _ => unreachable!(),
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            let obj = self.obj();

            match pspec.name() {
                "value" => obj.value().to_value(),
                "min-value" => obj.min_value().to_value(),
                "max-value" => obj.max_value().to_value(),
                "string-list" => obj.string_list().to_value(),
                "popover" => obj.popover().to_value(),
                "category" => obj.category().to_value(),
                "previous-button-tooltip" => obj.previous_button_tooltip().to_value(),
                "next-button-tooltip" => obj.next_button_tooltip().to_value(),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            self.update_sensitivity();

            self.obj().connect_activate(|obj| obj.imp().on_widget_activated());
        }

        fn dispose(&self) {
            self.popover_bin.unparent();

            self.string_list.replace(None);

            self.category.replace(None);
            self.previous_button_tooltip.replace(None);
            self.next_button_tooltip.replace(None);

            self.format_cb.replace(None);

            self.dispose_template();
        }
    }

    impl WidgetImpl for GcalMultiChoice {
        // C does not chain up (GtkWidget's handler is empty).
        fn state_flags_changed(&self, _previous_state_flags: &gtk::StateFlags) {
            self.gcal_multi_choice_state_flags_changed();
        }
    }

    impl AccessibleImpl for GcalMultiChoice {}

    impl AccessibleRangeImpl for GcalMultiChoice {
        fn set_current_value(&self, value: f64) -> bool {
            self.obj().set_value(value as i32);
            true
        }
    }
}

glib::wrapper! {
    pub struct GcalMultiChoice(ObjectSubclass<imp::GcalMultiChoice>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::AccessibleRange, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalMultiChoice {
    pub fn new() -> GcalMultiChoice {
        glib::Object::new()
    }

    pub fn value(&self) -> i32 {
        self.imp().value.get()
    }

    pub fn set_value(&self, value: i32) {
        let imp = self.imp();

        // CLAMP: unlike i32::clamp, no panic while min > max.
        let (min_value, max_value) = (imp.min_value.get(), imp.max_value.get());
        let value = if value > max_value {
            max_value
        } else if value < min_value {
            min_value
        } else {
            value
        };

        if imp.value.get() == value {
            return;
        }

        imp.value.set(value);

        imp.apply_value();

        self.update_property(&[gtk::accessible::Property::ValueNow(value as f64)]);

        self.notify("value");
    }

    pub fn min_value(&self) -> i32 {
        self.imp().min_value.get()
    }

    pub fn set_min_value(&self, min_value: i32) {
        let imp = self.imp();

        if imp.min_value.get() == min_value {
            return;
        }

        imp.min_value.set(min_value);

        self.update_property(&[gtk::accessible::Property::ValueMin(min_value as f64)]);

        self.notify("min-value");
    }

    pub fn max_value(&self) -> i32 {
        self.imp().max_value.get()
    }

    pub fn set_max_value(&self, max_value: i32) {
        let imp = self.imp();

        if imp.max_value.get() == max_value {
            return;
        }

        imp.max_value.set(max_value);

        self.update_property(&[gtk::accessible::Property::ValueMax(max_value as f64)]);

        self.notify("max-value");
    }

    pub fn popover(&self) -> Option<gtk::Popover> {
        self.imp().popover_bin_popover().and_downcast()
    }

    pub fn set_popover(&self, popover: Option<&gtk::Popover>) {
        self.imp().set_popover(popover.map(|popover| popover.upcast_ref()));
    }

    /// Empty string when unset.
    pub fn category(&self) -> glib::GString {
        self.imp().category.borrow().as_deref().unwrap_or("").into()
    }

    pub fn set_category(&self, category: Option<&str>) {
        let imp = self.imp();

        if imp.category.borrow().as_deref() == category {
            return;
        }

        imp.category.replace(Some(category.unwrap_or("").to_owned()));

        self.update_property(&[gtk::accessible::Property::Label(category.unwrap_or(""))]);

        self.notify("category");
    }

    pub fn previous_button_tooltip(&self) -> Option<glib::GString> {
        self.imp().previous_button_tooltip.borrow().as_deref().map(Into::into)
    }

    pub fn set_previous_button_tooltip(&self, previous_button_tooltip: Option<&str>) {
        let imp = self.imp();

        if imp.previous_button_tooltip.borrow().as_deref() == previous_button_tooltip {
            return;
        }

        imp.previous_button_tooltip.replace(previous_button_tooltip.map(str::to_owned));

        self.notify("previous-button-tooltip");
    }

    pub fn next_button_tooltip(&self) -> Option<glib::GString> {
        self.imp().next_button_tooltip.borrow().as_deref().map(Into::into)
    }

    pub fn set_next_button_tooltip(&self, next_button_tooltip: Option<&str>) {
        let imp = self.imp();

        if imp.next_button_tooltip.borrow().as_deref() == next_button_tooltip {
            return;
        }

        imp.next_button_tooltip.replace(next_button_tooltip.map(str::to_owned));

        self.notify("next-button-tooltip");
    }

    /// The labels for each value; `None` until set.
    pub fn string_list(&self) -> Option<gtk::StringList> {
        self.imp().string_list.borrow().clone()
    }

    pub fn set_string_list(&self, string_list: &gtk::StringList) {
        self.imp().set_string_list(Some(string_list));
    }

    /// Formats the label for a value; replaces the previous callback.
    pub fn set_format_callback<F: Fn(&GcalMultiChoice, i32) -> String + 'static>(&self, callback: F) {
        let imp = self.imp();

        imp.format_cb.replace(Some(Rc::new(callback)));

        imp.apply_value();
    }

    /// Value of the previous/next button for a value (`GcalMultiChoiceValueCallback`).
    pub fn set_value_callbacks(&self, prev_cb: fn(i32) -> i32, next_cb: fn(i32) -> i32) {
        let imp = self.imp();

        imp.prev_cb.set(Some(prev_cb));
        imp.next_cb.set(Some(next_cb));
    }

    /// "wrapped": the value wrapped around past min or max.
    pub fn connect_wrapped<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("wrapped", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }

    /// "user-changed": the user changed the value with the buttons.
    pub fn connect_user_changed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("user-changed", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }

    /// "activate" is created by `gcal_util_create_activate_signal_and_shortcuts`.
    pub fn connect_activate<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("activate", false, move |args| {
            f(&args[0].get::<Self>().unwrap());
            None
        })
    }
}

impl Default for GcalMultiChoice {
    fn default() -> Self {
        Self::new()
    }
}
