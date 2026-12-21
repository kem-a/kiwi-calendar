// gcal-window.c
//
// Copyright (C) 2015 Erick Pérez Castellanos <erickpc@gnome.org>
// Copyright (C) 2014-2020 Georges Basile Stavracas Neto <georges.stavracas@gmail.com>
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

//! GcalWindow is the main window of Kiwi Calendar, and contains the views, the source dialog,
//! the edit dialog, and manages the calendar toggler popover menu.
//!
//! Besides that, GcalWindow is also responsible for GcalQuickAddPopover, and it responds to the
//! GcalView "create-event" signal by positioning the quick add popover at the requested position.
//!
//! When an event is clicked, the views send the "event-activated" signal. GcalWindow responds
//! to this signal opening GcalEventEditorDialog with the clicked event. When the dialog removes
//! an event, GcalWindow hides its widgets and removes it when the undo toast goes away.
//!
//! Not ported: the C struct's write-only or unused fields (`event_creation_data`, `rtl`,
//! `open_edit_dialog`, `click_outside_handler_id`, `in_key_press`, `drop_status_page`).

use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use glib::translate::{IntoGlib, ToGlibPtr};
use gtk::{gdk, graphene};

use crate::config::PROFILE;
use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::core::event::GcalEvent;
use crate::core::manager::GcalManager;
use crate::core::range::GcalRange;
use crate::core::recurrence::GcalRecurrenceModType;
use crate::core::timeline::GcalTimeline;
use crate::enums::GcalWindowView;
use crate::gui::application::GcalApplication;
use crate::gui::calendar_list::GcalCalendarList;
use crate::gui::calendar_management::calendar_management_dialog::GcalCalendarManagementDialog;
use crate::gui::calendar_navigation_button::GcalCalendarNavigationButton;
use crate::gui::common::date_chooser::GcalDateChooser;
use crate::gui::drop_overlay::GcalDropOverlay;
use crate::gui::event_editor::event_editor_dialog::GcalEventEditorDialog;
use crate::gui::event_widget::{GcalEventPreviewAction, GcalEventWidget};
use crate::gui::importer::import_dialog::GcalImportDialog;
use crate::gui::quick_add_popover::GcalQuickAddPopover;
use crate::gui::search_button::GcalSearchButton;
use crate::gui::sync_indicator::GcalSyncIndicator;
use crate::gui::views::agenda_view::GcalAgendaView;
use crate::gui::views::month_view::GcalMonthView;
use crate::gui::views::view::{GcalView, GcalViewExt};
use crate::gui::views::week_view::GcalWeekView;
use crate::gui::weather_settings::GcalWeatherSettings;
use crate::i18n::{c_format, gettext};
use crate::utils::date_time_utils::gcal_set_date_time;
use crate::utils::utils::{
    gcal_default_application, gcal_util_build_component_from_details, gcal_util_launch_gnome_settings,
};

const G_LOG_DOMAIN: &str = "GcalWindow";

const N_VIEWS: i32 = GcalWindowView::NViews as i32;

/// The pending removal: the toast and its "event" and "modifier" data.
struct DeleteEventToast {
    toast: adw::Toast,
    event: GcalEvent,
    modifier: GcalRecurrenceModType,
}

#[derive(Default)]
struct FileFilterResult {
    ics_files: Vec<gio::File>,
    invalid_files: Vec<gio::File>,
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/gui/gcal-window.ui")]
    pub struct GcalWindow {
        /* upper level widgets */
        #[template_child]
        pub(super) agenda_page: TemplateChild<adw::ViewStackPage>,
        #[template_child]
        pub(super) header_bar: TemplateChild<adw::HeaderBar>,
        #[template_child]
        pub(super) overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub(super) views_stack: TemplateChild<adw::ViewStack>,
        #[template_child]
        pub(super) week_view: TemplateChild<GcalWeekView>,
        #[template_child]
        pub(super) month_view: TemplateChild<GcalMonthView>,
        #[template_child]
        pub(super) agenda_view: TemplateChild<GcalAgendaView>,
        #[template_child]
        pub(super) date_chooser: TemplateChild<GcalDateChooser>,
        #[template_child]
        pub(super) sync_indicator: TemplateChild<GcalSyncIndicator>,
        #[template_child]
        pub(super) search_button: TemplateChild<GcalSearchButton>,
        #[template_child]
        pub(super) split_view: TemplateChild<adw::OverlaySplitView>,

        /* header_bar widgets */
        #[template_child]
        pub(super) calendars_list: TemplateChild<GcalCalendarList>,
        #[template_child]
        pub(super) menu_button: TemplateChild<gtk::MenuButton>,

        #[template_child]
        pub(super) event_editor: TemplateChild<GcalEventEditorDialog>,
        #[template_child]
        pub(super) calendar_management: TemplateChild<GcalCalendarManagementDialog>,
        pub(super) import_dialog: glib::WeakRef<GcalImportDialog>,

        pub(super) last_focused_widget: glib::WeakRef<gtk::Widget>,

        /* new event popover widgets */
        #[template_child]
        pub(super) quick_add_popover: TemplateChild<GcalQuickAddPopover>,

        pub(super) subscribed: Cell<bool>,

        pub(super) active_view: Cell<GcalWindowView>,

        pub(super) active_date: RefCell<Option<glib::DateTime>>,

        /* states */
        pub(super) new_event_mode: Cell<bool>,

        // Shared with the toast's "dismissed" handler, which C connects without a reference
        pub(super) delete_event_toast: Rc<RefCell<Option<DeleteEventToast>>>,

        pub(super) open_edit_dialog_timeout_id: RefCell<Option<glib::SourceId>>,

        /* weather management */
        #[template_child]
        pub(super) weather_settings: TemplateChild<GcalWeatherSettings>,

        /* CSS */
        pub(super) colors_provider: OnceCell<gtk::CssProvider>,

        /* File drop */
        #[template_child]
        pub(super) drop_overlay: TemplateChild<GcalDropOverlay>,
        #[template_child]
        pub(super) drop_target: TemplateChild<gtk::DropTarget>,

        // g_signal_connect_object() handlers on the context and the manager
        pub(super) object_handlers: RefCell<Vec<(glib::Object, glib::SignalHandlerId)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalWindow {
        const NAME: &'static str = "GcalWindow";
        type Type = super::GcalWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            GcalAgendaView::ensure_type();
            GcalCalendarList::ensure_type();
            GcalCalendarNavigationButton::ensure_type();
            GcalDateChooser::ensure_type();
            GcalEventEditorDialog::ensure_type();
            GcalCalendarManagementDialog::ensure_type();
            GcalManager::ensure_type();
            GcalMonthView::ensure_type();
            GcalQuickAddPopover::ensure_type();
            GcalSyncIndicator::ensure_type();
            GcalSearchButton::ensure_type();
            GcalWeatherSettings::ensure_type();
            GcalWeekView::ensure_type();
            GcalDropOverlay::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            // SAFETY: only the private struct is touched; the template's bindings read the date.
            unsafe { obj.as_ref() }.imp().active_date.replace(Some(now_local()));

            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalWindow {
        /*
         * Callbacks
         */

        #[template_callback(function)]
        fn get_previous_date_icon(view: Option<gtk::Widget>) -> String {
            match time_direction(view) {
                gtk::Orientation::Vertical => "go-up-symbolic".to_owned(),
                gtk::Orientation::Horizontal => "go-previous-symbolic".to_owned(),
                _ => unreachable!(),
            }
        }

        // C crashes on a NULL name; here the tooltip goes away
        #[template_callback(function)]
        fn get_previous_date_tooltip(view_name: Option<&str>) -> Option<String> {
            Some(match view_name? {
                "week" => gettext("Previous Week"),
                "month" => gettext("Previous Month"),
                "agenda" => gettext("Yesterday"),
                _ => unreachable!(),
            })
        }

        #[template_callback(function)]
        fn get_next_date_icon(view: Option<gtk::Widget>) -> String {
            match time_direction(view) {
                gtk::Orientation::Vertical => "go-down-symbolic".to_owned(),
                gtk::Orientation::Horizontal => "go-next-symbolic".to_owned(),
                _ => unreachable!(),
            }
        }

        #[template_callback(function)]
        fn get_next_date_tooltip(view_name: Option<&str>) -> Option<String> {
            Some(match view_name? {
                "week" => gettext("Next Week"),
                "month" => gettext("Next Month"),
                "agenda" => gettext("Tomorrow"),
                _ => unreachable!(),
            })
        }

        // Bound as in C, though the blueprint does not use it
        #[template_callback(function)]
        fn content_title(active_view: GcalWindowView) -> String {
            match active_view {
                GcalWindowView::Week => gettext("Week"),
                GcalWindowView::Month => gettext("Month"),
                GcalWindowView::Agenda => gettext("Agenda"),
                _ => gettext("Calendar"),
            }
        }

        // Hides the sidebar on collapse and shows it again on uncollapse, animated. Until
        // constructed() pins it, the unpinned sidebar does this itself without animation.
        #[template_callback]
        fn on_split_view_collapsed_changed(split_view: &adw::OverlaySplitView, _pspec: &glib::ParamSpec, _window: &super::GcalWindow) {
            if split_view.is_pin_sidebar() {
                show_sidebar_unless_collapsed(split_view);
            }
        }

        // The narrow layout has no sidebar button, so an open overlay sidebar is closed
        #[template_callback]
        fn on_narrow_breakpoint_applied(_breakpoint: &adw::Breakpoint, window: &super::GcalWindow) {
            show_sidebar_unless_collapsed(&window.imp().split_view);
        }

        #[template_callback]
        fn on_breakpoint_changed(_object: &glib::Object, _pspec: &glib::ParamSpec, window: &super::GcalWindow) {
            let imp = window.imp();
            let active_view = imp.active_view.get() as i32;
            let mut view = active_view;

            while !imp.views_stack.page(&imp.view(window_view(view))).is_visible() {
                view -= 1;

                if view < 0 {
                    view += N_VIEWS;
                }

                if view == active_view {
                    return;
                }
            }

            if active_view != view {
                let view = window_view(view);

                imp.active_view.set(view);
                imp.views_stack.set_visible_child(&imp.view(view));
                window.notify("active-view");
            }
        }

        #[template_callback]
        fn view_changed(_views_stack: &adw::ViewStack, _pspec: &glib::ParamSpec, window: &super::GcalWindow) {
            let imp = window.imp();

            // XXX: this is the destruction process
            if !imp.views_stack.get_visible() {
                return;
            }

            // As there are no guarantees for the order of AdwBreakpoint setters,
            // it is possible that the agenda view disappears before the month and
            // week views reappears, and vice versa.
            let Some(name) = imp.views_stack.visible_child_name() else {
                return;
            };

            let eklass = glib::EnumClass::new::<GcalWindowView>();
            let eval = eklass.value_by_nick(&name).expect("a GcalWindowView nick");

            let view_type = window_view(eval.value());

            imp.active_view.set(view_type);
            imp.update_today_action_enabled();
            window.notify("active-view");
        }

        /* Event creation related */

        // C declares a GtkButton; the template connects the popover's "closed"
        #[template_callback]
        fn close_new_event_widget(_popover: &gtk::Popover, window: &super::GcalWindow) {
            window.imp().set_new_event_mode(false);
        }

        #[template_callback]
        fn create_event_detailed_cb(_view: &GcalView, range: GcalRange, window: &super::GcalWindow) {
            let context = gcal_default_application().context();

            let manager = context.manager();
            let range_start = range.start();
            let range_end = range.end();
            let comp = gcal_util_build_component_from_details("", &range_start, Some(&range_end));
            let default_calendar = manager.default_calendar();
            let event = GcalEvent::new(default_calendar.as_ref(), &comp).expect("a component with a start date");

            window.imp().event_editor.present_event(window, &event, true);
        }

        #[template_callback]
        fn active_date_changed_cb(&self) {
            self.update_active_date(&GcalViewExt::date(&*self.date_chooser));
        }

        #[template_callback]
        fn edit_event(_popover: &GcalQuickAddPopover, event: &GcalEvent, window: &super::GcalWindow) {
            window.imp().event_editor.present_event(window, event, true);
        }

        #[template_callback(name = "event_activated")]
        fn event_activated_cb(_view: &GcalView, event_widget: &GcalEventWidget, window: &super::GcalWindow) {
            window.imp().event_activated(event_widget);
        }

        /* new-event interaction: second variant */
        #[template_callback]
        fn show_new_event_widget(_view: &GcalView, range: GcalRange, x: f64, y: f64, window: &super::GcalWindow) {
            let imp = window.imp();

            let root = window.root().expect("the window is a root");
            imp.last_focused_widget.set(root.focus().as_ref());

            /* 1st and 2nd steps */
            imp.set_new_event_mode(true);

            glib::g_debug!(G_LOG_DOMAIN, "Quick add popover position ({:.6}, {:.6})", x, y);

            /* Set up the quick add popover's dates */
            imp.quick_add_popover.set_range(&range);

            /* Position and place the quick add popover */
            let p = imp
                .view(imp.active_view.get())
                .compute_point(window, &graphene::Point::new(x as f32, y as f32))
                .expect("the views are inside the window");

            /* Place popover over the given (x,y) position */
            let rect = gdk::Rectangle::new(p.x() as i32, p.y() as i32, 1, 1);

            imp.quick_add_popover.set_pointing_to(Some(&rect));
            imp.quick_add_popover.popup();
        }

        /* Edit dialog related */

        // C passes the mod type as a plain int
        #[template_callback]
        fn on_event_editor_dialog_remove_event_cb(
            _edit_dialog: &GcalEventEditorDialog,
            event: &GcalEvent,
            modifier: i32,
            window: &super::GcalWindow,
        ) {
            let imp = window.imp();
            let modifier = GcalRecurrenceModType::try_from(modifier).unwrap_or_default();

            // Dismissing runs on_toast_dismissed_cb(), which removes the previous event
            let previous_toast = imp.delete_event_toast.borrow().as_ref().map(|pending| pending.toast.clone());
            let has_deleted_event = previous_toast.is_some();
            if let Some(previous_toast) = previous_toast {
                previous_toast.dismiss();
            }
            imp.delete_event_toast.replace(None);

            let toast = adw::Toast::new(&if has_deleted_event {
                gettext("Another event deleted")
            } else {
                gettext("Event deleted")
            });
            toast.set_timeout(5);
            toast.set_button_label(Some(&gettext("_Undo")));
            toast.set_action_name(Some("win.undo-delete-event"));

            let delete_event_toast = imp.delete_event_toast.clone();
            let toast_event = event.clone();
            toast.connect_dismissed(move |_| on_toast_dismissed_cb(&delete_event_toast, &toast_event, modifier));

            imp.overlay.add_toast(toast.clone());
            imp.delete_event_toast.replace(Some(DeleteEventToast {
                toast,
                event: event.clone(),
                modifier,
            }));

            /* hide widget of the event */
            let uid = event.uid();
            let view = imp.view(imp.active_view.get());
            let widgets = view.children_by_uuid(modifier, &uid);
            let agenda_view_widgets = GcalViewExt::children_by_uuid(&*imp.agenda_view, modifier, &uid);
            let date_chooser_widgets = GcalViewExt::children_by_uuid(&*imp.date_chooser, modifier, &uid);

            for widget in widgets.iter().chain(&agenda_view_widgets).chain(&date_chooser_widgets) {
                widget.set_visible(false);
            }
        }

        /* Drop Target related */

        #[template_callback]
        fn on_drop_target_accept_cb(_target: &gtk::DropTarget, drop: &gdk::Drop, _window: &super::GcalWindow) -> bool {
            let drag = drop.drag();
            let formats = drop.formats();

            // If drag is NULL, it means we are not receiving the from an external application/window,
            // but from internal sources, i.e, dragging events
            let is_external = drag.is_none();
            is_external && formats.contains_type(gdk::FileList::static_type())
        }

        #[template_callback]
        fn on_drop_target_drop_cb(
            _target: &gtk::DropTarget,
            value: &glib::Value,
            _x: f64,
            _y: f64,
            window: &super::GcalWindow,
        ) -> bool {
            // SAFETY: the "drop" argument is a G_TYPE_VALUE, which boxes the dropped GValue.
            let value = unsafe {
                &*(glib::gobject_ffi::g_value_get_boxed(value.to_glib_none().0) as *const glib::Value)
            };
            let file_list = value.get::<gdk::FileList>().expect("a GdkFileList");

            window.imp().filter_ics_files(file_list.files());

            true
        }

        /* Change date related */

        #[template_callback]
        fn on_back_button_pressed_cb(
            _gesture_click: &gtk::GestureClick,
            _n_press: i32,
            _x: f64,
            _y: f64,
            window: &super::GcalWindow,
        ) {
            window.imp().switch_prev_view();
        }

        #[template_callback]
        fn on_forward_button_pressed_cb(
            _gesture_click: &gtk::GestureClick,
            _n_press: i32,
            _x: f64,
            _y: f64,
            window: &super::GcalWindow,
        ) {
            window.imp().switch_next_view();
        }
    }

    impl GcalWindow {
        /*
         * Auxiliary methods
         */

        /// `self->views[view]`.
        pub(super) fn view(&self, view: GcalWindowView) -> GcalView {
            match view {
                GcalWindowView::Week => self.week_view.get().upcast(),
                GcalWindowView::Month => self.month_view.get().upcast(),
                GcalWindowView::Agenda => self.agenda_view.get().upcast(),
                GcalWindowView::NViews => unreachable!("GCAL_WINDOW_VIEW_N_VIEWS is not a view"),
            }
        }

        fn update_today_action_enabled(&self) {
            let now = now_local();

            let enabled = match self.active_view.get() {
                GcalWindowView::Week | GcalWindowView::Month | GcalWindowView::Agenda => {
                    let active_date = self.active_date.borrow().clone().expect("an active date");

                    active_date.ymd() != now.ymd()
                }
                _ => true,
            };

            let action = self
                .obj()
                .lookup_action("today")
                .and_downcast::<gio::SimpleAction>()
                .expect("the win.today action");
            action.set_enabled(enabled);
        }

        pub(super) fn focus_last_focused_widget(&self) {
            if let Some(widget) = self.last_focused_widget.upgrade() {
                if widget.grab_focus() {
                    self.last_focused_widget.set(None);
                }
            }
        }

        fn maybe_add_subscribers_to_timeline(&self) {
            if self.subscribed.get() {
                return;
            }

            let timeline = timeline();
            timeline.add_subscriber(&*self.week_view);
            timeline.add_subscriber(&*self.month_view);
            timeline.add_subscriber(&*self.date_chooser);

            self.subscribed.set(true);
        }

        pub(super) fn update_active_date(&self, date: &glib::DateTime) {
            let new_date = glib::DateTime::new(&date.timezone(), date.year(), date.month(), date.day_of_month(), 0, 0, 0.0)
                .expect("midnight of the active date");

            let new_date_string = new_date.format("%x %X %z").unwrap_or_default();
            glib::g_debug!(G_LOG_DOMAIN, "Updating active date to {}", new_date_string);

            if !gcal_set_date_time(&self.active_date, Some(&new_date)) {
                return;
            }

            self.update_today_action_enabled();

            self.maybe_add_subscribers_to_timeline();

            self.obj().notify("active-date");
        }

        fn recalculate_calendar_colors_css(&self) {
            let context = gcal_default_application().context();
            let mut css_colors = String::new();

            let manager = context.manager();
            let calendars = manager.calendars();
            for calendar in &calendars {
                let color = calendar.color();
                let color_str = color.to_str();
                let color_id = glib::Quark::from_str(color_str.as_str());

                css_colors.push_str(&format!(
                    ".color-{} {{ --event-bg-color: {}; }}\n",
                    color_id.into_glib(),
                    color_str
                ));
            }

            self.colors_provider.get().expect("the colors provider").load_from_string(&css_colors);
        }

        fn load_css_providers(&self) {
            let display = WidgetExt::display(&*self.obj());

            /* Calendar olors */
            let colors_provider = gtk::CssProvider::new();
            gtk::style_context_add_provider_for_display(
                &display,
                &colors_provider,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
            );
            let _ = self.colors_provider.set(colors_provider);
        }

        fn filter_ics_files(&self, files: Vec<gio::File>) {
            // C keeps no reference to the window while the task runs
            let window = self.obj().downgrade();

            glib::MainContext::ref_thread_default().spawn_local(async move {
                let filter_result = gio::spawn_blocking(move || filter_ics_files_thread(files)).await;

                let (Ok(filter_result), Some(window)) = (filter_result, window.upgrade()) else {
                    return;
                };

                window.imp().on_ics_files_filtered_cb(filter_result);
            });
        }

        fn switch_next_view(&self) {
            let current_view = self.view(self.active_view.get());
            let next_date = current_view.next_date();

            self.update_active_date(&next_date);
        }

        fn switch_prev_view(&self) {
            let current_view = self.view(self.active_view.get());
            let previous_date = current_view.previous_date();

            self.update_active_date(&previous_date);
        }

        fn add_or_remove_agenda_view_to_timeline(&self) {
            let timeline = timeline();

            if self.agenda_page.is_visible() {
                timeline.add_subscriber(&*self.agenda_view);
            } else {
                timeline.remove_subscriber(&*self.agenda_view);
            }
        }

        /*
         * Callbacks
         */

        fn on_view_action_activated(&self, param: Option<&glib::Variant>) {
            let obj = self.obj();
            let active_view = self.active_view.get() as i32;

            let mut view = param.and_then(|param| param.get::<i32>()).expect("an int32 parameter");

            // -1 means next view, -2 means previous view
            if view == -1 {
                view = active_view + 1;
            } else if view == -2 {
                view = active_view - 1;
            }

            let view = window_view(view.clamp(0, N_VIEWS - 1));

            if self.views_stack.page(&self.view(view)).is_visible() {
                self.active_view.set(view);
                self.views_stack.set_visible_child(&self.view(view));

                obj.notify("active-view");
            }
        }

        fn on_window_new_event_cb(&self) {
            let context = gcal_default_application().context();

            let active_date = self.active_date.borrow().clone().expect("an active date");
            let start = glib::DateTime::from_utc(
                active_date.year(),
                active_date.month(),
                active_date.day_of_month(),
                0,
                0,
                0.0,
            )
            .expect("a valid date");
            let end = start.add_days(1).expect("a valid date");

            let manager = context.manager();
            let comp = gcal_util_build_component_from_details("", &start, Some(&end));
            let default_calendar = manager.default_calendar();
            let event = GcalEvent::new(default_calendar.as_ref(), &comp).expect("a component with a start date");

            self.event_editor.present_event(&*self.obj(), &event, true);
        }

        fn on_window_undo_delete_event_cb(&self) {
            let pending = self
                .delete_event_toast
                .borrow()
                .as_ref()
                .map(|pending| (pending.event.clone(), pending.modifier));

            let Some((event, modifier)) = pending else {
                return;
            };

            /* Show the hidden to-be-deleted events */
            let widgets = self.view(self.active_view.get()).children_by_uuid(modifier, &event.uid());

            for widget in &widgets {
                widget.set_visible(true);
            }

            self.delete_event_toast.replace(None);
        }

        fn on_week_start_day_changed_cb(&self) {
            for i in 0..N_VIEWS {
                self.view(window_view(i)).first_weekday_changed();
            }
        }

        fn set_new_event_mode(&self, enabled: bool) {
            self.new_event_mode.set(enabled);
            self.obj().notify("new-event-mode");

            // C also checks that the view exists; it always does
            if !enabled {
                self.view(self.active_view.get()).clear_marks();
                self.focus_last_focused_widget();
            }

            /* XXX: here we could disable clicks from the views, yet */
            /* for now we relaunch the new-event widget */
            if !enabled && self.quick_add_popover.is_visible() {
                self.quick_add_popover.set_visible(false);
            }
        }

        fn event_preview_cb(&self, event_widget: &GcalEventWidget, action: GcalEventPreviewAction) {
            match action {
                GcalEventPreviewAction::Edit => {
                    let event = event_widget.event().expect("an event widget with an event");
                    self.event_editor.present_event(&*self.obj(), &event, false);
                }
                GcalEventPreviewAction::None => {
                    self.focus_last_focused_widget();
                }
            }
        }

        /// `event_activated()` without its unused view argument.
        pub(super) fn event_activated(&self, event_widget: &GcalEventWidget) {
            self.last_focused_widget.set(Some(&find_first_focusable_widget(event_widget.upcast_ref())));

            let window = self.obj().downgrade();
            event_widget.show_preview(move |event_widget, action| {
                if let Some(window) = window.upgrade() {
                    window.imp().event_preview_cb(event_widget, action);
                }
            });
        }

        fn on_ics_files_filtered_cb(&self, filter_result: FileFilterResult) {
            let obj = self.obj();

            // Creates an error toast if it's needed
            let toast_title = match filter_result.invalid_files.as_slice() {
                [] => None,
                [file] => {
                    let basename = file.basename().map(|basename| basename.display().to_string()).unwrap_or_default();
                    Some(c_format(&gettext("Could not import “%s”: Not an ICS file"), &[&basename]))
                }
                _ => Some(gettext("Could not import some files: Not ICS files")),
            };
            let error_toast = toast_title.map(|toast_title| adw::Toast::new(&toast_title));

            if !filter_result.ics_files.is_empty() {
                if let Some(import_dialog) = self.import_dialog.upgrade() {
                    import_dialog.unparent();
                }

                let import_dialog = GcalImportDialog::new_for_file_list(&filter_result.ics_files);
                import_dialog.present(Some(&*obj));

                self.import_dialog.set(Some(&import_dialog));

                if let Some(error_toast) = error_toast {
                    import_dialog.add_toast(&error_toast);
                }
            } else if let Some(error_toast) = error_toast {
                // C passes NULL to the overlay when nothing was dropped
                self.overlay.add_toast(error_toast);
            }
        }

        pub(super) fn schedule_open_edit_dialog_by_uuid(&self, uuid: &str) -> glib::ControlFlow {
            /* FIXME Do that in the date chooser too? */

            let widgets = self.month_view.children_by_uuid(GcalRecurrenceModType::ThisOnly, uuid);
            let Some(event_widget) = widgets.first() else {
                return glib::ControlFlow::Continue;
            };

            // The source ends by returning Break; its id must not be removed again
            drop(self.open_edit_dialog_timeout_id.take());

            self.event_activated(event_widget);

            glib::ControlFlow::Break
        }
    }

    impl ObjectImpl for GcalWindow {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecBoxed::builder::<glib::DateTime>("active-date").explicit_notify().build(),
                    glib::ParamSpecEnum::builder_with_default("active-view", GcalWindowView::Month)
                        .nick("Active View")
                        .blurb("The active view, eg: month, week, etc.")
                        .build(),
                    glib::ParamSpecBoolean::builder("new-event-mode")
                        .nick("New Event mode")
                        .blurb("Whether the window is in new-event-mode or not")
                        .default_value(false)
                        .build(),
                ]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "active-view" => {
                    let active_view = value.get::<GcalWindowView>().expect("a GcalWindowView");

                    // C indexes its views with it; there is no view for N_VIEWS
                    if active_view == GcalWindowView::NViews {
                        return;
                    }

                    self.active_view.set(active_view);
                    self.views_stack.set_visible_child(&self.view(active_view));
                }
                "active-date" => {
                    if let Some(date) = value.get::<Option<glib::DateTime>>().expect("a GDateTime") {
                        self.update_active_date(&date);
                    }
                }
                "new-event-mode" => {
                    self.set_new_event_mode(value.get::<bool>().expect("a boolean"));
                }
                _ => unreachable!(),
            }
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "active-date" => self.active_date.borrow().to_value(),
                "active-view" => self.active_view.get().to_value(),
                "new-event-mode" => self.new_event_mode.get().to_value(),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let obj = self.obj();
            let context = gcal_default_application().context();

            // gcal_window_init() after the template, then gcal_window_constructed(): nothing sets
            // the window's own properties before constructed() runs.

            /* Set up actions */
            obj.add_action_entries([
                gio::ActionEntry::builder("change-view")
                    .parameter_type(Some(glib::VariantTy::INT32))
                    .activate(|window: &super::GcalWindow, _, param| window.imp().on_view_action_activated(param))
                    .build(),
                gio::ActionEntry::builder("zoom-in")
                    .activate(|window: &super::GcalWindow, _, _| {
                        let imp = window.imp();
                        imp.view(imp.active_view.get()).zoom_in();
                    })
                    .build(),
                gio::ActionEntry::builder("zoom-out")
                    .activate(|window: &super::GcalWindow, _, _| {
                        let imp = window.imp();
                        imp.view(imp.active_view.get()).zoom_out();
                    })
                    .build(),
                gio::ActionEntry::builder("next-date")
                    .activate(|window: &super::GcalWindow, _, _| window.imp().switch_next_view())
                    .build(),
                gio::ActionEntry::builder("new-event")
                    .activate(|window: &super::GcalWindow, _, _| window.imp().on_window_new_event_cb())
                    .build(),
                gio::ActionEntry::builder("open-date-time-settings")
                    .activate(|_: &super::GcalWindow, _, _| {
                        // C passes a NULL connection when unregistered
                        let connection = gio::Application::default().and_then(|app| app.dbus_connection());

                        if let Some(connection) = connection {
                            gcal_util_launch_gnome_settings(&connection, "datetime", None);
                        }
                    })
                    .build(),
                gio::ActionEntry::builder("previous-date")
                    .activate(|window: &super::GcalWindow, _, _| window.imp().switch_prev_view())
                    .build(),
                gio::ActionEntry::builder("show-calendars")
                    .activate(|window: &super::GcalWindow, _, _| {
                        window.imp().calendar_management.present(Some(window));
                    })
                    .build(),
                gio::ActionEntry::builder("today")
                    .activate(|window: &super::GcalWindow, _, _| {
                        let today = now_local();

                        window.imp().update_active_date(&today);
                    })
                    .build(),
                gio::ActionEntry::builder("undo-delete-event")
                    .activate(|window: &super::GcalWindow, _, _| window.imp().on_window_undo_delete_event_cb())
                    .build(),
            ]);

            /* devel styling */
            if PROFILE == "Devel" {
                obj.add_css_class("devel");
            }

            self.quick_add_popover.set_parent(&*obj);

            let drop_types = [gdk::FileList::static_type()];
            self.drop_target.set_types(&drop_types);

            self.drop_overlay.set_drop_target(&self.drop_target);

            // Pinned once laid out, so the sidebar does not animate into its first state
            self.split_view.add_tick_callback(|split_view, _| {
                if split_view.width() == 0 {
                    return glib::ControlFlow::Continue;
                }
                split_view.set_pin_sidebar(true);
                glib::ControlFlow::Break
            });

            let window = obj.downgrade();
            self.event_editor.connect_closed(move |_| {
                if let Some(window) = window.upgrade() {
                    window.imp().focus_last_focused_widget();
                }
            });

            context
                .settings()
                .bind("active-view", &*obj, "active-view")
                .flags(gio::SettingsBindFlags::SET | gio::SettingsBindFlags::GET)
                .build();

            let window = obj.downgrade();
            self.agenda_page.connect_visible_notify(move |_| {
                if let Some(window) = window.upgrade() {
                    window.imp().add_or_remove_agenda_view_to_timeline();
                }
            });

            let window = obj.downgrade();
            let handler = context.connect_notify_local(Some("week-start-day"), move |_, _| {
                if let Some(window) = window.upgrade() {
                    window.imp().on_week_start_day_changed_cb();
                }
            });
            self.object_handlers.borrow_mut().push((context.clone().upcast(), handler));

            /* Load saved geometry *after* the construct-time properties are set */
            let settings = context.settings();

            let maximized = settings.boolean("window-maximized");
            let (width, height) = settings.get::<(i32, i32)>("window-size");

            obj.set_default_size(width, height);

            if maximized {
                obj.maximize();
            }

            /* CSS */
            self.load_css_providers();

            let manager = context.manager();
            let recalculate = |window: glib::WeakRef<super::GcalWindow>| {
                move |_: &GcalManager, _: &GcalCalendar| {
                    if let Some(window) = window.upgrade() {
                        window.imp().recalculate_calendar_colors_css();
                    }
                }
            };
            let handlers = [
                manager.connect_calendar_added(recalculate(obj.downgrade())),
                manager.connect_calendar_changed(recalculate(obj.downgrade())),
                manager.connect_calendar_removed(recalculate(obj.downgrade())),
            ];
            self.object_handlers
                .borrow_mut()
                .extend(handlers.into_iter().map(|handler| (manager.clone().upcast(), handler)));

            self.recalculate_calendar_colors_css();
        }

        fn dispose(&self) {
            let timeline = timeline();
            timeline.remove_subscriber(&*self.week_view);
            timeline.remove_subscriber(&*self.month_view);
            timeline.remove_subscriber(&*self.agenda_view);
            timeline.remove_subscriber(&*self.date_chooser);

            // C clears the pointer, so a second dispose skips it
            if self.quick_add_popover.parent().is_some() {
                self.quick_add_popover.unparent();
            }
            if let Some(import_dialog) = self.import_dialog.upgrade() {
                import_dialog.unparent();
            }
            self.import_dialog.set(None);

            self.last_focused_widget.set(None);

            let delete_event_toast = self.delete_event_toast.borrow().as_ref().map(|pending| pending.toast.clone());
            if let Some(delete_event_toast) = delete_event_toast {
                delete_event_toast.dismiss();
            }

            // C does these in finalize, or through g_signal_connect_object()
            if let Some(timeout_id) = self.open_edit_dialog_timeout_id.take() {
                timeout_id.remove();
            }
            for (object, handler) in self.object_handlers.take() {
                object.disconnect(handler);
            }
        }
    }

    impl WidgetImpl for GcalWindow {
        fn unmap(&self) {
            let obj = self.obj();
            let context = gcal_default_application().context();
            let settings = context.settings();

            let (width, height) = obj.default_size();

            let _ = settings.set_boolean("window-maximized", obj.is_maximized());
            let _ = settings.set("window-size", (width, height));

            self.parent_unmap();
        }
    }

    impl WindowImpl for GcalWindow {}
    impl ApplicationWindowImpl for GcalWindow {}
    impl AdwApplicationWindowImpl for GcalWindow {}
}

glib::wrapper! {
    pub struct GcalWindow(ObjectSubclass<imp::GcalWindow>)
        @extends adw::ApplicationWindow, gtk::ApplicationWindow, gtk::Window, gtk::Widget,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
            gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

/*
 * Auxiliary methods
 */

fn now_local() -> glib::DateTime {
    glib::DateTime::now_local().expect("the current local time")
}

/// The default timeline, from the default application's manager.
fn timeline() -> GcalTimeline {
    gcal_default_application().context().manager().timeline()
}

/// A `GcalWindowView` from its integer value.
fn window_view(value: i32) -> GcalWindowView {
    match value {
        0 => GcalWindowView::Month,
        1 => GcalWindowView::Week,
        2 => GcalWindowView::Agenda,
        _ => GcalWindowView::NViews,
    }
}

/// `gcal_view_get_time_direction()`, which returns VERTICAL (with a critical) for a non-view.
fn time_direction(view: Option<gtk::Widget>) -> gtk::Orientation {
    view.and_downcast::<GcalView>()
        .map_or(gtk::Orientation::Vertical, |view| view.time_direction())
}

/// Shows the sidebar unless the split view is collapsed, animated. AdwBreakpointBin unmaps its
/// child while it switches breakpoints, and an unmapped split view skips the animation, so this
/// waits for the split view to be mapped again.
fn show_sidebar_unless_collapsed(split_view: &adw::OverlaySplitView) {
    if split_view.is_mapped() {
        split_view.set_show_sidebar(!split_view.is_collapsed());
        return;
    }

    let handler = Rc::new(RefCell::new(None));
    let h = handler.clone();
    *handler.borrow_mut() = Some(split_view.connect_map(move |split_view| {
        split_view.set_show_sidebar(!split_view.is_collapsed());
        if let Some(id) = h.take() {
            split_view.disconnect(id);
        }
    }));
}

fn find_first_focusable_widget(widget: &gtk::Widget) -> gtk::Widget {
    let mut aux = widget.clone();

    while !aux.is_focusable() {
        aux = aux.parent().expect("a focusable ancestor");
    }

    aux
}

fn is_ics_file(file: &gio::File) -> bool {
    let file_info = file.query_info(
        gio::FILE_ATTRIBUTE_STANDARD_CONTENT_TYPE,
        gio::FileQueryInfoFlags::NONE,
        gio::Cancellable::NONE,
    );

    let Ok(file_info) = file_info else {
        return false;
    };

    file_info.content_type().as_deref() == Some("text/calendar")
}

/// Runs in a worker thread. C prepends to its lists, so both come out reversed.
fn filter_ics_files_thread(files: Vec<gio::File>) -> FileFilterResult {
    let mut result = FileFilterResult::default();

    for file in files {
        if is_ics_file(&file) {
            result.ics_files.insert(0, file);
        } else {
            result.invalid_files.insert(0, file);
        }
    }

    result
}

fn on_toast_dismissed_cb(
    delete_event_toast: &RefCell<Option<DeleteEventToast>>,
    event: &GcalEvent,
    modifier: GcalRecurrenceModType,
) {
    let context = gcal_default_application().context();

    // If we undid the removal, the stored toast is gone at this point
    if delete_event_toast.borrow().is_none() {
        return;
    }

    let manager = context.manager();

    manager.remove_event(event, modifier);
    delete_event_toast.replace(None);
}

impl GcalWindow {
    /// Creates a window of `app`, positioned at `date`.
    pub fn new_with_date(app: &GcalApplication, date: &glib::DateTime) -> GcalWindow {
        glib::Object::builder()
            .property("application", app)
            .property("active-date", date)
            .build()
    }

    /// Passes `query` to the search button, which runs the search.
    pub fn set_search_query(&self, query: &str) {
        self.imp().search_button.search(query);
    }

    /// Opens the event with `uuid`; retries every 2 seconds while it is not loaded yet.
    pub fn open_event_by_uuid(&self, uuid: &str) {
        let imp = self.imp();

        /* XXX: show events on month view */
        imp.views_stack.set_visible_child(&*imp.month_view);

        let widgets = imp.month_view.children_by_uuid(GcalRecurrenceModType::ThisOnly, uuid);

        if let Some(event_widget) = widgets.first() {
            imp.event_activated(event_widget);
        } else {
            let window = self.downgrade();
            let uuid = uuid.to_owned();

            let timeout_id = glib::timeout_add_seconds_local(2, move || match window.upgrade() {
                Some(window) => window.imp().schedule_open_edit_dialog_by_uuid(&uuid),
                None => glib::ControlFlow::Break,
            });

            // A second call replaces the pending one
            if let Some(old_timeout_id) = imp.open_edit_dialog_timeout_id.replace(Some(timeout_id)) {
                old_timeout_id.remove();
            }
        }
    }

    /// Presents a `GcalImportDialog` for `files`.
    pub fn import_files(&self, files: &[gio::File]) {
        let imp = self.imp();

        if let Some(import_dialog) = imp.import_dialog.upgrade() {
            import_dialog.unparent();
        }

        let import_dialog = GcalImportDialog::new_for_files(files);
        import_dialog.present(Some(self));

        imp.import_dialog.set(Some(&import_dialog));
    }
}
