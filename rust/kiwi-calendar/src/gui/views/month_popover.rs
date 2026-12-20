// gcal-month-popover.c
//
// Copyright © 2017 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

// gcal-month-popover.h also declares gcal_month_popover_set_relative_to, which C never defines.

use std::cell::{OnceCell, RefCell};
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use glib::subclass::Signal;
use gtk::{graphene, gsk};

use crate::core::event::GcalEvent;
use crate::core::range::{GcalRange, GcalRangeType};
use crate::gui::event_widget::GcalEventWidget;
use crate::utils::date_time_utils::gcal_date_time_compare_date;

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/views/gcal-month-popover.ui")]
    pub struct GcalMonthPopover {
        #[template_child]
        pub(super) day_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub(super) listbox: TemplateChild<gtk::ListBox>,
        #[template_child]
        pub(super) main_box: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) new_event_button: TemplateChild<gtk::Button>,

        pub(super) date: RefCell<Option<glib::DateTime>>,
        pub(super) range: RefCell<Option<GcalRange>>,
        pub(super) animation: OnceCell<adw::TimedAnimation>,

        pub(super) filtered_events: OnceCell<gtk::FilterListModel>,
        pub(super) events: RefCell<Option<gio::ListModel>>,

        pub(super) action_group: RefCell<Option<gio::SimpleActionGroup>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalMonthPopover {
        const NAME: &'static str = "GcalMonthPopover";
        type Type = super::GcalMonthPopover;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();
            klass.bind_template_callbacks();

            klass.set_css_name("monthpopover");
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalMonthPopover {
        #[template_callback]
        fn on_list_box_row_activated_cb(
            _list_box: &gtk::ListBox,
            row: &gtk::ListBoxRow,
            _popover: &super::GcalMonthPopover,
        ) {
            let child = row.child().expect("a row with an event widget");

            assert!(child.is::<GcalEventWidget>());

            child.activate();
        }

        #[template_callback]
        fn close_button_clicked_cb(popover: &super::GcalMonthPopover, _button: &gtk::Button) {
            popover.popdown();
        }

        #[template_callback]
        fn new_event_button_clicked_cb(_button: &gtk::Button, popover: &super::GcalMonthPopover) {
            popover.popdown();
            // C ignores the result; it fails outside a window.
            let _ = popover.activate_action("win.new-event", None);
        }
    }

    impl GcalMonthPopover {
        pub(super) fn filtered_events(&self) -> &gtk::FilterListModel {
            self.filtered_events.get().expect("created in constructed()")
        }

        pub(super) fn animation(&self) -> &adw::TimedAnimation {
            self.animation.get().expect("created in constructed()")
        }

        /*
         * Auxiliary functions
         */

        fn create_transform(&self, width: i32, height: i32) -> gsk::Transform {
            let progress = self.animation().value();

            let transform = gsk::Transform::new();

            let offset = graphene::Point::new((width as f64 / 2.0) as f32, (height as f64 / 2.0) as f32);
            let transform = transform.translate(&offset);

            let scale = adw::lerp(0.75, 1.0, progress) as f32;
            let transform = transform.scale(scale, scale);

            let offset = graphene::Point::new((-width as f64 / 2.0) as f32, (-height as f64 / 2.0) as f32);
            transform.translate(&offset)
        }

        /*
         * GtkListBox functions
         */

        fn create_event_widget_func(&self, item: &glib::Object) -> gtk::Widget {
            let event = item.downcast_ref::<GcalEvent>().expect("a GcalEvent");

            let tz = if event.all_day() { glib::TimeZone::utc() } else { glib::TimeZone::local() };

            let start_dt = self.range.borrow().as_ref().expect("GcalMonthPopover has a date").start();
            let event_start = glib::DateTime::new(&tz, start_dt.year(), start_dt.month(), start_dt.day_of_month(), 0, 0, 0.0)
                .expect("a valid date");

            let event_end = event_start.add_days(1).expect("a valid date");

            let event_widget = GcalEventWidget::new(event);
            event_widget.set_focusable(false);
            event_widget.set_date_start(&event_start);
            event_widget.set_date_end(&event_end);

            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&event_widget));

            row.update_property(&[gtk::accessible::Property::HasPopup(true)]);

            row.update_relation(&[gtk::accessible::Relation::LabelledBy(&[event_widget.upcast_ref()])]);

            // g_signal_connect_object(): the closure is invalidated with the popover.
            let this: super::GcalMonthPopover = (*self.obj()).clone();
            event_widget.connect_closure(
                "activate",
                false,
                glib::closure_local!(
                    #[watch]
                    this,
                    move |event_widget: GcalEventWidget| this.emit_by_name::<()>("event-activated", &[&event_widget])
                ),
            );

            row.upcast()
        }

        fn filter_by_range_cb(&self, item: &glib::Object) -> bool {
            assert!(item.is::<GcalEvent>());

            let range = self.range.borrow();
            let Some(range) = range.as_ref() else {
                return false;
            };

            item.downcast_ref::<GcalEvent>().expect("a GcalEvent").overlaps(range)
        }

        /*
         * Callbacks
         */

        fn animation_cb(&self, value: f64) {
            self.main_box.set_opacity(value);
            self.obj().queue_allocate();
        }

        fn on_animation_done_cb(&self, animation: &adw::Animation) {
            if animation.value() == 0.0 {
                self.obj().set_visible(false);
                self.filtered_events().set_model(None::<&gio::ListModel>);
            }
        }
    }

    /// `repeat_direction`: moves focus in `direction` until it cannot move further.
    fn repeat_direction(widget: &gtk::Widget, direction: gtk::DirectionType) -> bool {
        loop {
            let child = widget.focus_child().expect("a focus child");

            if !child.child_focus(direction) {
                break;
            }
        }

        true
    }

    impl ObjectImpl for GcalMonthPopover {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("event-activated")
                        .run_first()
                        .param_types([GcalEventWidget::static_type()])
                        .build(),
                    Signal::builder("closed").run_first().build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();

            let weak = obj.downgrade();
            let filter = gtk::CustomFilter::new(move |item| {
                weak.upgrade().is_some_and(|obj| obj.imp().filter_by_range_cb(item))
            });
            let filtered_events = gtk::FilterListModel::new(None::<gio::ListModel>, Some(filter));
            self.filtered_events.set(filtered_events.clone()).expect("constructed once");

            // C adds a GActionEntry with the popover as unowned user data.
            let action_group = gio::SimpleActionGroup::new();
            let weak = obj.downgrade();
            let popdown_action = gio::SimpleAction::new("popdown", None);
            popdown_action.connect_activate(move |_, _| {
                if let Some(obj) = weak.upgrade() {
                    obj.popdown();
                }
            });
            action_group.add_action(&popdown_action);

            obj.insert_action_group("month-popover", Some(&action_group));
            self.action_group.replace(Some(action_group));

            let weak = obj.downgrade();
            self.listbox.bind_model(Some(&filtered_events), move |item| {
                let obj = weak.upgrade().expect("the popover outlives its list box");
                obj.imp().create_event_widget_func(item)
            });

            let weak = obj.downgrade();
            let target = adw::CallbackAnimationTarget::new(move |value| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().animation_cb(value);
                }
            });
            let animation = adw::TimedAnimation::new(&*obj, 0.0, 1.0, 250, target);
            let weak = obj.downgrade();
            animation.connect_done(move |animation| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().on_animation_done_cb(animation.upcast_ref());
                }
            });
            self.animation.set(animation).expect("constructed once");
        }

        fn dispose(&self) {
            if let Some(main_box) = self.main_box.try_get() {
                main_box.unparent();
            }

            self.action_group.replace(None);
            self.events.replace(None);
        }
    }

    impl WidgetImpl for GcalMonthPopover {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (mut minimum, mut natural, mut minimum_baseline, mut natural_baseline) = (0, 0, -1, -1);

            let mut child = self.obj().first_child();
            while let Some(c) = child {
                child = c.next_sibling();

                if !c.should_layout() {
                    continue;
                }

                let (child_min, child_nat, child_min_baseline, child_nat_baseline) = c.measure(orientation, for_size);

                minimum = minimum.max(child_min);
                natural = natural.max(child_nat);

                if child_min_baseline > -1 {
                    minimum_baseline = minimum_baseline.max(child_min_baseline);
                }
                if child_nat_baseline > -1 {
                    natural_baseline = natural_baseline.max(child_nat_baseline);
                }
            }

            (minimum, natural, minimum_baseline, natural_baseline)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let transform = self.create_transform(width, height);

            let mut child = self.obj().first_child();
            while let Some(c) = child {
                child = c.next_sibling();

                if !c.should_layout() {
                    continue;
                }

                c.allocate(width, height, baseline, Some(transform.clone()));
            }
        }

        fn focus(&self, direction: gtk::DirectionType) -> bool {
            let obj = self.obj();
            let child = obj.focus_child().expect("a focus child");

            if child.child_focus(direction) {
                return true;
            }

            match direction {
                gtk::DirectionType::Down | gtk::DirectionType::TabForward => {
                    repeat_direction(obj.upcast_ref(), gtk::DirectionType::TabBackward)
                }
                gtk::DirectionType::Up | gtk::DirectionType::TabBackward => {
                    repeat_direction(obj.upcast_ref(), gtk::DirectionType::TabForward)
                }
                _ => obj.keynav_failed(direction),
            }
        }
    }
}

glib::wrapper! {
    /// Not a `GtkPopover`: a widget drawn over the month view.
    pub struct GcalMonthPopover(ObjectSubclass<imp::GcalMonthPopover>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalMonthPopover {
    pub fn new() -> GcalMonthPopover {
        glib::Object::new()
    }

    pub fn popup(&self) {
        let imp = self.imp();

        let events = imp.events.borrow().clone();
        imp.filtered_events().set_model(events.as_ref());

        self.set_visible(true);

        let animation = imp.animation();
        animation.set_reverse(false);
        animation.set_easing(adw::Easing::EaseOutExpo);
        animation.play();

        imp.new_event_button.grab_focus();
    }

    /// Hides the popover and emits "closed".
    pub fn popdown(&self) {
        let animation = self.imp().animation();
        animation.set_reverse(true);
        animation.set_easing(adw::Easing::EaseInExpo);
        animation.play();

        self.emit_by_name::<()>("closed", &[]);
    }

    pub fn date(&self) -> Option<glib::DateTime> {
        self.imp().date.borrow().clone()
    }

    pub fn set_date(&self, date: Option<&glib::DateTime>) {
        let imp = self.imp();

        let current = imp.date.borrow().clone();
        if date.is_some() && current.is_some() && gcal_date_time_compare_date(current.as_ref(), date) == 0 {
            return;
        }

        imp.date.replace(None);
        imp.range.replace(None);

        if let Some(date) = date {
            imp.date.replace(Some(date.clone()));

            let start_dt = glib::DateTime::from_local(date.year(), date.month(), date.day_of_month(), 0, 0, 0.0)
                .expect("a valid date");
            let end_dt = start_dt.add_days(1).expect("a valid date");

            imp.range.replace(GcalRange::new(&start_dt, &end_dt, GcalRangeType::Default));

            let label = date.day_of_month().to_string();
            imp.day_label.set_label(&label);
        }

        let custom_filter = imp.filtered_events().filter().expect("a custom filter");
        assert!(custom_filter.is::<gtk::CustomFilter>());
        custom_filter.changed(gtk::FilterChange::Different);
    }

    pub fn set_model(&self, model: Option<&gio::ListModel>) {
        let imp = self.imp();

        if imp.events.borrow().as_ref() == model {
            return;
        }
        imp.events.replace(model.cloned());

        if self.is_visible() {
            imp.filtered_events().set_model(model);
        }
    }

    pub fn connect_event_activated<F: Fn(&Self, &GcalEventWidget) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("event-activated", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            let event_widget = args[1].get::<GcalEventWidget>().unwrap();
            f(&obj, &event_widget);
            None
        })
    }

    pub fn connect_closed<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("closed", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            f(&obj);
            None
        })
    }
}

impl Default for GcalMonthPopover {
    fn default() -> Self {
        Self::new()
    }
}
