// gcal-week-grid.c
//
// Copyright (C) 2016-2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
//                    Vamsi Krishna Gollapudi <pandu.sonu@yahoo.com>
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

// gcal-week-grid.h also declares gcal_week_grid_set_first_weekday, which C never defines.
// G_LOG_DOMAIN "GcalWeekGrid": the C file only logs through the dropped tracing macros.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

use adw::prelude::*;
use glib::subclass::Signal;
use gtk::{gdk, graphene};
use gtk::subclass::prelude::*;

use crate::core::clock::GcalClock;
use crate::core::event::GcalEvent;
use crate::core::range::{GcalRange, GcalRangeOverlap, GcalRangeType};
use crate::core::range_tree::GcalRangeTree;
use crate::core::recurrence::GcalRecurrenceModType;
use crate::enums::GcalTimestampPolicy;
use crate::gui::event_widget::GcalEventWidget;
use crate::gui::views::view::GcalViewExt;
use crate::gui::views::week_view::GcalWeekView;
use crate::gui::views::week_view_common::gcal_week_view_common_snapshot_hour_lines;
use crate::utils::date_time_utils::{
    gcal_date_time_add_floating_minutes, gcal_date_time_compare_date, gcal_date_time_get_start_of_week,
    gcal_date_time_week_equal,
};
use crate::utils::gui_utils::{gcal_create_drop_target_widget, gcal_create_selection_widget};
use crate::utils::utils::{
    gcal_default_application, gcal_util_ask_recurrence_modification_type, gcal_util_filter_children_by_uid_and_modtype,
    GCAL_MINUTES_PER_DAY, GCAL_N_WEEKDAYS,
};

const G_TIME_SPAN_MINUTE: i64 = 60 * 1_000_000;
const G_TIME_SPAN_DAY: i64 = 24 * 60 * G_TIME_SPAN_MINUTE;

/// Layout data shared between the range trees and the block list. Compares by identity,
/// as C compares the pointers.
struct Shared<T>(Rc<RefCell<T>>);

impl<T> Shared<T> {
    fn new(value: T) -> Self {
        Self(Rc::new(RefCell::new(value)))
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl<T> std::ops::Deref for Shared<T> {
    type Target = RefCell<T>;

    fn deref(&self) -> &RefCell<T> {
        &self.0
    }
}

/*
 * ChildData
 */

struct ChildData {
    widget: Option<GcalEventWidget>,
    event: GcalEvent,
    n_columns: u32,
}

/*
 * LayoutBlock
 */

struct LayoutBlock {
    range: GcalRange,
    columns: Vec<GcalRangeTree<Shared<ChildData>>>,
}

fn layout_block_add_event(layout_block: &mut LayoutBlock, event: &GcalEvent) -> Shared<ChildData> {
    let event_range = event.range();
    let mut column = 0;

    loop {
        if column >= layout_block.columns.len() {
            layout_block.columns.insert(column, GcalRangeTree::new());
        }

        let column_data = &layout_block.columns[column];

        if !column_data.has_entries_at_range(&event_range) {
            let child_data = Shared::new(ChildData { widget: None, event: event.clone(), n_columns: 1 });
            column_data.add_range(&event_range, child_data.clone());

            layout_block.range = layout_block.range.union(&event_range).expect("valid ranges have a union");

            return child_data;
        }

        column += 1;
    }
}

/// Every child of every column of every block.
fn all_children_data(layout_blocks: &[Shared<LayoutBlock>]) -> Vec<Shared<ChildData>> {
    layout_blocks
        .iter()
        .flat_map(|layout_block| {
            layout_block.borrow().columns.iter().flat_map(|column| column.all_data()).collect::<Vec<_>>()
        })
        .collect()
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalWeekGrid {
        pub(super) now_strip: RefCell<Option<gtk::Widget>>,
        pub(super) motion_controller: OnceCell<gtk::EventController>,

        pub(super) active_date: RefCell<Option<glib::DateTime>>,

        pub(super) layout_blocks: RefCell<Vec<Shared<LayoutBlock>>>,
        pub(super) filter_model: OnceCell<gtk::FilterListModel>,
        pub(super) sort_model: OnceCell<gtk::SortListModel>,

        pub(super) layout_blocks_valid: Cell<bool>,

        // These fields are "cells" rather than minutes. Each cell
        // correspond to 30 minutes.
        pub(super) selection_start: Cell<i32>,
        pub(super) selection_end: Cell<i32>,
        pub(super) selection_widget: RefCell<Option<gtk::Widget>>,

        pub(super) dnd_cell: Cell<i32>,
        pub(super) dnd_widget: RefCell<Option<gtk::Widget>>,
        pub(super) dnd_event_minutes: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalWeekGrid {
        const NAME: &'static str = "GcalWeekGrid";
        type Type = super::GcalWeekGrid;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("weekgrid");
        }
    }

    impl ObjectImpl for GcalWeekGrid {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![Signal::builder("event-activated")
                    .run_first()
                    .param_types([GcalEventWidget::static_type()])
                    .build()]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let context = gcal_default_application().context();

            self.active_date.replace(Some(glib::DateTime::now_local().expect("the current time is a valid date")));

            self.selection_start.set(-1);
            self.selection_end.set(-1);
            let selection_widget = gcal_create_selection_widget();
            selection_widget.set_visible(false);
            selection_widget.set_parent(&*obj);
            self.selection_widget.replace(Some(selection_widget));

            self.dnd_cell.set(-1);
            let dnd_widget = gcal_create_drop_target_widget();
            dnd_widget.set_visible(false);
            dnd_widget.set_parent(&*obj);
            self.dnd_widget.replace(Some(dnd_widget));

            let filter = gtk::CustomFilter::new(event_is_timed_single_day_func);
            let filter_model = gtk::FilterListModel::new(None::<gio::ListModel>, Some(filter));
            let sort_model =
                gtk::SortListModel::new(Some(filter_model.clone()), Some(gtk::CustomSorter::new(compare_events_cb)));
            sort_model.connect_items_changed(glib::clone!(
                #[weak]
                obj,
                move |_, _, _, _| obj.imp().invalidate_layout_blocks()
            ));
            self.filter_model.set(filter_model).unwrap();
            self.sort_model.set(sort_model).unwrap();

            let now_strip: gtk::Widget = adw::Bin::new().upcast();
            now_strip.add_css_class("now-strip");
            now_strip.set_can_target(false);
            now_strip.set_parent(&*obj);
            self.now_strip.replace(Some(now_strip.clone()));

            let click_gesture = gtk::GestureClick::new();
            click_gesture.set_button(gdk::BUTTON_PRIMARY);
            click_gesture.connect_pressed(glib::clone!(
                #[weak]
                obj,
                move |_, _, x, y| obj.imp().on_click_gesture_pressed_cb(x, y)
            ));
            click_gesture.connect_released(glib::clone!(
                #[weak]
                obj,
                move |_, _, _, y| obj.imp().on_click_gesture_released_cb(y)
            ));
            obj.add_controller(click_gesture);

            let motion_controller = gtk::EventControllerMotion::new();
            motion_controller.connect_motion(glib::clone!(
                #[weak]
                obj,
                move |_, _, y| obj.imp().on_motion_controller_motion_cb(y)
            ));
            motion_controller.set_propagation_phase(gtk::PropagationPhase::None);
            obj.add_controller(motion_controller.clone());
            self.motion_controller.set(motion_controller.upcast()).unwrap();

            let drop_target = gtk::DropTarget::new(GcalEventWidget::static_type(), gdk::DragAction::COPY);
            drop_target.set_preload(true);
            drop_target.connect_drop(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                false,
                move |_, value, x, y| obj.imp().on_drop_target_drop_cb(value, x, y)
            ));
            drop_target.connect_enter(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                gdk::DragAction::empty(),
                move |_, x, y| obj.imp().on_drop_target_enter_cb(x, y)
            ));
            drop_target.connect_leave(glib::clone!(
                #[weak]
                obj,
                move |_| obj.imp().on_drop_target_leave_cb()
            ));
            drop_target.connect_motion(glib::clone!(
                #[weak]
                obj,
                #[upgrade_or]
                gdk::DragAction::empty(),
                move |drop_target, x, y| obj.imp().on_drop_target_motion_cb(drop_target, x, y)
            ));
            obj.add_controller(drop_target);

            // g_signal_connect_object(): the handlers go away with the now strip and the grid.
            context.clock().connect_closure(
                "minute-changed",
                false,
                glib::closure_local!(
                    #[watch]
                    now_strip,
                    move |_: GcalClock| now_strip.queue_resize()
                ),
            );

            let this: super::GcalWeekGrid = (*obj).clone();
            adw::StyleManager::default().connect_closure(
                "notify::high-contrast",
                false,
                glib::closure_local!(
                    #[watch]
                    this,
                    move |_: adw::StyleManager, _: glib::ParamSpec| this.queue_draw()
                ),
            );
        }

        fn dispose(&self) {
            // C unparents the event widgets when it frees the blocks
            for child_data in all_children_data(&self.layout_blocks.take()) {
                if let Some(widget) = child_data.borrow_mut().widget.take() {
                    widget.unparent();
                }
            }

            for widget in [&self.dnd_widget, &self.now_strip, &self.selection_widget] {
                if let Some(widget) = widget.take() {
                    widget.unparent();
                }
            }
        }
    }

    impl WidgetImpl for GcalWeekGrid {
        fn map(&self) {
            self.parent_map();

            if !self.layout_blocks_valid.get() {
                self.recalculate_layout_blocks();
            }
        }

        fn measure(&self, _orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            (1, 1, -1, -1)
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let width = widget.width();
            let height = widget.height();

            gcal_week_view_common_snapshot_hour_lines(&*widget, snapshot, gtk::Orientation::Horizontal, width, height);
            gcal_week_view_common_snapshot_hour_lines(&*widget, snapshot, gtk::Orientation::Vertical, width, height);

            let selection_widget = self.selection_widget();
            let dnd_widget = self.dnd_widget();
            let now_strip = self.now_strip();

            // First, draw the selection
            widget.snapshot_child(&selection_widget, snapshot);
            widget.snapshot_child(&dnd_widget, snapshot);

            // Then, event widgets
            let mut child = widget.first_child();
            while let Some(c) = child {
                if c != selection_widget && c != dnd_widget && c != now_strip {
                    widget.snapshot_child(&c, snapshot);
                }

                child = c.next_sibling();
            }

            widget.snapshot_child(&now_strip, snapshot);
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let widget = self.obj();
            let ltr = widget.direction() != gtk::TextDirection::Rtl;

            // Preliminary calculations
            let minutes_height = height as f64 / GCAL_MINUTES_PER_DAY as f64;
            let column_width = width as f64 / GCAL_N_WEEKDAYS as f32 as f64;

            // Selection
            let selection_widget = self.selection_widget();
            if selection_widget.should_layout() {
                debug_assert!(self.selection_start.get() != -1);
                debug_assert!(self.selection_end.get() != -1);

                let mut start = self.selection_start.get();
                let mut end = self.selection_end.get();

                // Swap cells if needed
                if start > end {
                    std::mem::swap(&mut start, &mut end);
                }

                let column = (start as f64 * 30.0 / GCAL_MINUTES_PER_DAY as f64).floor() as i32;

                let y_position = |row: i32| (((row * 30) as f64) * minutes_height).round() as i32;

                let start_row = start - column * 48;
                let end_row = (end + 1) - column * 48;

                let x = (column as f64 * column_width) as i32;
                let y = y_position(start_row);
                let selection_height = y_position(end_row) - y;

                selection_widget.size_allocate(
                    &gtk::Allocation::new(x, y, (column_width - 1.0) as i32, selection_height),
                    baseline,
                );
            }

            let dnd_widget = self.dnd_widget();
            if dnd_widget.should_layout() {
                debug_assert!(self.dnd_cell.get() != -1);

                let cell_height = minutes_height * 30.0;
                let event_height = minutes_height * self.dnd_event_minutes.get() as f64;
                let column = self.dnd_cell.get() / (GCAL_MINUTES_PER_DAY / 30);
                let row = self.dnd_cell.get() - column * 48;

                dnd_widget.size_allocate(
                    &gtk::Allocation::new(
                        (column as f64 * column_width) as i32,
                        (row as f64 * cell_height) as i32,
                        column_width as i32,
                        event_height as i32,
                    ),
                    baseline,
                );
            }

            let week_start = gcal_date_time_get_start_of_week(&self.active_date());

            // Event widgets
            for layout_block in self.layout_blocks.borrow().iter() {
                let layout_block = layout_block.borrow();

                let block_range_start = layout_block.range.start();
                let block_weekday = gcal_date_time_compare_date(Some(&block_range_start), Some(&week_start));
                // C bug kept: the block start keeps the event's zone while y uses local time, so
                // a UTC event near local midnight can give -1 or 7 here (g_assert is off in release)
                debug_assert!((0..7).contains(&block_weekday));

                let block_column_width = column_width / layout_block.columns.len() as f64 - 1.0;

                for (block_column_index, block_column) in layout_block.columns.iter().enumerate() {
                    for child_data in block_column.all_data() {
                        let child_data = child_data.borrow();
                        let event_widget = child_data.widget.as_ref().expect("laid out events have a widget");

                        if !event_widget.should_layout() {
                            continue;
                        }

                        let event_start = child_data.event.date_start().to_local().expect("date in the GDateTime range");
                        let event_end = child_data.event.date_end().to_local().expect("date in the GDateTime range");
                        let event_minutes = (event_end.difference(&event_start).as_microseconds() / G_TIME_SPAN_MINUTE) as i32;

                        // Compute the height of the widget
                        let (minimum_height, ..) = event_widget.measure(gtk::Orientation::Vertical, -1);
                        let event_height = (event_minutes as f64 * minutes_height) as i32;
                        let event_height = minimum_height.max(event_height);

                        // Compute the width of the widget
                        let (minimum_width, ..) = event_widget.measure(gtk::Orientation::Horizontal, event_height);
                        let event_width = (minimum_width as f64).max(block_column_width * child_data.n_columns as f64) as i32;

                        let mut x = (column_width * block_weekday as f64
                            + block_column_width * block_column_index as f64
                            + 1.0) as i32;
                        if !ltr {
                            x = width - (x + event_width);
                        }
                        let y = ((event_start.hour() * 60 + event_start.minute()) as f64 * minutes_height) as i32;

                        // Set up the child position and size
                        event_widget.size_allocate(&gtk::Allocation::new(x, y, event_width, event_height), baseline);
                    }
                }
            }

            // Today column
            let today_column = self.today_column();
            let now_strip = self.now_strip();

            now_strip.set_child_visible(today_column != -1);

            if today_column != -1 {
                let now = glib::DateTime::now_local().expect("the current time is a valid date");
                let minutes_from_midnight = now.hour() * 60 + now.minute();

                let (now_strip_height, ..) = now_strip.measure(gtk::Orientation::Vertical, -1);

                let x = if ltr {
                    (today_column as f64 * column_width) as i32
                } else {
                    (width as f64 - (today_column as f64 * column_width) - column_width) as i32
                };

                let allocation = gtk::Allocation::new(
                    x,
                    (minutes_from_midnight as f64 * (height as f64 / GCAL_MINUTES_PER_DAY as f64)).round() as i32,
                    column_width as i32,
                    now_strip_height.max(1),
                );

                now_strip.size_allocate(&allocation, baseline);
            }
        }
    }

    impl GcalWeekGrid {
        pub(super) fn active_date(&self) -> glib::DateTime {
            self.active_date.borrow().clone().expect("constructed")
        }

        fn selection_widget(&self) -> gtk::Widget {
            self.selection_widget.borrow().clone().expect("not disposed")
        }

        fn dnd_widget(&self) -> gtk::Widget {
            self.dnd_widget.borrow().clone().expect("not disposed")
        }

        fn now_strip(&self) -> gtk::Widget {
            self.now_strip.borrow().clone().expect("not disposed")
        }

        fn motion_controller(&self) -> &gtk::EventController {
            self.motion_controller.get().expect("constructed")
        }

        pub(super) fn filter_model(&self) -> &gtk::FilterListModel {
            self.filter_model.get().expect("constructed")
        }

        /*
         * Auxiliary methods
         */

        fn add_event_to_block(
            &self,
            layout_block: &Shared<LayoutBlock>,
            event: &GcalEvent,
            event_widgets: &mut HashMap<GcalEvent, GcalEventWidget>,
        ) {
            let child_data = layout_block_add_event(&mut layout_block.borrow_mut(), event);
            let mut child_data = child_data.borrow_mut();

            // pick_existing_event_widget()
            child_data.widget = event_widgets.remove(event);

            if child_data.widget.is_none() {
                let widget = glib::Object::builder::<GcalEventWidget>()
                    .property("event", event)
                    .property("orientation", gtk::Orientation::Vertical)
                    .property("timestamp-policy", GcalTimestampPolicy::Start)
                    .build();

                let obj = self.obj();
                widget.connect_activate(glib::clone!(
                    #[weak]
                    obj,
                    move |widget| obj.imp().on_event_widget_activated_cb(widget)
                ));

                widget.set_parent(&*obj);

                child_data.widget = Some(widget);
            }

            debug_assert!(child_data.widget.as_ref().unwrap().parent().as_ref() == Some(self.obj().upcast_ref()));
        }

        fn expand_event_widgets_in_blocks(&self) {
            for layout_block in self.layout_blocks.borrow().iter() {
                let layout_block = layout_block.borrow();

                for (column_index, block_column) in layout_block.columns.iter().enumerate() {
                    for child_data in block_column.all_data() {
                        let mut child_data = child_data.borrow_mut();
                        let event_range = child_data.event.range();

                        for next_column in &layout_block.columns[column_index + 1..] {
                            if next_column.has_entries_at_range(&event_range) {
                                break;
                            }

                            child_data.n_columns += 1;
                        }
                    }
                }
            }
        }

        fn extract_current_event_widgets(&self) -> HashMap<GcalEvent, GcalEventWidget> {
            let mut event_widgets = HashMap::new();

            for child_data in all_children_data(&self.layout_blocks.borrow()) {
                let mut child_data = child_data.borrow_mut();

                debug_assert!(!event_widgets.contains_key(&child_data.event));

                if let Some(widget) = child_data.widget.take() {
                    event_widgets.insert(child_data.event.clone(), widget);
                }
            }

            event_widgets
        }

        fn recalculate_layout_blocks(&self) {
            let blocks_by_range = GcalRangeTree::<Shared<LayoutBlock>>::new();

            let week_start = gcal_date_time_get_start_of_week(&self.active_date());
            let week_end = week_start.add_weeks(1).expect("date in the GDateTime range");
            let range = GcalRange::new(&week_start, &week_end, GcalRangeType::Default).expect("a week is a valid range");

            let mut event_widgets = self.extract_current_event_widgets();

            // Remove all blocks
            self.layout_blocks.borrow_mut().clear();

            // First pass: create all layout blocks, all event widgets will have 1 column of width
            let sort_model = self.sort_model.get().expect("constructed");
            for i in 0..sort_model.n_items() {
                let event = sort_model.item(i).and_downcast::<GcalEvent>().expect("a GcalEvent");

                if !event.overlaps(&range) {
                    continue;
                }

                let event_range = event.range();

                let blocks_at_range = blocks_by_range.data_at_range(&event_range);
                debug_assert!(blocks_at_range.len() <= 1);

                let layout_block = match blocks_at_range.into_iter().next() {
                    Some(layout_block) => layout_block,
                    None => {
                        let layout_block = Shared::new(LayoutBlock { range: event_range.clone(), columns: Vec::new() });

                        blocks_by_range.add_range(&event_range, layout_block.clone());
                        self.layout_blocks.borrow_mut().push(layout_block.clone());

                        layout_block
                    }
                };

                let old_block_range = layout_block.borrow().range.clone();

                self.add_event_to_block(&layout_block, &event, &mut event_widgets);

                let new_block_range = layout_block.borrow().range.clone();

                if old_block_range.calculate_overlap(&new_block_range).0 != GcalRangeOverlap::Equal {
                    blocks_by_range.remove_range(&old_block_range, &layout_block);
                    blocks_by_range.add_range(&new_block_range, layout_block);
                }
            }

            // Second pass: expand event widgets to fill in empty space
            self.expand_event_widgets_in_blocks();

            self.layout_blocks_valid.set(true);

            // Event widgets that no event claimed (the C hash table's destroy notify)
            for widget in event_widgets.into_values() {
                widget.unparent();
            }
        }

        pub(super) fn invalidate_layout_blocks(&self) {
            if !self.layout_blocks_valid.get() {
                return;
            }

            let obj = self.obj();
            if obj.is_mapped() {
                obj.add_tick_callback(|widget, _| {
                    widget.imp().recalculate_layout_blocks();
                    glib::ControlFlow::Break
                });
                obj.queue_allocate();
            }

            self.layout_blocks_valid.set(false);
        }

        #[inline]
        fn today_column(&self) -> i32 {
            let today = glib::DateTime::now_local().expect("the current time is a valid date");
            let week_start = gcal_date_time_get_start_of_week(&self.active_date());
            let days_diff = (today.difference(&week_start).as_microseconds() / G_TIME_SPAN_DAY) as i32;

            // Today is out of range
            if today < week_start || days_diff > GCAL_N_WEEKDAYS {
                return -1;
            }

            days_diff
        }

        fn dnd_cell(&self, x: f64, y: f64) -> i32 {
            let obj = self.obj();

            let column_width = (obj.width() as f32 / GCAL_N_WEEKDAYS as f32) as f64;
            let cell_height = obj.height() as f64 / 48.0;
            let column = (x / column_width).floor() as i32;
            let row = (y / cell_height) as i32;

            column * 48 + row
        }

        fn move_event_to_cell(&self, event: &GcalEvent, mut cell: i32, mod_type: GcalRecurrenceModType) {
            let context = gcal_default_application().context();

            // RTL languages swap the drop cell column
            if self.obj().direction() == gtk::TextDirection::Rtl {
                let column = cell / (GCAL_MINUTES_PER_DAY / 30);
                let row = cell - column * 48;

                cell = (GCAL_N_WEEKDAYS - 1 - column) * 48 + row;
            }

            let changed_event = event.new_from_event().expect("a copy of a valid event");
            let week_start = gcal_date_time_get_start_of_week(&self.active_date());
            let dnd_date = gcal_date_time_add_floating_minutes(&week_start, cell * 30);

            // Calculate the diff between the dropped cell and the event's start date,
            // so we can update the end date accordingly.
            let timespan = changed_event.date_end().difference(&changed_event.date_start());

            // Set the event's start and end dates. Since the event may have a
            // NULL end date, so we have to check it here
            changed_event.set_all_day(false);
            changed_event.set_date_start(&dnd_date);

            // Set up the new end date
            let new_end = dnd_date.add(timespan).expect("date in the GDateTime range");
            changed_event.set_date_end(&new_end);

            // Commit the changes
            context.manager().update_event(&changed_event, mod_type);
        }

        /*
         * Callbacks
         */

        fn on_click_gesture_pressed_cb(&self, x: f64, y: f64) {
            debug_assert!(self.selection_start.get() == -1);
            debug_assert!(self.selection_end.get() == -1);

            let obj = self.obj();

            let minute_height = obj.height() as f64 / GCAL_MINUTES_PER_DAY as f64;
            let column_width = obj.width() / GCAL_N_WEEKDAYS;
            let column = x as i32 / column_width;
            let mut minute = (y / minute_height) as i32;
            minute -= minute % 30;

            self.selection_start.set((column * GCAL_MINUTES_PER_DAY + minute) / 30);
            self.selection_end.set(self.selection_start.get());

            self.selection_widget().set_visible(true);

            self.motion_controller().set_propagation_phase(gtk::PropagationPhase::Bubble);
        }

        fn on_event_widget_activated_cb(&self, widget: &GcalEventWidget) {
            self.obj().emit_by_name::<()>("event-activated", &[widget]);
        }

        fn on_motion_controller_motion_cb(&self, y: f64) {
            let obj = self.obj();

            let minute_height = obj.height() as f64 / GCAL_MINUTES_PER_DAY as f64;
            let column = self.selection_start.get() * 30 / GCAL_MINUTES_PER_DAY;
            let mut minute = (y / minute_height) as i32;
            minute -= minute % 30;

            self.selection_end.set((column * GCAL_MINUTES_PER_DAY + minute) / 30);

            obj.queue_allocate();
        }

        fn on_click_gesture_released_cb(&self, y: f64) {
            let obj = self.obj();

            let ltr = obj.direction() != gtk::TextDirection::Rtl;

            let minute_height = obj.height() as f64 / GCAL_MINUTES_PER_DAY as f64;
            let column = self.selection_start.get() * 30 / GCAL_MINUTES_PER_DAY;
            let mut minute = (y / minute_height) as i32;
            minute -= minute % 30;

            self.selection_end.set((column * GCAL_MINUTES_PER_DAY + minute) / 30);

            let mut start_cell = self.selection_start.get();
            let mut end_cell = self.selection_end.get();

            if start_cell > end_cell {
                std::mem::swap(&mut start_cell, &mut end_cell);
            }

            obj.queue_allocate();

            // Fake the week view's event so we can control the X and Y values
            let weekview = obj.ancestor(GcalWeekView::static_type());
            let week_start = gcal_date_time_get_start_of_week(&self.active_date());

            let (start, end) = if ltr {
                (
                    gcal_date_time_add_floating_minutes(&week_start, start_cell * 30),
                    gcal_date_time_add_floating_minutes(&week_start, (end_cell + 1) * 30),
                )
            } else {
                // Fix the minute. C does this in guint arithmetic.
                let rtl_column = (GCAL_N_WEEKDAYS - 1 - column) as u32;
                let rtl_start_cell =
                    (start_cell as u32).wrapping_add(rtl_column.wrapping_sub(column as u32).wrapping_mul(48));
                let rtl_end_cell =
                    rtl_column.wrapping_mul(GCAL_MINUTES_PER_DAY as u32).wrapping_add(minute as u32) / 30;

                (
                    gcal_date_time_add_floating_minutes(&week_start, rtl_start_cell.wrapping_mul(30) as i32),
                    gcal_date_time_add_floating_minutes(&week_start, rtl_end_cell.wrapping_add(1).wrapping_mul(30) as i32),
                )
            };

            let local_x = ((column as f64 + 0.5) * (obj.width() as f32 / GCAL_N_WEEKDAYS as f32) as f64).round();
            let local_y = (minute + 15) as f64 * minute_height;

            let weekview = weekview.expect("the week grid is inside a GcalWeekView");
            let out = obj
                .compute_point(&weekview, &graphene::Point::new(local_x as f32, local_y as f32))
                .expect("the week view is an ancestor of the grid");

            let range = GcalRange::new(&start, &end, GcalRangeType::Default);
            let weekview = weekview.downcast::<GcalWeekView>().expect("a GcalWeekView");
            if let Some(range) = range {
                weekview.create_event(&range, out.x() as f64, out.y() as f64);
            }

            self.motion_controller().set_propagation_phase(gtk::PropagationPhase::None);
        }

        fn on_ask_recurrence_response_cb(&self, event: &GcalEvent, mod_type: GcalRecurrenceModType, drop_cell: i32) {
            if mod_type != GcalRecurrenceModType::None {
                self.move_event_to_cell(event, drop_cell, mod_type);
            }
        }

        fn on_drop_target_drop_cb(&self, value: &glib::Value, x: f64, y: f64) -> bool {
            let Ok(event_widget) = value.get::<GcalEventWidget>() else {
                return false;
            };

            let cell = self.dnd_cell(x, y);
            let event = event_widget.event().expect("a dragged event widget has an event");

            if event.has_recurrence() {
                let obj = self.obj();

                gcal_util_ask_recurrence_modification_type(
                    &*obj,
                    &event,
                    false,
                    glib::clone!(
                        #[strong]
                        obj,
                        move |event, mod_type| obj.imp().on_ask_recurrence_response_cb(event, mod_type, cell)
                    ),
                );
            } else {
                self.move_event_to_cell(&event, cell, GcalRecurrenceModType::ThisOnly);
            }

            true
        }

        fn on_drop_target_enter_cb(&self, x: f64, y: f64) -> gdk::DragAction {
            self.dnd_cell.set(self.dnd_cell(x, y));
            self.dnd_widget().set_visible(true);

            gdk::DragAction::COPY
        }

        fn on_drop_target_leave_cb(&self) {
            self.dnd_cell.set(-1);
            self.dnd_widget().set_visible(false);
        }

        fn on_drop_target_motion_cb(&self, drop_target: &gtk::DropTarget, x: f64, y: f64) -> gdk::DragAction {
            self.dnd_cell.set(self.dnd_cell(x, y));

            // Before the value is loaded, C reads NULL dates and ends up with 0 minutes
            let event_minutes = drop_target
                .value()
                .and_then(|value| value.get::<GcalEventWidget>().ok())
                .map_or(0, |event_widget| {
                    let start = event_widget.date_start();
                    let end = event_widget.date_end();

                    (end.difference(&start).as_microseconds() / G_TIME_SPAN_MINUTE) as i32
                });
            self.dnd_event_minutes.set(event_minutes);

            self.obj().queue_allocate();

            gdk::DragAction::COPY
        }
    }

    fn compare_events_cb(a: &glib::Object, b: &glib::Object) -> gtk::Ordering {
        let event_a = a.downcast_ref::<GcalEvent>().expect("a GcalEvent");
        let event_b = b.downcast_ref::<GcalEvent>().expect("a GcalEvent");

        let result = event_a.date_start().cmp(&event_b.date_start());
        if result.is_ne() {
            return result.into();
        }

        event_b.date_end().cmp(&event_a.date_end()).into()
    }

    fn event_is_timed_single_day_func(item: &glib::Object) -> bool {
        let event = item.downcast_ref::<GcalEvent>().expect("a GcalEvent");

        !event.all_day() && !event.is_multiday()
    }
}

glib::wrapper! {
    pub struct GcalWeekGrid(ObjectSubclass<imp::GcalWeekGrid>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalWeekGrid {
    pub fn set_model(&self, model: Option<&gio::ListModel>) {
        self.imp().filter_model().set_model(model);
    }

    pub fn children_by_uuid(&self, mod_: GcalRecurrenceModType, uid: &str) -> Vec<GcalEventWidget> {
        gcal_util_filter_children_by_uid_and_modtype(self, mod_, uid)
    }

    pub fn clear_marks(&self) {
        let imp = self.imp();

        imp.selection_start.set(-1);
        imp.selection_end.set(-1);
        if let Some(selection_widget) = imp.selection_widget.borrow().as_ref() {
            selection_widget.set_visible(false);
        }
    }

    pub fn set_date(&self, date: &glib::DateTime) {
        let imp = self.imp();

        // If the active date changed, but we're still in the same week,
        // there's no need to recalculate visible events.
        if gcal_date_time_week_equal(&imp.active_date(), date) {
            imp.active_date.replace(Some(date.clone()));
            return;
        }

        // Dates of different weeks always differ, so g_set_date_time() changes the date here
        imp.active_date.replace(Some(date.clone()));

        imp.invalidate_layout_blocks();
    }

    /// Triggers a redraw of the grid after e.g. changing the start day of week.
    pub fn redraw(&self) {
        self.imp().invalidate_layout_blocks();
    }

    pub fn connect_event_activated<F: Fn(&Self, &GcalEventWidget) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("event-activated", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            let event_widget = args[1].get::<GcalEventWidget>().unwrap();
            f(&obj, &event_widget);
            None
        })
    }
}
