// gcal-month-view-row.c
//
// Copyright 2023 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::sync::OnceLock;

use glib::subclass::Signal;
use gtk::graphene;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::core::event::GcalEvent;
use crate::core::range::GcalRange;
use crate::core::recurrence::GcalRecurrenceModType;
use crate::enums::GcalTimestampPolicy;
use crate::gui::event_widget::GcalEventWidget;
use crate::gui::event_widget_pool::GcalEventWidgetPool;
use crate::gui::views::month_cell::GcalMonthCell;
use crate::utils::date_time_utils::gcal_date_time_compare_date;
use crate::utils::utils::{gcal_util_filter_children_by_uid_and_modtype, GCAL_N_WEEKDAYS};

const G_LOG_DOMAIN: &str = "GcalMonthViewRow";

const SEPARATOR_OFFSET: i32 = -1;
const EVENT_VERTICAL_GAP: i32 = 2;

const N_WEEKDAYS: usize = GCAL_N_WEEKDAYS as usize;

/// An event widget of the row with its "activate" handler, connected when the widget came
/// from the pool and disconnected when it goes back.
struct ChildWidget {
    widget: GcalEventWidget,
    activate_handler: glib::SignalHandlerId,
}

struct GcalEventBlock {
    child: ChildWidget,
    length: usize,
    cell: usize,

    // These are updated during allocation
    visible: Cell<bool>,
    height: Cell<i32>,
}

/*
 * FocusEventData
 */

struct FocusEventData {
    widget: gtk::Widget,
    rect: graphene::Rect,
    normalized_x: i32,
}

/// `CLAMP` (no panic when `low > high`).
fn c_clamp(x: i32, low: i32, high: i32) -> i32 {
    if x > high {
        high
    } else if x < low {
        low
    } else {
        x
    }
}

fn is_overflow_focused(focused: &gtk::Widget) -> bool {
    let Some(cell) = focused.ancestor(GcalMonthCell::static_type()) else {
        return false;
    };

    let overflow = cell.downcast_ref::<GcalMonthCell>().expect("a GcalMonthCell").overflow_button();

    overflow.is_focus()
}

fn pick_existing_event_widget(
    event_widgets: &mut HashMap<GcalEvent, Vec<ChildWidget>>,
    event: &GcalEvent,
) -> Option<ChildWidget> {
    let widgets = event_widgets.get_mut(event)?;
    if widgets.is_empty() {
        return None;
    }

    // g_ptr_array_steal_index_fast (widgets, 0)
    Some(widgets.swap_remove(0))
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalMonthViewRow {
        pub(super) day_cells: OnceCell<Vec<GcalMonthCell>>,

        pub(super) range: RefCell<Option<GcalRange>>,
        pub(super) ceiled_height: Cell<bool>,

        pub(super) events: OnceCell<gtk::FilterListModel>,

        pub(super) event_widget_pool: OnceCell<GcalEventWidgetPool>,

        pub(super) layout_blocks: RefCell<HashMap<GcalEvent, Vec<GcalEventBlock>>>,
        pub(super) layout_blocks_valid: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalMonthViewRow {
        const NAME: &'static str = "GcalMonthViewRow";
        type Type = super::GcalMonthViewRow;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("monthviewrow");
        }
    }

    impl GcalMonthViewRow {
        pub(super) fn day_cells(&self) -> &[GcalMonthCell] {
            self.day_cells.get().expect("created in constructed()")
        }

        pub(super) fn events(&self) -> &gtk::FilterListModel {
            self.events.get().expect("created in constructed()")
        }

        fn event_at(&self, position: u32) -> GcalEvent {
            self.events().item(position).and_downcast::<GcalEvent>().expect("a GcalEvent")
        }

        /*
         * Auxiliary methods
         */

        pub(super) fn create_focus_event_data(&self, child: &gtk::Widget) -> FocusEventData {
            let obj = self.obj();

            let Some(rect) = child.compute_bounds(&*obj) else {
                unreachable!("the child has no bounds relative to the row");
            };

            let is_rtl = obj.direction() == gtk::TextDirection::Rtl;
            let focal_x = (rect.x() + if is_rtl { rect.width() } else { 0.0 }) as i32;
            let normalized_x = if is_rtl { -focal_x } else { focal_x };

            FocusEventData { widget: child.clone(), rect, normalized_x }
        }

        fn create_focus_event_data_candidate(&self, child: &gtk::Widget) -> Option<FocusEventData> {
            let candidate = if child.is::<GcalEventWidget>() {
                self.create_focus_event_data(child)
            } else if let Some(cell) = child.downcast_ref::<GcalMonthCell>().filter(|cell| cell.overflow() > 0) {
                self.create_focus_event_data(&cell.overflow_button())
            } else {
                return None;
            };

            if !candidate.widget.is_child_visible() {
                return None;
            }

            Some(candidate)
        }

        fn candidates(&self) -> impl Iterator<Item = FocusEventData> + '_ {
            std::iter::successors(self.obj().first_child(), |child| child.next_sibling())
                .filter_map(|child| self.create_focus_event_data_candidate(&child))
        }

        pub(super) fn find_first_event_widget(&self) -> Option<gtk::Widget> {
            let mut nearest: Option<FocusEventData> = None;

            for candidate in self.candidates() {
                let replace = match &nearest {
                    None => true,
                    Some(nearest) => {
                        candidate.normalized_x < nearest.normalized_x
                            || (candidate.normalized_x == nearest.normalized_x
                                && candidate.rect.y() < nearest.rect.y())
                    }
                };

                if replace {
                    nearest = Some(candidate);
                }
            }

            nearest.map(|nearest| nearest.widget)
        }

        pub(super) fn find_last_event_widget(&self) -> Option<gtk::Widget> {
            let mut nearest: Option<FocusEventData> = None;

            for candidate in self.candidates() {
                let replace = match &nearest {
                    None => true,
                    Some(nearest) => {
                        candidate.normalized_x > nearest.normalized_x
                            || (candidate.normalized_x == nearest.normalized_x
                                && candidate.rect.y() > nearest.rect.y())
                    }
                };

                if replace {
                    nearest = Some(candidate);
                }
            }

            nearest.map(|nearest| nearest.widget)
        }

        fn find_nearest_vertical_event_widget(
            &self,
            focused: &FocusEventData,
            direction: gtk::DirectionType,
        ) -> Option<gtk::Widget> {
            let downward = direction == gtk::DirectionType::Down || direction == gtk::DirectionType::TabForward;
            let upward = !downward;

            let forward_or_backward =
                direction == gtk::DirectionType::TabForward || direction == gtk::DirectionType::TabBackward;

            let mut nearest: Option<FocusEventData> = None;

            for candidate in self.candidates() {
                if candidate.widget == focused.widget {
                    continue;
                }

                let focused_column = graphene::Rect::new(focused.rect.x(), 0.0, focused.rect.width(), 1.0);
                let candidate_column = graphene::Rect::new(candidate.rect.x(), 0.0, candidate.rect.width(), 1.0);

                if focused_column.intersection(&candidate_column).is_none() {
                    continue;
                }

                if forward_or_backward && focused.normalized_x != candidate.normalized_x {
                    continue;
                }

                if (downward && candidate.rect.y() < focused.rect.y()) || (upward && candidate.rect.y() > focused.rect.y()) {
                    continue;
                }

                let replace = match &nearest {
                    None => true,
                    Some(nearest) => {
                        (downward && candidate.rect.y() < nearest.rect.y())
                            || (upward && candidate.rect.y() > nearest.rect.y())
                            || (downward
                                && candidate.rect.y() == nearest.rect.y()
                                && candidate.normalized_x < nearest.normalized_x)
                    }
                };

                if replace {
                    nearest = Some(candidate);
                }
            }

            debug_assert!(nearest.as_ref().is_none_or(|nearest| nearest.widget != focused.widget));

            nearest.map(|nearest| nearest.widget)
        }

        fn find_nearest_horizontal_event_widget(
            &self,
            focused: &FocusEventData,
            direction: gtk::DirectionType,
        ) -> Option<gtk::Widget> {
            let is_rtl = self.obj().direction() == gtk::TextDirection::Rtl;
            let forward_or_backward =
                direction == gtk::DirectionType::TabForward || direction == gtk::DirectionType::TabBackward;

            let lateral = match direction {
                gtk::DirectionType::TabForward => {
                    if is_rtl {
                        gtk::DirectionType::Left
                    } else {
                        gtk::DirectionType::Right
                    }
                }
                gtk::DirectionType::TabBackward => {
                    if is_rtl {
                        gtk::DirectionType::Right
                    } else {
                        gtk::DirectionType::Left
                    }
                }
                _ => {
                    assert!(direction == gtk::DirectionType::Left || direction == gtk::DirectionType::Right);
                    direction
                }
            };

            let mut nearest: Option<FocusEventData> = None;

            for candidate in self.candidates() {
                if candidate.widget == focused.widget {
                    continue;
                }

                if (direction == gtk::DirectionType::TabForward && candidate.normalized_x <= focused.normalized_x)
                    || (direction == gtk::DirectionType::TabBackward && candidate.normalized_x >= focused.normalized_x)
                {
                    continue;
                }

                if (direction == gtk::DirectionType::Left && candidate.normalized_x.abs() > focused.normalized_x.abs())
                    || (direction == gtk::DirectionType::Right
                        && candidate.normalized_x.abs() < focused.normalized_x.abs())
                {
                    continue;
                }

                let focused_line = graphene::Rect::new(0.0, focused.rect.y(), 1.0, focused.rect.height());
                let candidate_line = graphene::Rect::new(0.0, candidate.rect.y(), 1.0, candidate.rect.height());
                let candidate_intersects_vertically = focused_line.intersection(&candidate_line).is_some();

                if !forward_or_backward && !candidate_intersects_vertically {
                    continue;
                }

                let replace = match &nearest {
                    None => true,
                    Some(nearest) => {
                        (lateral == gtk::DirectionType::Left
                            && candidate.normalized_x.abs() > nearest.normalized_x.abs())
                            || (lateral == gtk::DirectionType::Right
                                && candidate.normalized_x.abs() < nearest.normalized_x.abs())
                            || (candidate.normalized_x.abs() == nearest.normalized_x.abs()
                                && ((direction == gtk::DirectionType::TabForward
                                    && candidate.rect.y() < nearest.rect.y())
                                    || (direction == gtk::DirectionType::TabBackward
                                        && candidate.rect.y() > nearest.rect.y())))
                    }
                };

                if replace {
                    nearest = Some(candidate);
                }
            }

            debug_assert!(nearest.as_ref().is_none_or(|nearest| nearest.widget != focused.widget));

            nearest.map(|nearest| nearest.widget)
        }

        fn focus_vertical_cell(&self, focused_cell: &gtk::Widget) -> bool {
            let obj = self.obj();

            if focused_cell.is_ancestor(&*obj) {
                return false;
            }

            let cell_width = obj.width() as f64 / GCAL_N_WEEKDAYS as f32 as f64;
            let row = focused_cell
                .ancestor(super::GcalMonthViewRow::static_type())
                .expect("a month cell inside a GcalMonthViewRow");

            assert!(&row != obj.upcast_ref::<gtk::Widget>());

            let Some(point) = focused_cell.compute_point(&row, &graphene::Point::new((cell_width / 2.0) as f32, 0.0))
            else {
                unreachable!("the cell has no position relative to its row");
            };

            let cell = obj.cell_at_x(point.x() as f64);

            // C passes NULL to gtk_widget_grab_focus() when there is no cell
            cell.is_some_and(|cell| cell.grab_focus())
        }

        fn focus_horizontal_cell(&self, focused_cell: &gtk::Widget, direction: gtk::DirectionType) -> bool {
            let obj = self.obj();

            let width = focused_cell.width();

            let Some(point) = focused_cell.compute_point(&*obj, &graphene::Point::new((width / 2) as f32, 0.0)) else {
                unreachable!("the cell has no position relative to the row");
            };

            let x = if direction == gtk::DirectionType::Left {
                point.x() - width as f32
            } else {
                point.x() + width as f32
            };

            let new_cell = obj.cell_at_x(x as f64);

            new_cell.is_some_and(|new_cell| new_cell.grab_focus())
        }

        fn set_up_child_widget(&self, widget: GcalEventWidget) -> ChildWidget {
            let obj = self.obj();

            widget.insert_after(&*obj, Some(&self.day_cells()[N_WEEKDAYS - 1]));

            // g_signal_connect_object(): the closure is invalidated with the row.
            let this: super::GcalMonthViewRow = (*obj).clone();
            let activate_handler = widget.connect_closure(
                "activate",
                false,
                glib::closure_local!(
                    #[watch]
                    this,
                    move |widget: GcalEventWidget| this.imp().on_event_widget_activated_cb(&widget)
                ),
            );

            ChildWidget { widget, activate_handler }
        }

        /// The first and last cells of `event`.
        fn calculate_event_cells(&self, event: &GcalEvent) -> (i32, i32) {
            let range = self.range.borrow().clone().expect("GcalMonthViewRow has a range");

            let all_day = event.all_day();
            let range_start = range.start();
            let start_date = event.date_start();
            let start_date = if all_day { start_date } else { start_date.to_local().expect("a local date") };
            let first_cell = gcal_date_time_compare_date(Some(&start_date), Some(&range_start)).max(0);

            // The logic for the end date is the same, except that we have to check
            // if the event is all day or not.
            let end_date = event.date_end();

            let end_date = if all_day {
                end_date
            } else {
                let local_end_date = end_date.to_local().expect("a local date");
                local_end_date.add_seconds(-1.0).expect("a valid date")
            };

            let mut last_cell = gcal_date_time_compare_date(Some(&end_date), Some(&range_start));

            if all_day {
                last_cell -= 1;
            }

            (first_cell, c_clamp(last_cell, first_cell, GCAL_N_WEEKDAYS - 1))
        }

        pub(super) fn prepare_layout_blocks(&self, overflows: &mut [u32; N_WEEKDAYS]) {
            assert!(self.layout_blocks_valid.get());

            let day_cells = self.day_cells();
            let mut cell_will_overflow = [false; N_WEEKDAYS];
            // guint in C; the arithmetic below wraps as C does
            let mut combined_height = [0u32; N_WEEKDAYS];
            let mut content_height = [0u32; N_WEEKDAYS];
            let mut weekday_heights = [0u32; N_WEEKDAYS];

            let n_events = self.events().n_items();

            for i in 0..N_WEEKDAYS {
                let mut content_space = day_cells[i].content_space();
                if self.ceiled_height.get() {
                    content_space -= 1;
                }
                let overflow_height = day_cells[i].overflow_height();

                combined_height[i] = content_space.wrapping_add(overflow_height) as u32;
                content_height[i] = content_space as u32;
            }

            let range = self.range.borrow().clone();
            let layout_blocks = self.layout_blocks.borrow();
            let mut blocks_per_day: [Vec<&GcalEventBlock>; N_WEEKDAYS] = Default::default();

            // Build a matrix with weekdays x blocks
            for i in 0..n_events {
                let event = self.event_at(i);

                if !event.overlaps(range.as_ref().expect("GcalMonthViewRow has a range")) {
                    continue;
                }

                let blocks = layout_blocks.get(&event).expect("layout blocks for every event");

                for block in blocks {
                    block.visible.set(true);

                    let (height, _, _, _) = block.child.widget.measure(gtk::Orientation::Vertical, -1);
                    block.height.set(height);

                    for j in 0..block.length {
                        let cell = block.cell + j;

                        blocks_per_day[cell].push(block);
                        let spacing = ((blocks_per_day[cell].len() - 1) as u32).wrapping_mul(EVENT_VERTICAL_GAP as u32);
                        weekday_heights[cell] = weekday_heights[cell].wrapping_add(block.height.get() as u32);
                        cell_will_overflow[cell] |= weekday_heights[cell].wrapping_add(spacing) > combined_height[cell];
                    }
                }
            }

            // Figure out which blocks will be visible
            let mut visible_blocks = [0u32; N_WEEKDAYS];

            for cell in 0..N_WEEKDAYS {
                for block in &blocks_per_day[cell] {
                    if block.cell != cell {
                        continue;
                    }

                    // Will this block be visible in all cells it spans?
                    for block_cell in cell..cell + block.length {
                        // One gap above each visible block
                        let available_height = if cell_will_overflow[block_cell] {
                            content_height[block_cell]
                                .wrapping_sub(visible_blocks[block_cell].wrapping_mul(EVENT_VERTICAL_GAP as u32))
                                as i32
                        } else {
                            combined_height[block_cell] as i32
                        };

                        block.visible.set(block.visible.get() & (available_height > block.height.get()));
                    }

                    for block_cell in cell..cell + block.length {
                        if block.visible.get() {
                            content_height[block_cell] = content_height[block_cell].wrapping_sub(block.height.get() as u32);
                            combined_height[block_cell] =
                                combined_height[block_cell].wrapping_sub(block.height.get() as u32);
                            visible_blocks[block_cell] += 1;
                        } else {
                            overflows[block_cell] += 1;
                        }
                    }
                }
            }
        }

        /// Takes the event widgets out of the layout blocks, which are cleared.
        fn extract_current_event_widgets(&self) -> HashMap<GcalEvent, Vec<ChildWidget>> {
            let layout_blocks = self.layout_blocks.take();

            layout_blocks
                .into_iter()
                .map(|(event, blocks)| (event, blocks.into_iter().map(|block| block.child).collect()))
                .collect()
        }

        fn return_remaining_event_widgets_to_pool(&self, event_widgets: HashMap<GcalEvent, Vec<ChildWidget>>) {
            let pool = self.event_widget_pool.get().expect("GcalMonthViewRow has an event widget pool");

            for (_event, mut widgets) in event_widgets {
                while !widgets.is_empty() {
                    let ChildWidget { widget, activate_handler } = widgets.swap_remove(0);

                    widget.disconnect(activate_handler);
                    widget.unparent();

                    pool.reclaim(&widget);
                }
            }
        }

        pub(super) fn recalculate_layout_blocks(&self) {
            assert!(!self.layout_blocks_valid.get());

            let pool = self.event_widget_pool.get().expect("GcalMonthViewRow has an event widget pool");
            let range = self.range.borrow().clone();
            let n_events = self.events().n_items();
            let mut events_at_weekday = [0u32; N_WEEKDAYS];

            let mut event_widgets = self.extract_current_event_widgets();

            let mut layout_blocks: HashMap<GcalEvent, Vec<GcalEventBlock>> = HashMap::new();

            for i in 0..n_events {
                let event = self.event_at(i);
                let range = range.as_ref().expect("GcalMonthViewRow has a range");

                if !event.overlaps(range) {
                    continue;
                }

                let (first_cell, last_cell) = self.calculate_event_cells(&event);
                assert!(last_cell >= first_cell);

                let mut blocks: Vec<GcalEventBlock> = Vec::with_capacity((last_cell - first_cell + 1) as usize);

                for cell in first_cell as usize..=last_cell as usize {
                    events_at_weekday[cell] += 1;

                    let event_will_break =
                        cell > first_cell as usize && events_at_weekday[cell] != events_at_weekday[cell - 1];

                    if blocks.is_empty() || event_will_break {
                        let child = match pick_existing_event_widget(&mut event_widgets, &event) {
                            Some(child) => child,
                            None => {
                                let event_widget = pool.take_or_create(&event);

                                self.set_up_child_widget(event_widget)
                            }
                        };

                        if !event.all_day() && !event.is_multiday() {
                            child.widget.set_timestamp_policy(GcalTimestampPolicy::Start);
                        }

                        blocks.push(GcalEventBlock {
                            child,
                            length: 1,
                            cell,
                            visible: Cell::new(false),
                            height: Cell::new(0),
                        });
                    } else {
                        blocks.last_mut().expect("a block").length += 1;
                    }
                }

                // Adjust slanted edges of multiday events
                if event.is_multiday() {
                    let range_start = range.start();
                    let adjusted_range_start = glib::DateTime::new(
                        &event.date_start().timezone(),
                        range_start.year(),
                        range_start.month(),
                        range_start.day_of_month(),
                        0,
                        0,
                        0.0,
                    )
                    .expect("a valid date");

                    for block in &blocks {
                        let block_start = adjusted_range_start.add_days(block.cell as i32).expect("a valid date");
                        let block_end = block_start.add_days(block.length as i32).expect("a valid date"); // FIXME: use end date's timezone here

                        block.child.widget.set_date_start(&block_start);
                        block.child.widget.set_date_end(&block_end);
                    }
                }

                // An event listed twice replaces its blocks; their widgets go back to the pool
                if let Some(old_blocks) = layout_blocks.insert(event.clone(), blocks) {
                    event_widgets.entry(event).or_default().extend(old_blocks.into_iter().map(|block| block.child));
                }
            }

            self.layout_blocks.replace(layout_blocks);

            self.return_remaining_event_widgets_to_pool(event_widgets);

            self.layout_blocks_valid.set(true);
        }

        pub(super) fn invalidate_layout_blocks(&self) {
            if !self.layout_blocks_valid.get() {
                return;
            }

            let obj = self.obj();

            if obj.is_mapped() {
                obj.add_tick_callback(|row, _frame_clock| {
                    let imp = row.imp();

                    if !imp.layout_blocks_valid.get() {
                        imp.recalculate_layout_blocks();
                    }

                    glib::ControlFlow::Break
                });
                obj.queue_allocate();
            }

            self.layout_blocks_valid.set(false);
        }

        /*
         * Callbacks
         */

        fn filter_by_range_cb(&self, item: &glib::Object) -> bool {
            let event = item.downcast_ref::<GcalEvent>().expect("a GcalEvent");

            let range = self.range.borrow();
            let Some(range) = range.as_ref() else {
                return false;
            };

            event.overlaps(range)
        }

        fn on_event_widget_activated_cb(&self, widget: &GcalEventWidget) {
            self.obj().emit_by_name::<()>("event-activated", &[widget]);
        }
    }

    impl ObjectImpl for GcalMonthViewRow {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // Whether the row should negate the compensated pixel when allocating overflow.
                    //
                    // This property should only be set to TRUE if the height of GcalMonthView
                    // is not divisible by the amount of visible rows, and this row's height is being
                    // allocated an additional pixel.
                    glib::ParamSpecBoolean::builder("ceiled-height").explicit_notify().build(),
                    glib::ParamSpecBoxed::builder::<GcalRange>("range").explicit_notify().build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "ceiled-height" => self.obj().ceiled_height().to_value(),
                "range" => self.range.borrow().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "ceiled-height" => self.obj().set_ceiled_height(value.get().expect("a boolean")),
                "range" => match value.get::<Option<GcalRange>>().expect("a GcalRange") {
                    Some(range) => self.obj().set_range(&range),
                    None => glib::g_critical!(
                        G_LOG_DOMAIN,
                        "gcal_month_view_row_set_range: assertion 'range != NULL' failed"
                    ),
                },
                _ => unreachable!(),
            }
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("event-activated")
                        .run_first()
                        .param_types([GcalEventWidget::static_type()])
                        .build(),
                    Signal::builder("cell-activated")
                        .run_first()
                        .param_types([GcalMonthCell::static_type()])
                        .build(),
                    Signal::builder("show-overflow")
                        .run_first()
                        .param_types([GcalMonthCell::static_type()])
                        .build(),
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
            let events = gtk::FilterListModel::new(None::<gio::ListModel>, Some(filter));
            let weak = obj.downgrade();
            events.connect_items_changed(move |_, _, _, _| {
                if let Some(obj) = weak.upgrade() {
                    obj.imp().invalidate_layout_blocks();
                }
            });
            self.events.set(events).expect("constructed once");

            self.layout_blocks_valid.set(true);

            let mut day_cells = Vec::with_capacity(N_WEEKDAYS);

            for i in 0..N_WEEKDAYS {
                let cell = GcalMonthCell::new();
                cell.set_overflow(0);
                cell.set_parent(&*obj);

                let weak = obj.downgrade();
                cell.connect_show_overflow(move |cell, _button| {
                    if let Some(obj) = weak.upgrade() {
                        obj.emit_by_name::<()>("show-overflow", &[cell]);
                    }
                });

                let weak = obj.downgrade();
                cell.connect_activate(move |cell| {
                    if let Some(obj) = weak.upgrade() {
                        obj.emit_by_name::<()>("cell-activated", &[cell]);
                    }
                });

                cell.update_relation(&[gtk::accessible::Relation::ColIndex(i as i32 + 1)]);

                day_cells.push(cell);
            }

            self.day_cells.set(day_cells).unwrap_or_else(|_| unreachable!("constructed once"));
        }

        fn dispose(&self) {
            if let Some(day_cells) = self.day_cells.get() {
                for cell in day_cells {
                    cell.unparent();
                }
            }

            for (_event, blocks) in self.layout_blocks.take() {
                for block in blocks {
                    block.child.widget.unparent();
                }
            }
        }
    }

    impl WidgetImpl for GcalMonthViewRow {
        fn map(&self) {
            self.parent_map();

            if !self.layout_blocks_valid.get() {
                self.recalculate_layout_blocks();
            }
        }

        fn focus(&self, direction: gtk::DirectionType) -> bool {
            let obj = self.obj();

            let focused = obj.root().and_then(|root| root.focus());

            let Some(focused) = focused else {
                return self.parent_focus(direction);
            };

            if !focused.is_ancestor(&*obj) {
                match direction {
                    gtk::DirectionType::TabForward => {
                        return match self.find_first_event_widget() {
                            Some(new_focus) => new_focus.grab_focus(),
                            None => false,
                        };
                    }
                    gtk::DirectionType::TabBackward => {
                        return match self.find_last_event_widget() {
                            Some(new_focus) => new_focus.grab_focus(),
                            None => false,
                        };
                    }
                    _ => {}
                }
            }

            let overflow_focused = is_overflow_focused(&focused);
            let cell = focused.ancestor(GcalMonthCell::static_type());

            if let Some(cell) = cell.filter(|_| !overflow_focused) {
                match direction {
                    gtk::DirectionType::Up | gtk::DirectionType::Down => return self.focus_vertical_cell(&cell),
                    gtk::DirectionType::Left | gtk::DirectionType::Right => {
                        return self.focus_horizontal_cell(&cell, direction);
                    }
                    _ => {}
                }
            }

            if focused.is::<GcalEventWidget>() || overflow_focused {
                let focus_event_data = self.create_focus_event_data(&focused);

                match direction {
                    gtk::DirectionType::TabForward | gtk::DirectionType::TabBackward => {
                        if let Some(new_focus) = self.find_nearest_vertical_event_widget(&focus_event_data, direction) {
                            return new_focus.grab_focus();
                        }

                        if let Some(new_focus) = self.find_nearest_horizontal_event_widget(&focus_event_data, direction)
                        {
                            return new_focus.grab_focus();
                        }

                        return false;
                    }
                    gtk::DirectionType::Up | gtk::DirectionType::Down => {
                        return match self.find_nearest_vertical_event_widget(&focus_event_data, direction) {
                            Some(new_focus) => new_focus.grab_focus(),
                            None => false,
                        };
                    }
                    gtk::DirectionType::Left | gtk::DirectionType::Right => {
                        return match self.find_nearest_horizontal_event_widget(&focus_event_data, direction) {
                            Some(new_focus) => new_focus.grab_focus(),
                            None => false,
                        };
                    }
                    _ => {}
                }
            }

            self.parent_focus(direction)
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let mut minimum = 0;
            let mut natural = 0;

            for cell in self.day_cells() {
                let (child_minimum, child_natural, _, _) = cell.measure(orientation, for_size);

                if orientation == gtk::Orientation::Horizontal {
                    minimum += child_minimum;
                    natural += child_natural;
                } else {
                    minimum = minimum.max(child_minimum);
                    natural = natural.max(child_natural);
                }
            }

            (minimum, natural, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let obj = self.obj();
            let day_cells = self.day_cells();

            let is_ltr = obj.direction() != gtk::TextDirection::Rtl;
            // width / (float) GCAL_N_WEEKDAYS
            let cell_width = (width as f32 / GCAL_N_WEEKDAYS as f32) as f64;

            // Month cells
            for i in 0..N_WEEKDAYS {
                let x = (cell_width * i as f64).round() as i32;
                let allocation = gtk::Allocation::new(x, 0, ((cell_width * (i + 1) as f64).round() - x as f64) as i32, height);

                let cell = if is_ltr { &day_cells[i] } else { &day_cells[N_WEEKDAYS - i - 1] };
                cell.size_allocate(&allocation, baseline);
            }

            // Event widgets
            if self.layout_blocks_valid.get() {
                let mut cell_y = [0f64; N_WEEKDAYS];
                let mut overflows = [0u32; N_WEEKDAYS];

                self.prepare_layout_blocks(&mut overflows);

                let n_events = self.events().n_items();
                let range = self.range.borrow().clone();
                let layout_blocks = self.layout_blocks.borrow();

                for i in 0..n_events {
                    let event = self.event_at(i);

                    if !event.overlaps(range.as_ref().expect("GcalMonthViewRow has a range")) {
                        continue;
                    }

                    let blocks = layout_blocks.get(&event).expect("layout blocks for every event");

                    for block in blocks {
                        let block_height = block.height.get();

                        let start_cell = if is_ltr {
                            block.cell as i32
                        } else {
                            GCAL_N_WEEKDAYS - block.cell as i32 - block.length as i32
                        };
                        let end_cell = start_cell + block.length as i32;
                        let header_height = day_cells[block.cell].header_height();
                        // One gap per block above
                        let spacing = (cell_y[block.cell] / block_height as f64 * EVENT_VERTICAL_GAP as f64) as i32;

                        let x = (start_cell as f64 * cell_width - if is_ltr { 0 } else { SEPARATOR_OFFSET } as f64).round()
                            as i32;
                        let y = (cell_y[block.cell] + header_height as f64 + spacing as f64) as i32;
                        let width = ((end_cell as f64 * cell_width).round() - x as f64
                            + if is_ltr { SEPARATOR_OFFSET } else { 0 } as f64) as i32;

                        let allocation = gtk::Allocation::new(x, y, width, block_height);

                        block.child.widget.set_child_visible(block.visible.get());
                        block.child.widget.size_allocate(&allocation, baseline);

                        for j in 0..block.length {
                            cell_y[block.cell + j] += block_height as f64;
                        }
                    }
                }

                drop(layout_blocks);

                for i in 0..N_WEEKDAYS {
                    day_cells[i].set_overflow(overflows[i]);
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct GcalMonthViewRow(ObjectSubclass<imp::GcalMonthViewRow>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl GcalMonthViewRow {
    pub fn new(event_widget_pool: &GcalEventWidgetPool) -> GcalMonthViewRow {
        let obj: GcalMonthViewRow = glib::Object::new();
        obj.imp().event_widget_pool.set(event_widget_pool.clone()).expect("a new row has no pool");

        obj
    }

    /// `None` until `set_range` is called.
    pub fn range(&self) -> Option<GcalRange> {
        self.imp().range.borrow().clone()
    }

    pub fn set_range(&self, range: &GcalRange) {
        let imp = self.imp();

        if imp.range.borrow().as_ref().is_some_and(|current| current.compare(range) == 0) {
            return;
        }

        imp.range.replace(Some(range.clone()));

        let start = range.start();
        for (i, cell) in imp.day_cells().iter().enumerate() {
            let day = start.add_days(i as i32).expect("a valid date");
            cell.set_date(&day);
        }

        let filter = imp.events().filter().expect("a custom filter");
        assert!(filter.is::<gtk::CustomFilter>());
        filter.changed(gtk::FilterChange::Different);

        self.notify("range");
    }

    pub fn set_model(&self, model: Option<&gio::ListModel>) {
        let imp = self.imp();

        imp.events().set_model(model);
        imp.invalidate_layout_blocks();
    }

    pub fn children_by_uuid(&self, mod_: GcalRecurrenceModType, uuid: &str) -> Vec<GcalEventWidget> {
        gcal_util_filter_children_by_uid_and_modtype(self, mod_, uuid)
    }

    /// The day cell under `x`, `None` outside the row.
    pub fn cell_at_x(&self, x: f64) -> Option<GcalMonthCell> {
        let width = self.width();
        if x < 0.0 || x > width as f64 {
            return None;
        }

        let column = (GCAL_N_WEEKDAYS as f32 as f64 * x / width as f64).floor() as i32;

        // C reads past day_cells when x equals the width
        if column >= GCAL_N_WEEKDAYS {
            return None;
        }

        let day_cells = self.imp().day_cells();

        if self.direction() != gtk::TextDirection::Rtl {
            Some(day_cells[column as usize].clone())
        } else {
            Some(day_cells[(GCAL_N_WEEKDAYS - column - 1) as usize].clone())
        }
    }

    /// Marks the cells inside `selection_range` selected; `None` clears the selection.
    pub fn update_selection(&self, selection_range: Option<&GcalRange>) {
        for month_cell in self.imp().day_cells() {
            let cell_date = month_cell.date();
            let selected = selection_range
                .is_some_and(|range| cell_date.as_ref().is_some_and(|date| range.contains_datetime(date)));

            month_cell.set_selected(selected);
        }
    }

    /// Focuses the day cell under the event widget `widget`.
    pub fn focus_underlying_cell(&self, widget: &impl IsA<gtk::Widget>) -> bool {
        let widget = widget.as_ref();

        assert!(widget.is_ancestor(self));

        let data = self.imp().create_focus_event_data(widget);

        // In RTL the focal x is the right edge, the first pixel of the next cell
        let x = data.normalized_x.abs() - if self.direction() == gtk::TextDirection::Rtl { 1 } else { 0 };
        let cell = self.cell_at_x(x as f64);

        // C passes NULL to gtk_widget_grab_focus() when there is no cell
        cell.is_some_and(|cell| cell.grab_focus())
    }

    /// Focuses the first event widget over the cell `widget`.
    pub fn focus_overlaying_event(&self, widget: &impl IsA<gtk::Widget>) -> bool {
        let widget = widget.as_ref();

        let cell = widget.downcast_ref::<GcalMonthCell>().expect("a GcalMonthCell");
        assert!(widget.is_ancestor(self));

        let Some(rect) = widget.compute_bounds(self) else {
            unreachable!("the cell has no bounds relative to the row");
        };

        let x = rect.x() as f64 + rect.width() as f64 / 2.0;
        let y = rect.y() as f64 + cell.header_height() as f64;

        let picked_widget = self.pick(x, y, gtk::PickFlags::DEFAULT).expect("a widget under the cell header");

        let event_widget = picked_widget.ancestor(GcalEventWidget::static_type());

        match event_widget {
            Some(event_widget) => event_widget.grab_focus(),
            None => false,
        }
    }

    /// Whether the row negates the compensated pixel.
    pub fn ceiled_height(&self) -> bool {
        self.imp().ceiled_height.get()
    }

    /// Sets whether the row should negate the compensated pixel. See the "ceiled-height" property.
    pub fn set_ceiled_height(&self, ceiled_height: bool) {
        let imp = self.imp();

        if imp.ceiled_height.get() == ceiled_height {
            return;
        }

        imp.ceiled_height.set(ceiled_height);

        self.notify("ceiled-height");
    }

    pub fn connect_event_activated<F: Fn(&Self, &GcalEventWidget) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("event-activated", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            let event_widget = args[1].get::<GcalEventWidget>().unwrap();
            f(&obj, &event_widget);
            None
        })
    }

    pub fn connect_cell_activated<F: Fn(&Self, &GcalMonthCell) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("cell-activated", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            let cell = args[1].get::<GcalMonthCell>().unwrap();
            f(&obj, &cell);
            None
        })
    }

    pub fn connect_show_overflow<F: Fn(&Self, &GcalMonthCell) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("show-overflow", false, move |args| {
            let obj = args[0].get::<Self>().unwrap();
            let cell = args[1].get::<GcalMonthCell>().unwrap();
            f(&obj, &cell);
            None
        })
    }
}
