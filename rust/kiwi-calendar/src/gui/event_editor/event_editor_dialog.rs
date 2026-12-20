// gcal-ediat-dialog.c
//
// Copyright (C) 2015 Erick Pérez Castellanos <erickpc@gnome.org>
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

//! #GcalEventEditorDialog is the event editor dialog of Kiwi Calendar. It
//! allows the user to change the various aspects of the events, as
//! well as managing alarms.

use adw::prelude::*;
use adw::subclass::prelude::*;
use eds::prelude::*;
use glib::subclass::Signal;
use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

use crate::core::calendar::{GcalCalendar, GcalCalendarExt};
use crate::core::event::GcalEvent;
use crate::core::recurrence::GcalRecurrenceModType;
use crate::enums::GcalEventAttendeeTypeFilterFlags;
use crate::gui::common::calendar_combo_row::GcalCalendarComboRow;
use crate::gui::event_editor::attendee_details_page::GcalAttendeeDetailsPage;
use crate::gui::event_editor::attendees_section::GcalAttendeesSection;
use crate::gui::event_editor::event_editor_section::GcalEventEditorSection;
use crate::gui::event_editor::notes_section::GcalNotesSection;
use crate::gui::event_editor::reminders_section::GcalRemindersSection;
use crate::gui::event_editor::schedule_section::GcalScheduleSection;
use crate::gui::event_editor::summary_section::GcalSummarySection;
use crate::i18n::gettext;
use crate::utils::utils::{
    gcal_default_application, gcal_util_ask_recurrence_modification_type, gcal_util_create_writable_calendars_model,
    gcal_util_is_valid_event_name,
};

const G_LOG_DOMAIN: &str = "GcalEventEditorDialog";

/*
 * Auxiliary methods
 */

fn calendar_is_read_only(calendar: Option<&GcalCalendar>) -> bool {
    // gcal_calendar_is_read_only (NULL) is FALSE (with a critical) in C.
    calendar.is_some_and(|calendar| calendar.is_read_only())
}

fn apply_event_properties_to_template_event(template_event: &GcalEvent, event: &GcalEvent) {
    let alarms = event.alarms();

    let is_all_day = event.all_day();

    let template_start_date = template_event.date_start();
    let event_start_date = event.date_start();
    let event_end_date = event.date_end();

    let start_date = glib::DateTime::new(
        &event_start_date.timezone(),
        template_start_date.year(),
        template_start_date.month(),
        template_start_date.day_of_month(),
        if is_all_day { 0 } else { event_start_date.hour() },
        if is_all_day { 0 } else { event_start_date.minute() },
        if is_all_day { 0.0 } else { event_start_date.second() as f64 },
    )
    .expect("a valid start date");

    let end_date = if is_all_day {
        start_date.add_days(1)
    } else {
        start_date.add(event_end_date.difference(&event_start_date))
    }
    .expect("a valid end date");

    template_event.set_summary(Some(&event.summary()));
    template_event.set_location(Some(&event.location()));
    template_event.set_description(Some(&event.description()));
    template_event.set_recurrence(event.recurrence().as_ref());
    template_event.set_all_day(event.all_day());
    template_event.set_date_start(&start_date);
    template_event.set_date_end(&end_date);

    template_event.remove_all_alarms();
    for alarm in &alarms {
        template_event.add_alarm(alarm);
    }
}

/// The template event of `event`'s series, read back from its calendar.
fn fetch_template_event(event: &GcalEvent) -> Result<GcalEvent, glib::Error> {
    let calendar = event.calendar().expect("an event with a calendar");
    let client = calendar.client().expect("a calendar with a client");
    let component = event.component();
    let component_id = component.get_id().expect("a component id");
    let uid = component_id.get_uid().unwrap_or_default();

    let template_icomponent = client.get_object_sync(&uid, None, None)?;

    let template_ecomponent =
        eds::ECalComponent::new_from_icalcomponent(template_icomponent).expect("a component from the template");
    GcalEvent::new(Some(&calendar), &template_ecomponent)
}

mod imp {
    use super::*;

    #[derive(Default, gtk::CompositeTemplate)]
    #[template(resource = "/io/github/kem_a/kiwicalendar/ui/event-editor/gcal-event-editor-dialog.ui")]
    pub struct GcalEventEditorDialog {
        #[template_child]
        pub(super) calendar_combo_row: TemplateChild<GcalCalendarComboRow>,
        #[template_child]
        pub(super) cancel_button: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) delete_group: TemplateChild<gtk::Widget>,
        #[template_child]
        pub(super) done_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub(super) summary_section: TemplateChild<GcalEventEditorSection>,
        #[template_child]
        pub(super) attendees_section: TemplateChild<GcalEventEditorSection>,
        #[template_child]
        pub(super) nav_view: TemplateChild<adw::NavigationView>,
        #[template_child]
        pub(super) main_page: TemplateChild<adw::NavigationPage>,
        #[template_child]
        pub(super) attendee_details_page: TemplateChild<GcalAttendeeDetailsPage>,

        pub(super) event: RefCell<Option<GcalEvent>>,
        pub(super) edited_event: RefCell<Option<GcalEvent>>,

        pub(super) read_only_calendar_model: RefCell<Option<gio::ListStore>>,
        // Owned by the edited event in C.
        pub(super) attendees_model: RefCell<Option<gio::ListModel>>,

        // flags
        pub(super) event_is_new: Cell<bool>,
        pub(super) writable: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalEventEditorDialog {
        const NAME: &'static str = "GcalEventEditorDialog";
        type Type = super::GcalEventEditorDialog;
        type ParentType = adw::Dialog;

        fn class_init(klass: &mut Self::Class) {
            GcalCalendarComboRow::ensure_type();
            GcalNotesSection::ensure_type();
            GcalRemindersSection::ensure_type();
            GcalScheduleSection::ensure_type();
            GcalSummarySection::ensure_type();
            GcalAttendeesSection::ensure_type();
            GcalAttendeeDetailsPage::ensure_type();

            klass.bind_template();
            klass.bind_template_callbacks();

            klass.install_action("event-editor.save", None, |dialog, _, _| {
                dialog.imp().on_event_editor_save_action_activated_cb();
            });
            klass.install_action("event-editor.show-attendees-detail-page", Some(glib::VariantTy::UINT32), |dialog, _, param| {
                dialog.imp().on_show_attendees_detail_page_action_activated_cb(param);
            });
        }

        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    #[gtk::template_callbacks]
    impl GcalEventEditorDialog {
        /*
         * Callbacks
         */

        #[template_callback]
        fn on_cancel_button_clicked_cb(_button: &gtk::Button, dialog: &super::GcalEventEditorDialog) {
            dialog.imp().clear_and_hide_dialog();
        }

        #[template_callback]
        fn on_delete_row_activated_cb(_button: &adw::ButtonRow, dialog: &super::GcalEventEditorDialog) {
            let imp = dialog.imp();
            let mod_ = GcalRecurrenceModType::ThisOnly;
            let edited_event = imp.edited_event.borrow().clone().expect("an edited event");

            if edited_event.has_recurrence() {
                gcal_util_ask_recurrence_modification_type(
                    dialog,
                    &edited_event,
                    true,
                    glib::clone!(
                        #[strong]
                        dialog,
                        move |event, mod_type| dialog.imp().on_ask_recurrence_response_delete_cb(event, mod_type)
                    ),
                );
            } else {
                dialog.emit_by_name::<()>("remove-event", &[&edited_event, &(mod_ as i32)]);
                imp.clear_and_hide_dialog();
            }
        }
    }

    impl GcalEventEditorDialog {
        /*
         * Auxiliary methods
         */

        pub(super) fn validate(&self) {
            let event_name = self.edited_event.borrow().as_ref().map(|event| event.summary()).unwrap_or_default();

            self.obj().action_set_enabled("event-editor.save", gcal_util_is_valid_event_name(&event_name));
        }

        fn set_writable(&self, writable: bool) {
            if self.writable.get() == writable {
                return;
            }

            self.done_button.set_label(&if writable { gettext("_Save") } else { gettext("_Done") });

            self.writable.set(writable);

            self.obj().notify("writable");
        }

        pub(super) fn set_event(&self, event: Option<&GcalEvent>, new_event: bool) {
            self.edited_event.replace(None);

            self.event.replace(event.cloned());

            let Some(event) = event else {
                return;
            };

            let edited_event = event.new_from_event();
            self.edited_event.replace(edited_event.clone());
            let Some(edited_event) = edited_event else {
                return;
            };

            let calendar = edited_event.calendar();
            let read_only = calendar_is_read_only(calendar.as_ref());

            // dialog's title
            if new_event {
                self.main_page.set_title(&gettext("New Event"));
            } else if read_only {
                self.main_page.set_title(&gettext("Event Details"));
            } else {
                self.main_page.set_title(&gettext("Edit Event"));
            }

            let read_only_calendar_model = self.read_only_calendar_model.borrow().clone();
            if let Some(read_only_calendar_model) = read_only_calendar_model {
                read_only_calendar_model.remove_all();
                if read_only {
                    read_only_calendar_model.append(calendar.as_ref().expect("a read-only calendar"));
                }
            }

            self.calendar_combo_row.set_calendar(calendar.as_ref());

            self.set_writable(!read_only);
            let has_participants = edited_event.organizer().is_some();
            self.attendees_section.set_visible(has_participants);

            self.cancel_button.set_visible(self.writable.get());

            self.event_is_new.set(new_event);
            self.delete_group.set_visible(!new_event && self.writable.get());

            // fill attendees list
            self.attendees_model.replace(edited_event.attendees());

            self.obj().notify("event");
        }

        pub(super) fn clear_and_hide_dialog(&self) {
            self.set_event(None, false);
            self.obj().close();
        }

        fn set_up_context(&self) {
            let context = gcal_default_application().context();
            let manager = context.manager();
            let writable_calendars = gcal_util_create_writable_calendars_model(&manager);

            let read_only_calendar_model = gio::ListStore::new::<GcalCalendar>();

            let all_calendars = gio::ListStore::new::<gio::ListModel>();
            all_calendars.append(&read_only_calendar_model);
            all_calendars.append(&writable_calendars);

            self.read_only_calendar_model.replace(Some(read_only_calendar_model));

            let flatten_model = gtk::FlattenListModel::new(Some(all_calendars));

            self.calendar_combo_row.set_model(Some(&flatten_model));
        }

        fn save_event(&self, calendar: Option<&GcalCalendar>) -> bool {
            let context = gcal_default_application().context();
            let manager = context.manager();

            let event = self.event.borrow().clone().expect("an event");
            let edited_event = self.edited_event.borrow().clone().expect("an edited event");

            let selected_calendar = self.calendar_combo_row.calendar();

            let calendar_equal = selected_calendar.is_some() && calendar == selected_calendar.as_ref();
            let alarms_equal = event.alarms_equal(&edited_event);
            let schedule_equal = event.schedule_equal(&edited_event);
            let strings_equal = event.strings_equal(&edited_event);
            let event_equal = calendar_equal && alarms_equal && schedule_equal && strings_equal;

            if self.event_is_new.get() {
                edited_event.set_calendar(selected_calendar.as_ref());
                manager.create_event(&edited_event);
                return true;
            }

            if event_equal {
                return true;
            }

            if !calendar_equal {
                // C passes the NULL calendar's NULL source on, with criticals.
                if let Some(selected_calendar) = &selected_calendar {
                    let source = selected_calendar.source();

                    manager.move_event_to_source(&edited_event, &source);
                }
                return true;
            }

            if event.has_recurrence() && edited_event.has_recurrence() {
                let obj = self.obj();
                gcal_util_ask_recurrence_modification_type(
                    &*obj,
                    &edited_event,
                    schedule_equal,
                    glib::clone!(
                        #[strong]
                        obj,
                        move |event, mod_type| obj.imp().on_ask_recurrence_response_save_cb(event, mod_type)
                    ),
                );
                return false;
            }

            manager.update_event(&edited_event, GcalRecurrenceModType::ThisOnly);

            true
        }

        /*
         * Callbacks
         */

        fn on_event_editor_save_action_activated_cb(&self) {
            let calendar = self.edited_event.borrow().as_ref().and_then(|event| event.calendar());

            if calendar_is_read_only(calendar.as_ref()) || self.save_event(calendar.as_ref()) {
                self.clear_and_hide_dialog();
            }
        }

        fn on_show_attendees_detail_page_action_activated_cb(&self, param: Option<&glib::Variant>) {
            let flags = param.and_then(|param| param.get::<u32>()).expect("a uint32 parameter");

            self.attendee_details_page.set_attendees(self.attendees_model.borrow().as_ref());

            self.attendee_details_page.set_type_filter(GcalEventAttendeeTypeFilterFlags::from_bits_retain(flags));

            self.nav_view.push(&*self.attendee_details_page);
        }

        fn on_ask_recurrence_response_delete_cb(&self, event: &GcalEvent, mod_type: GcalRecurrenceModType) {
            if mod_type == GcalRecurrenceModType::None {
                return;
            }

            self.obj().emit_by_name::<()>("remove-event", &[event, &(mod_type as i32)]);
            self.clear_and_hide_dialog();
        }

        fn on_ask_recurrence_response_save_cb(&self, event: &GcalEvent, mod_type: GcalRecurrenceModType) {
            let context = gcal_default_application().context();
            let manager = context.manager();

            match mod_type {
                GcalRecurrenceModType::None => return,

                GcalRecurrenceModType::All => match fetch_template_event(event) {
                    Ok(template_event) => {
                        apply_event_properties_to_template_event(&template_event, event);
                        manager.update_event(&template_event, mod_type);
                    }
                    Err(error) => glib::g_warning!(G_LOG_DOMAIN, "Error updating event: {}", error.message()),
                },

                GcalRecurrenceModType::ThisAndFuture | GcalRecurrenceModType::ThisOnly => {
                    let edited_event = self.edited_event.borrow().clone();
                    if let Some(edited_event) = edited_event {
                        manager.update_event(&edited_event, mod_type);
                    }
                }
            }

            self.clear_and_hide_dialog();
        }
    }

    impl ObjectImpl for GcalEventEditorDialog {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    // The #GcalEvent being edited.
                    glib::ParamSpecObject::builder::<GcalEvent>("event")
                        .nick("event of the dialog")
                        .blurb("The event being edited")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    // Whether the current event can be edited or not.
                    glib::ParamSpecBoolean::builder("writable")
                        .nick("Whether the current event can be edited")
                        .blurb("Whether the current event can be edited or not")
                        .default_value(false)
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            match pspec.name() {
                "event" => self.edited_event.borrow().to_value(),
                "writable" => self.writable.get().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            match pspec.name() {
                "writable" => self.set_writable(value.get().expect("a boolean")),
                _ => unreachable!(),
            }
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("remove-event")
                        .run_first()
                        .param_types([GcalEvent::static_type(), i32::static_type()])
                        .build(),
                    // Emitted when a [class@Gcal.EventEditorSection] requests to validate the event.
                    Signal::builder("validation-requested").run_first().build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();

            // C does this in init, after the template.
            self.set_up_context();

            self.obj().connect_validation_requested(|dialog| dialog.imp().validate());
        }
    }

    impl WidgetImpl for GcalEventEditorDialog {}
    impl AdwDialogImpl for GcalEventEditorDialog {}
}

glib::wrapper! {
    pub struct GcalEventEditorDialog(ObjectSubclass<imp::GcalEventEditorDialog>)
        @extends adw::Dialog, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::ShortcutManager;
}

impl GcalEventEditorDialog {
    pub fn new() -> GcalEventEditorDialog {
        glib::Object::new()
    }

    /// The copy being edited (the "event" property); `None` before `present_event`.
    pub fn event(&self) -> Option<GcalEvent> {
        self.imp().edited_event.borrow().clone()
    }

    /// Edits a copy of `event` and presents the dialog over `parent`.
    pub fn present_event(&self, parent: &impl IsA<gtk::Widget>, event: &GcalEvent, new_event: bool) {
        let imp = self.imp();

        imp.set_event(Some(event), new_event);

        self.present(Some(parent));

        imp.validate();

        imp.summary_section.grab_focus();
    }

    /// "remove-event": the user deleted `event`. C passes the mod type as `G_TYPE_INT`.
    pub fn connect_remove_event<F: Fn(&Self, &GcalEvent, GcalRecurrenceModType) + 'static>(
        &self,
        f: F,
    ) -> glib::SignalHandlerId {
        self.connect_closure(
            "remove-event",
            false,
            glib::closure_local!(move |dialog: &GcalEventEditorDialog, event: &GcalEvent, mod_type: i32| {
                f(dialog, event, GcalRecurrenceModType::try_from(mod_type).unwrap_or_default());
            }),
        )
    }

    /// Emits "validation-requested" (the summary section does, through `g_signal_emit_by_name` in C).
    pub fn emit_validation_requested(&self) {
        self.emit_by_name::<()>("validation-requested", &[]);
    }

    /// "validation-requested": a section asks the dialog to validate the event again.
    pub fn connect_validation_requested<F: Fn(&Self) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_closure(
            "validation-requested",
            false,
            glib::closure_local!(move |dialog: &GcalEventEditorDialog| {
                f(dialog);
            }),
        )
    }
}

impl Default for GcalEventEditorDialog {
    fn default() -> Self {
        Self::new()
    }
}
