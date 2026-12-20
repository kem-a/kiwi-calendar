// gcal-calendar.c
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

//! `init()` runs on a GIO worker thread under `GcalCalendar::new`, and the `notify` signals of
//! the source, its calendar extension and the client can be emitted from any thread. Their
//! handlers only set flags under a mutex and schedule an idle on the default main context,
//! which notifies the properties on the thread that built the calendar. The calendar monitor
//! thread reads the source, the client and the color, so those are kept in thread-safe cells.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::ThreadId;

use eds::prelude::*;
use gio::prelude::*;
use gio::subclass::prelude::*;
use gtk::gdk;

const G_LOG_DOMAIN: &str = "GcalCalendar";

/// `E_SOURCE_EXTENSION_CALENDAR` (libedataserver/e-source-calendar.h), missing from `eds`.
const E_SOURCE_EXTENSION_CALENDAR: &str = "Calendar";

/// Errors that `GcalCalendar` can generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, glib::ErrorDomain)]
#[error_domain(name = "GcalCalendar")]
pub enum GcalCalendarError {
    /// The `ESource` is not a calendar.
    NotCalendar,
}

mod imp {
    use super::*;

    /// Changes reported by `notify` handlers, applied by the idle on the main thread.
    #[derive(Default)]
    struct SharedFlags {
        update_idle_id: Option<glib::SourceId>,
        color_changed: bool,
        name_changed: bool,
        readonly_changed: bool,
        visibility_changed: bool,
    }

    /// The C `shared` struct, reachable from the `notify` handlers on any thread.
    pub(super) struct Shared {
        /// Created on the thread that built the calendar; only dereferenced in the idle.
        calendar: glib::SendWeakRef<super::GcalCalendar>,
        flags: Mutex<SharedFlags>,
    }

    impl Shared {
        fn mark(self: &Arc<Self>, set: impl FnOnce(&mut SharedFlags)) {
            let mut flags = self.flags.lock().unwrap();
            set(&mut flags);
            self.schedule_idle_update_unlocked(&mut flags);
        }

        fn schedule_idle_update_unlocked(self: &Arc<Self>, flags: &mut SharedFlags) {
            if flags.update_idle_id.is_none() {
                let shared = self.clone();
                flags.update_idle_id = Some(glib::idle_add_full(glib::Priority::DEFAULT_IDLE, move || {
                    shared.update_idle_cb();
                    glib::ControlFlow::Break
                }));
            }
        }

        fn update_idle_cb(&self) {
            // Take the changes and unlock before notifying, so handlers may change the source.
            let flags = {
                let mut flags = self.flags.lock().unwrap();
                flags.update_idle_id = None;
                std::mem::take(&mut *flags)
            };

            let Some(obj) = self.calendar.upgrade() else {
                return;
            };
            let imp = obj.imp();

            imp.debug_assert_main_thread();

            if flags.name_changed {
                obj.notify("name");
            }

            if flags.color_changed {
                imp.update_color();
                obj.notify("color");
            }

            if flags.readonly_changed {
                obj.notify("read-only");
            }

            if flags.visibility_changed {
                let visible = imp.selectable_extension().get_selected();

                if visible != imp.visible.load(Ordering::SeqCst) {
                    imp.visible.store(visible, Ordering::SeqCst);
                    obj.notify("visible");
                }
            }
        }
    }

    #[derive(Default)]
    struct Handlers {
        color_changed: Option<glib::SignalHandlerId>,
        name_changed: Option<glib::SignalHandlerId>,
        readonly_changed: Option<glib::SignalHandlerId>,
        visible_changed: Option<glib::SignalHandlerId>,
    }

    pub struct GcalCalendar {
        pub(super) color: Mutex<gdk::RGBA>,
        pub(super) source: OnceLock<eds::ESource>,
        pub(super) parent_source: OnceLock<eds::ESource>,
        pub(super) client: OnceLock<eds::ECalClient>,

        pub(super) visible: AtomicBool,

        handlers: Mutex<Handlers>,
        initialized: AtomicBool,

        shared: OnceLock<Arc<Shared>>,
        main_thread: OnceLock<ThreadId>,
    }

    impl Default for GcalCalendar {
        fn default() -> Self {
            Self {
                color: Mutex::new(gdk::RGBA::WHITE),
                source: OnceLock::new(),
                parent_source: OnceLock::new(),
                client: OnceLock::new(),
                visible: AtomicBool::new(false),
                handlers: Mutex::default(),
                initialized: AtomicBool::new(false),
                shared: OnceLock::new(),
                main_thread: OnceLock::new(),
            }
        }
    }

    impl GcalCalendar {
        /// `g_assert (GCAL_IS_MAIN_THREAD ())`. Tests run off the process main thread, so this
        /// checks the thread that built the calendar.
        fn debug_assert_main_thread(&self) {
            debug_assert_eq!(self.main_thread.get(), Some(&std::thread::current().id()));
        }

        pub(super) fn source(&self) -> &eds::ESource {
            self.source.get().expect("GcalCalendar has no source")
        }

        pub(super) fn selectable_extension(&self) -> eds::ESourceSelectable {
            self.source().get_extension(E_SOURCE_EXTENSION_CALENDAR)
        }

        pub(super) fn save_calendar(&self) {
            let source = self.source();

            if !source.get_writable() {
                glib::g_warning!(
                    G_LOG_DOMAIN,
                    "Calendar {} is read-only and cannot be modified. Aborting.",
                    source.get_uid().unwrap_or_default()
                );
                return;
            }

            source.write(None, |_| ());
        }

        fn update_color(&self) {
            let color = self.selectable_extension().get_color();
            let color = color.and_then(|color| gdk::RGBA::parse(color.as_str()).ok()).unwrap_or(gdk::RGBA::WHITE);

            *self.color.lock().unwrap() = color;
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalCalendar {
        const NAME: &'static str = "GcalCalendar";
        type Type = super::GcalCalendar;
        type ParentType = glib::Object;
        type Interfaces = (gio::Initable, gio::AsyncInitable);
    }

    impl ObjectImpl for GcalCalendar {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecObject::builder::<eds::ECalClient>("client")
                        .nick("Calendar client")
                        .blurb("Calendar client")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecBoxed::builder::<gdk::RGBA>("color")
                        .nick("Color")
                        .blurb("Color of the calendar")
                        .explicit_notify()
                        .build(),
                    // READWRITE in C, but setting it is g_assert_not_reached()
                    glib::ParamSpecString::builder("id")
                        .nick("Identifier")
                        .blurb("Unique identifier of the calendar")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecString::builder("name")
                        .nick("Name")
                        .blurb("Name of the calendar")
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecObject::builder::<eds::ESource>("parent-source")
                        .construct_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecBoolean::builder("read-only")
                        .nick("Read-only")
                        .blurb("Whether the calendar is read-only or not")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecObject::builder::<eds::ESource>("source")
                        .nick("Source")
                        .blurb("Source")
                        .construct_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecBoolean::builder("visible")
                        .nick("Visible")
                        .blurb("Whether the calendar is visible")
                        .explicit_notify()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            let obj = self.obj();

            match pspec.name() {
                "client" => self.client.get().to_value(),
                "color" => obj.color().to_value(),
                "id" => obj.id().to_value(),
                "name" => obj.name().to_value(),
                "parent-source" => self.parent_source.get().to_value(),
                "read-only" => obj.is_read_only().to_value(),
                "source" => self.source.get().to_value(),
                "visible" => obj.visible().to_value(),
                _ => unreachable!(),
            }
        }

        fn set_property(&self, _id: usize, value: &glib::Value, pspec: &glib::ParamSpec) {
            let obj = self.obj();

            match pspec.name() {
                "color" => {
                    if let Some(color) = value.get::<Option<gdk::RGBA>>().unwrap() {
                        obj.set_color(&color);
                    }
                }
                "name" => {
                    if let Some(name) = value.get::<Option<String>>().unwrap() {
                        obj.set_name(&name);
                    }
                }
                "parent-source" => {
                    if let Some(source) = value.get::<Option<eds::ESource>>().unwrap() {
                        assert!(self.parent_source.set(source).is_ok());
                    }
                }
                "source" => {
                    if let Some(source) = value.get::<Option<eds::ESource>>().unwrap() {
                        assert!(self.source.set(source).is_ok());
                    }
                }
                "visible" => obj.set_visible(value.get().unwrap()),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            let _ = self.main_thread.set(std::thread::current().id());
            let _ = self.shared.set(Arc::new(Shared {
                calendar: self.obj().downgrade().into(),
                flags: Mutex::default(),
            }));
        }

        fn dispose(&self) {
            let handlers = std::mem::take(&mut *self.handlers.lock().unwrap());

            if handlers.color_changed.is_some() || handlers.visible_changed.is_some() {
                let selectable_extension = self.selectable_extension();

                for id in [handlers.color_changed, handlers.visible_changed].into_iter().flatten() {
                    selectable_extension.disconnect(id);
                }
            }

            if let Some(id) = handlers.name_changed {
                self.source().disconnect(id);
            }

            if let (Some(id), Some(client)) = (handlers.readonly_changed, self.client.get()) {
                client.disconnect(id);
            }

            if let Some(shared) = self.shared.get() {
                let update_idle_id = shared.flags.lock().unwrap().update_idle_id.take();

                if let Some(id) = update_idle_id {
                    id.remove();
                }
            }
        }
    }

    /*
     * GInitable iface
     */

    impl InitableImpl for GcalCalendar {
        fn init(&self, cancellable: Option<&gio::Cancellable>) -> Result<(), glib::Error> {
            let was_initialized = self.initialized.swap(true, Ordering::SeqCst);
            debug_assert!(!was_initialized);

            let source = self.source();

            if !source.has_extension(E_SOURCE_EXTENSION_CALENDAR) {
                return Err(glib::Error::new(GcalCalendarError::NotCalendar, "ESource is not a calendar"));
            }

            let selectable_extension = self.selectable_extension();
            self.visible.store(selectable_extension.get_selected(), Ordering::SeqCst);

            self.update_color();

            let shared = self.shared.get().expect("GcalCalendar was not constructed").clone();
            let mut handlers = self.handlers.lock().unwrap();

            handlers.color_changed = Some(selectable_extension.connect_notify(Some("color"), {
                let shared = shared.clone();
                move |_, _| shared.mark(|flags| flags.color_changed = true)
            }));

            handlers.visible_changed = Some(selectable_extension.connect_notify(Some("selected"), {
                let shared = shared.clone();
                move |_, _| shared.mark(|flags| flags.visibility_changed = true)
            }));

            handlers.name_changed = Some(source.connect_notify(Some("display-name"), {
                let shared = shared.clone();
                move |_, _| shared.mark(|flags| flags.name_changed = true)
            }));

            let client = eds::ECalClient::connect_sync(
                source,
                eds::ffi::E_CAL_CLIENT_SOURCE_TYPE_EVENTS,
                u32::MAX,
                cancellable,
            )?;

            let client = client
                .and_then(|client| client.downcast::<eds::ECalClient>().ok())
                .expect("e_cal_client_connect_sync() returns an ECalClient");

            handlers.readonly_changed = Some(client.connect_notify(Some("readonly"), move |_, _| {
                shared.mark(|flags| flags.readonly_changed = true)
            }));

            let _ = self.client.set(client);

            Ok(())
        }
    }

    impl AsyncInitableImpl for GcalCalendar {}
}

glib::wrapper! {
    pub struct GcalCalendar(ObjectSubclass<imp::GcalCalendar>)
        @implements gio::Initable, gio::AsyncInitable;
}

impl GcalCalendar {
    /// `gcal_calendar_new` + `_finish`: asynchronously creates and initializes a calendar from
    /// `source`. Cancel by dropping the future.
    pub async fn new(source: &eds::ESource, parent_source: Option<&eds::ESource>) -> Result<GcalCalendar, glib::Error> {
        gio::AsyncInitable::builder::<GcalCalendar>()
            .property("source", source)
            .property("parent-source", parent_source.to_value())
            .build_future(glib::Priority::DEFAULT)
            .await
    }
}

pub trait GcalCalendarExt: IsA<GcalCalendar> + 'static {
    /// `None` until the calendar is initialized (and for calendars that never connect).
    fn client(&self) -> Option<eds::ECalClient> {
        self.upcast_ref::<GcalCalendar>().imp().client.get().cloned()
    }

    fn color(&self) -> gdk::RGBA {
        *self.upcast_ref::<GcalCalendar>().imp().color.lock().unwrap()
    }

    fn set_color(&self, color: &gdk::RGBA) {
        let imp = self.upcast_ref::<GcalCalendar>().imp();

        {
            let mut current = imp.color.lock().unwrap();

            if *current == *color {
                return;
            }

            *current = *color;
        }

        let color_string = color.to_str();
        imp.selectable_extension().set_color(Some(&color_string));

        imp.save_calendar();

        self.notify("color");
    }

    /// The unique identifier of the calendar.
    fn id(&self) -> glib::GString {
        self.upcast_ref::<GcalCalendar>().imp().source().get_uid().unwrap_or_default()
    }

    /// The user-visible name of the calendar.
    fn name(&self) -> Option<glib::GString> {
        self.upcast_ref::<GcalCalendar>().imp().source().get_display_name()
    }

    fn set_name(&self, name: &str) {
        let imp = self.upcast_ref::<GcalCalendar>().imp();

        imp.source().set_display_name(name);
        imp.save_calendar();

        self.notify("name");
    }

    fn parent_source(&self) -> Option<eds::ESource> {
        self.upcast_ref::<GcalCalendar>().imp().parent_source.get().cloned()
    }

    fn is_read_only(&self) -> bool {
        self.client().is_some_and(|client| client.is_readonly())
    }

    /// The `ESource` that is backing the calendar.
    fn source(&self) -> eds::ESource {
        self.upcast_ref::<GcalCalendar>().imp().source().clone()
    }

    /// Whether the calendar is visible to the user.
    fn visible(&self) -> bool {
        self.upcast_ref::<GcalCalendar>().imp().selectable_extension().get_selected()
    }

    fn set_visible(&self, visible: bool) {
        let imp = self.upcast_ref::<GcalCalendar>().imp();

        if imp.visible.load(Ordering::SeqCst) == visible {
            return;
        }

        imp.selectable_extension().set_selected(visible);

        imp.save_calendar();
    }
}

impl<O: IsA<GcalCalendar>> GcalCalendarExt for O {}

/// `GcalCalendarClass` has no vfuncs; subclasses only need `ObjectImpl`.
pub trait GcalCalendarImpl: ObjectImpl + ObjectSubclass<Type: IsA<GcalCalendar>> {}

unsafe impl<T: GcalCalendarImpl> IsSubclassable<T> for GcalCalendar {}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    mod stub {
        use super::*;

        /// A `GcalCalendar` that never connects to Evolution Data Server (tests/gcal-stub-calendar.c).
        #[derive(Default)]
        pub struct GcalTestStubCalendar;

        #[glib::object_subclass]
        impl ObjectSubclass for GcalTestStubCalendar {
            const NAME: &'static str = "GcalTestStubCalendar";
            type Type = super::GcalTestStubCalendar;
            type ParentType = GcalCalendar;
            // Overrides the parent's GInitable implementation
            type Interfaces = (gio::Initable,);
        }

        impl ObjectImpl for GcalTestStubCalendar {}

        impl GcalCalendarImpl for GcalTestStubCalendar {}

        impl InitableImpl for GcalTestStubCalendar {
            fn init(&self, _cancellable: Option<&gio::Cancellable>) -> Result<(), glib::Error> {
                Ok(())
            }
        }
    }

    glib::wrapper! {
        pub struct GcalTestStubCalendar(ObjectSubclass<stub::GcalTestStubCalendar>)
            @extends GcalCalendar,
            @implements gio::Initable, gio::AsyncInitable;
    }

    /// A calendar for the `uid` source that never connects, like the tests' stub calendar.
    pub(crate) fn stub_calendar(uid: &str) -> GcalCalendar {
        let source = eds::ESource::new_with_uid(uid).unwrap();

        gio::Initable::builder::<GcalTestStubCalendar>()
            .property("source", source)
            .build(None::<&gio::Cancellable>)
            .unwrap()
            .upcast()
    }

    #[test]
    fn stub_calendar_properties() {
        crate::testing::init();

        let calendar = stub_calendar("kiwi-test-calendar");

        assert_eq!(calendar.id(), "kiwi-test-calendar");
        assert_eq!(calendar.property::<String>("id"), "kiwi-test-calendar");
        assert_eq!(calendar.color(), gdk::RGBA::WHITE);
        assert_eq!(calendar.property::<gdk::RGBA>("color"), gdk::RGBA::WHITE);
        assert_eq!(calendar.source().get_uid().as_deref(), Some("kiwi-test-calendar"));
        assert!(calendar.client().is_none());
        assert!(calendar.parent_source().is_none());
        assert!(!calendar.is_read_only());
    }

    #[test]
    fn new_rejects_sources_that_are_not_calendars() {
        crate::testing::init();

        let source = eds::ESource::new_with_uid("kiwi-test-not-a-calendar").unwrap();
        let context = glib::MainContext::new();
        let error = context.block_on(GcalCalendar::new(&source, None)).unwrap_err();

        assert!(error.matches(GcalCalendarError::NotCalendar));
    }

    #[test]
    #[ignore = "needs evolution-data-server: runs isolated in tests/eds.rs"]
    fn new_connects_to_the_default_calendar() {
        crate::testing::init();

        let context = glib::MainContext::new();
        let calendar = context.block_on(async {
            let registry = eds::ESourceRegistry::new_sync(None).unwrap().unwrap();
            let source = registry.ref_default_calendar().unwrap();
            GcalCalendar::new(&source, None).await
        });
        let calendar = calendar.unwrap();

        assert!(calendar.client().is_some());
        assert_eq!(calendar.id(), calendar.source().get_uid().unwrap());
    }
}
