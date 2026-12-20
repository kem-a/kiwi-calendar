// gcal-month-cell.c
//
// Copyright (C) 2017 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use glib::subclass::Signal;
use glib::translate::FromGlib;

use crate::core::clock::GcalClock;
use crate::i18n::gettext;
use crate::utils::date_time_utils::gcal_date_time_compare_date;
use crate::utils::utils::{
    gcal_default_application, gcal_util_create_activate_signal_and_shortcuts, gcal_util_is_workday, GCAL_N_WEEKDAYS,
};
use crate::weather::weather_info::GcalWeatherInfo;
use crate::weather::weather_service::GcalWeatherService;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/views/gcal-month-cell.ui")]
    pub struct GcalMonthCell {
        pub(super) date: RefCell<Option<glib::DateTime>>,
        pub(super) n_overflow: Cell<u32>,

        #[template_child]
        pub(super) breakpoint_narrow: TemplateChild<adw::Breakpoint>,

        #[template_child]
        pub(super) day_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) header_box: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) weather_icon: TemplateChild<gtk::Image>,
        #[template_child]
        pub(super) temp_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) breakpoint_bin: TemplateChild<adw::BreakpointBin>,

        #[template_child]
        pub(super) overflow_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) overflow_inscription: TemplateChild<gtk::Inscription>,
        #[template_child]
        pub(super) content_space: TemplateChild<gtk::Widget>,

        pub(super) selected: Cell<bool>,

        // C compares the unowned pointer; a reference keeps the comparison sound.
        pub(super) weather_info: RefCell<Option<GcalWeatherInfo>>,

        pub(super) icon_tooltip_binding: RefCell<Option<glib::Binding>>,

        // C looks the service up again in dispose; the default application may be gone then.
        pub(super) weather_service: OnceCell<GcalWeatherService>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalMonthCell {
        const NAME: &'static str = "GcalMonthCell";
        type Type = super::GcalMonthCell;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            // Registers "activate"; do not declare it in signals().
            gcal_util_create_activate_signal_and_shortcuts(klass);

            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("monthcell");

            klass.set_layout_manager_type::<gtk::BinLayout>();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalMonthCell {
        #[template_callback]
        fn overflow_button_clicked_cb(button: &gtk::Button, cell: &super::GcalMonthCell) {
            cell.emit_by_name::<()>("show-overflow", &[button.upcast_ref::<gtk::Widget>()]);
        }

        #[template_callback]
        fn on_motion_controller_motion_cb(
            cell: &super::GcalMonthCell,
            _x: f64,
            _y: f64,
            _controller: &gtk::EventControllerMotion,
        ) {
            let overflow_button_state_flags = cell.imp().overflow_button.state_flags();

            if overflow_button_state_flags.contains(gtk::StateFlags::PRELIGHT) {
                cell.add_css_class("overflow-hovered");
            } else {
                cell.remove_css_class("overflow-hovered");
            }
        }
    }

    impl GcalMonthCell {
        /*
         * Auxiliary methods
         */

        pub(super) fn update_style_flags(&self) {
            let obj = self.obj();

            // C logs criticals and goes on when the cell has no date yet (a row without range)
            let Some(date) = self.date.borrow().clone() else {
                return;
            };

            // Today
            let today = glib::DateTime::now_local().expect("current local time");

            if gcal_date_time_compare_date(Some(&date), Some(&today)) == 0 {
                obj.add_css_class("today");
            } else {
                obj.remove_css_class("today");
            }

            let weekday = date.day_of_week();
            if gcal_util_is_workday(weekday as u32) {
                obj.add_css_class("workday");
            } else {
                obj.remove_css_class("workday");
            }
        }

        pub(super) fn add_month_separators(&self) {
            let obj = self.obj();

            obj.remove_css_class("separator-top");
            obj.remove_css_class("separator-side");

            let day_of_month = self.date.borrow().as_ref().expect("GcalMonthCell has a date").day_of_month();
            if day_of_month > 1 && day_of_month <= GCAL_N_WEEKDAYS {
                obj.add_css_class("separator-top");
            } else if day_of_month == 1 {
                obj.add_css_class("separator-side");
                obj.add_css_class("separator-top");
            }
        }

        pub(super) fn update_weather(&self) {
            // C logs criticals and goes on when the cell has no date yet (a row without range)
            let Some(date_time) = self.date.borrow().clone() else {
                return;
            };
            let weather_service = self.weather_service.get().expect("set in constructed()");

            let day_of_month = date_time.day_of_month();

            // SAFETY: GDateTime months are 1 to 12, valid GDateMonth values.
            let month = unsafe { glib::DateMonth::from_glib(date_time.month()) };
            let date = glib::Date::from_dmy(day_of_month as u8, month, date_time.year() as u16).expect("a valid date");

            let weather_info = weather_service.weather_info_for_date(&date);

            if *self.weather_info.borrow() == weather_info {
                return;
            }

            self.weather_info.replace(weather_info.clone());

            if let Some(weather_info) = weather_info {
                let icon_name = weather_info.icon_name();
                let temp_str = weather_info.temperature();

                self.weather_icon.set_icon_name(Some(&icon_name));
                self.temp_label.set_text(&temp_str);

                // Use a short month name label to avoid conflicting with the weather forecast's labels
                if day_of_month == 1 {
                    let month_name = date_time.format("%b").unwrap_or_default();
                    self.day_label.set_text(&month_name);
                }
            } else {
                self.weather_icon.clear();
                self.temp_label.set_text("");

                // No risk of conflicting with the weather forecast labels in their absence, use the full month name label
                if day_of_month == 1 {
                    let month_name = date_time.format("%OB").unwrap_or_default();
                    self.day_label.set_text(&month_name);
                }
            }
        }

        /*
         * Callbacks
         */

        fn on_breakpoint_changed_cb(&self) {
            let current_breakpoint = self.breakpoint_bin.current_breakpoint();

            if current_breakpoint.as_ref() == Some(&*self.breakpoint_narrow) {
                let binding = self
                    .temp_label
                    .bind_property("label", &*self.weather_icon, "tooltip-text")
                    .sync_create()
                    .build();
                self.icon_tooltip_binding.replace(Some(binding));
            } else {
                if let Some(binding) = self.icon_tooltip_binding.take() {
                    binding.unbind();
                }
                self.weather_icon.set_tooltip_text(None);
            }
        }
    }

    impl ObjectImpl for GcalMonthCell {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![Signal::builder("show-overflow").run_last().param_types([gtk::Widget::static_type()]).build()]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let context = gcal_default_application().context();

            let weak = obj.downgrade();
            self.breakpoint_bin.connect_current_breakpoint_notify(move |_| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().on_breakpoint_changed_cb();
                }
            });

            // g_signal_connect_object(): the closures are invalidated with the cell.
            let this: super::GcalMonthCell = (*obj).clone();
            context.clock().connect_closure(
                "day-changed",
                false,
                glib::closure_local!(
                    #[watch]
                    this,
                    move |_: GcalClock| this.imp().update_style_flags()
                ),
            );

            let weather_service = context.weather_service();

            weather_service.connect_closure(
                "weather-changed",
                false,
                glib::closure_local!(
                    #[watch]
                    this,
                    move |_: GcalWeatherService| this.imp().update_weather()
                ),
            );

            weather_service.hold();
            self.weather_service.set(weather_service).expect("constructed once");

            self.overflow_button.set_child_visible(false);
        }

        fn dispose(&self) {
            if let Some(weather_service) = self.weather_service.get() {
                weather_service.release();
            }

            self.date.replace(None);
            if let Some(breakpoint_bin) = self.breakpoint_bin.try_get() {
                breakpoint_bin.unparent();
            }
        }
    }

    impl WidgetImpl for GcalMonthCell {
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            let root_focus = self.obj().root().and_then(|root| root.focus());

            if root_focus.is_none() {
                return false;
            }

            self.parent_focus(direction)
        }
    }
}

glib::wrapper! {
    pub struct GcalMonthCell(ObjectSubclass<imp::GcalMonthCell>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

/// `get_parent_bin_height`: the height of `widget`'s AdwBin parent.
fn parent_bin_height(widget: &impl IsA<gtk::Widget>) -> i32 {
    let parent = widget.parent().expect("a template child with a parent");
    assert!(parent.is::<adw::Bin>());

    parent.height()
}

impl GcalMonthCell {
    pub fn new() -> GcalMonthCell {
        glib::Object::new()
    }

    /// `None` until `set_date` is called.
    pub fn date(&self) -> Option<glib::DateTime> {
        self.imp().date.borrow().clone()
    }

    pub fn set_date(&self, date: &glib::DateTime) {
        let imp = self.imp();

        let current = imp.date.borrow().clone();
        if current.is_some() && gcal_date_time_compare_date(current.as_ref(), Some(date)) == 0 {
            return;
        }

        imp.date.replace(Some(date.clone()));
        let day_of_month = date.day_of_month();

        imp.update_style_flags();
        imp.add_month_separators();

        if day_of_month == 1 {
            let month_name = date.format("%OB").unwrap_or_default();
            imp.day_label.set_text(&month_name);
            imp.day_label.add_css_class("first-day");
        } else {
            let date_number = day_of_month.to_string();
            imp.day_label.set_text(&date_number);
            imp.day_label.remove_css_class("first-day");
        }

        // Translators: %e is the day as a number, %B is the month name, and %Y is the year.
        // More formats can be found on the doc:
        // https://docs.gtk.org/glib/method.DateTime.format.html
        let accessible_label = date.format(&gettext("%e %B %Y")).unwrap_or_default();
        self.update_property(&[gtk::accessible::Property::Label(&accessible_label)]);

        imp.update_weather();
    }

    /// Number of hidden events. Shadows `WidgetExt::overflow` (a `gtk::Overflow`).
    pub fn overflow(&self) -> u32 {
        self.imp().n_overflow.get()
    }

    /// Shadows `WidgetExt::set_overflow`.
    pub fn set_overflow(&self, n_overflow: u32) {
        let imp = self.imp();

        if imp.n_overflow.get() == n_overflow {
            return;
        }

        imp.n_overflow.set(n_overflow);

        imp.overflow_button.set_child_visible(n_overflow > 0);

        if n_overflow > 0 {
            let text = format!("+{}", n_overflow as i32);
            imp.overflow_inscription.set_text(Some(&text));
        } else {
            imp.overflow_inscription.set_text(Some(""));
        }
    }

    pub fn content_space(&self) -> i32 {
        self.imp().content_space.height()
    }

    pub fn header_height(&self) -> i32 {
        parent_bin_height(&*self.imp().header_box)
    }

    pub fn overflow_height(&self) -> i32 {
        parent_bin_height(&*self.imp().overflow_button)
    }

    pub fn selected(&self) -> bool {
        self.imp().selected.get()
    }

    pub fn set_selected(&self, selected: bool) {
        let imp = self.imp();

        if imp.selected.get() == selected {
            return;
        }

        imp.selected.set(selected);
        self.update_state(&[gtk::accessible::State::Selected(Some(selected))]);

        // Update style context state
        let mut flags = self.state_flags();

        if selected {
            flags |= gtk::StateFlags::SELECTED;
        } else {
            flags &= !gtk::StateFlags::SELECTED;
        }

        self.set_state_flags(flags, true);

        self.queue_resize();
    }

    pub fn overflow_button(&self) -> gtk::Widget {
        self.imp().overflow_button.clone().upcast()
    }

    /// "show-overflow" with the overflow button.
    pub fn connect_show_overflow<F: Fn(&Self, &gtk::Widget) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("show-overflow", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            let button = args[1].get::<gtk::Widget>().unwrap();
            f(&obj, &button);
            None
        })
    }

    /// "activate" is created by `gcal_util_create_activate_signal_and_shortcuts`.
    pub fn connect_activate<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("activate", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            f(&obj);
            None
        })
    }
}

impl Default for GcalMonthCell {
    fn default() -> Self {
        Self::new()
    }
}
