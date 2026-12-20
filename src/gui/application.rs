// -*- mode: c; tab-width: 8; indent-tabs-mode: nil; c-basic-offset: 2 -*-
//
// gcal-application.c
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

use std::cell::{OnceCell, RefCell};
use std::ffi::{c_char, c_int, c_uint};
use std::ops::ControlFlow;
use std::sync::OnceLock;

use adw::prelude::*;
use adw::subclass::prelude::*;
use glib::translate::ToGlibPtr;

use crate::config::{APPLICATION_ID, PACKAGE_VERSION, RELEASE_TAG, VERSION};
use crate::core::context::GcalContext;
use crate::core::log::gcal_log_increase_verbosity;
use crate::core::manager::GcalManager;
use crate::gui::window::GcalWindow;
use crate::i18n::{c_format, gettext, gettext_noop};

const G_LOG_DOMAIN: &str = "GcalApplication";

// Runtime library versions, which the Rust bindings do not expose.
unsafe extern "C" {
    static glib_major_version: c_uint;
    static glib_minor_version: c_uint;
    static glib_micro_version: c_uint;
    static eds_major_version: c_uint;
    static eds_minor_version: c_uint;
    static eds_micro_version: c_uint;
}

/// The --verbose option callback (a GOptionArgFunc).
unsafe extern "C" fn verbose_cb(
    _option_name: *const c_char,
    _value: *const c_char,
    _data: glib::ffi::gpointer,
    _error: *mut *mut glib::ffi::GError,
) -> glib::ffi::gboolean {
    gcal_log_increase_verbosity();
    glib::ffi::GTRUE
}

/// `gcal_application_goptions`. "version" is read from the options dictionary instead of a
/// static variable; "verbose" keeps its callback, which `add_main_option()` cannot take.
fn add_main_options(app: &GcalApplication) {
    app.add_main_option(
        "quit",
        glib::Char::from(b'q'),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        gettext_noop("Quit Kiwi Calendar"),
        None,
    );
    app.add_main_option(
        "version",
        glib::Char::from(b'V'),
        glib::OptionFlags::NONE,
        glib::OptionArg::None,
        gettext_noop("Display version number"),
        None,
    );

    const VERBOSE_DESCRIPTION: &str = gettext_noop("Increase verbosity level. Can be used multiple times.");
    let entries = [
        glib::ffi::GOptionEntry {
            long_name: c"verbose".as_ptr(),
            short_name: b'v' as c_char,
            flags: glib::ffi::G_OPTION_FLAG_NO_ARG as c_int,
            arg: glib::ffi::G_OPTION_ARG_CALLBACK,
            arg_data: verbose_cb as *const () as glib::ffi::gpointer,
            description: glib::GStr::intern_from_str(VERBOSE_DESCRIPTION).as_ptr(),
            arg_description: std::ptr::null(),
        },
        // SAFETY: an all-zero GOptionEntry is the NULL terminator.
        unsafe { std::mem::zeroed() },
    ];
    // SAFETY: the entries are NULL-terminated and their strings are static; GApplication
    // copies the array.
    unsafe {
        gio::ffi::g_application_add_main_option_entries(
            app.upcast_ref::<gio::Application>().to_glib_none().0,
            entries.as_ptr(),
        );
    }

    app.add_main_option(
        "date",
        glib::Char::from(b'd'),
        glib::OptionFlags::NONE,
        glib::OptionArg::String,
        gettext_noop("Open calendar on the passed date"),
        None,
    );
    app.add_main_option(
        "uuid",
        glib::Char::from(b'u'),
        glib::OptionFlags::NONE,
        glib::OptionArg::String,
        gettext_noop("Open calendar showing the passed event"),
        None,
    );
}

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct GcalApplication {
        pub(super) window: glib::WeakRef<GcalWindow>,

        pub(super) uuid: RefCell<Option<String>>,
        pub(super) initial_date: RefCell<Option<glib::DateTime>>,

        pub(super) context: OnceCell<GcalContext>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for GcalApplication {
        const NAME: &'static str = "GcalApplication";
        type Type = super::GcalApplication;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for GcalApplication {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: OnceLock<Vec<glib::ParamSpec>> = OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![
                    glib::ParamSpecObject::builder::<GcalContext>("context")
                        .nick("Context")
                        .blurb("Context")
                        .read_only()
                        .explicit_notify()
                        .build(),
                    glib::ParamSpecObject::builder::<GcalManager>("manager")
                        .nick("The manager object")
                        .blurb("The manager object")
                        .read_only()
                        .build(),
                ]
            })
        }

        fn property(&self, _id: usize, pspec: &glib::ParamSpec) -> glib::Value {
            let obj = self.obj();
            match pspec.name() {
                "context" => obj.context().to_value(),
                "manager" => obj.context().manager().to_value(),
                _ => unreachable!(),
            }
        }

        fn constructed(&self) {
            self.parent_constructed();

            add_main_options(&self.obj());

            let _ = self.context.set(GcalContext::new());
        }
    }

    impl ApplicationImpl for GcalApplication {
        fn activate(&self) {
            let obj = self.obj();

            let window = match self.window.upgrade() {
                Some(window) => window,
                None => {
                    let initial_date = self
                        .initial_date
                        .borrow_mut()
                        .get_or_insert_with(|| {
                            glib::DateTime::now(&obj.context().timezone()).expect("current time")
                        })
                        .clone();

                    let window = GcalWindow::new_with_date(&obj, &initial_date);

                    self.window.set(Some(&window));
                    window.set_visible(true);
                    window
                }
            };

            window.present();

            if let Some(initial_date) = self.initial_date.take() {
                window.set_property("active-date", &initial_date);
            }

            if let Some(uuid) = self.uuid.take() {
                window.open_event_by_uuid(&uuid);
            }
        }

        fn startup(&self) {
            let obj = self.obj();

            // add actions
            obj.add_action_entries([
                gio::ActionEntry::builder("open-event")
                    .parameter_type(Some(glib::VariantTy::STRING))
                    .activate(|app: &super::GcalApplication, _, parameter| open_event(app, parameter))
                    .build(),
                gio::ActionEntry::builder("sync")
                    .activate(|app: &super::GcalApplication, _, _| sync(app))
                    .build(),
                gio::ActionEntry::builder("search")
                    .activate(|_: &super::GcalApplication, _, _| {})
                    .build(),
                gio::ActionEntry::builder("about")
                    .activate(|app: &super::GcalApplication, _, _| show_about(app))
                    .build(),
                gio::ActionEntry::builder("quit")
                    .activate(|app: &super::GcalApplication, _, _| quit(app))
                    .build(),
            ]);

            self.parent_startup();

            // C sets it before chaining up; gtk-rs needs GTK initialized by the parent first.
            gtk::Window::set_default_icon_name(APPLICATION_ID);

            // Started through D-Bus activation
            if obj.flags().contains(gio::ApplicationFlags::IS_SERVICE) {
                glib::g_message!(G_LOG_DOMAIN, "Running Calendar as a service");
                obj.set_inactivity_timeout(3 * 60 * 1000);
            }

            // Startup the manager
            obj.context().startup();
        }

        fn shutdown(&self) {
            let weather_service = self.obj().context().weather_service();
            weather_service.stop();

            self.parent_shutdown();
        }

        fn command_line(&self, command_line: &gio::ApplicationCommandLine) -> glib::ExitCode {
            let obj = self.obj();
            let options = command_line.options_dict();

            if options.contains("quit") {
                obj.quit();
                return glib::ExitCode::SUCCESS;
            }

            if options.contains("uuid") {
                let uuid = options.lookup_value("uuid", Some(glib::VariantTy::STRING));
                obj.set_uuid(uuid.as_ref().and_then(|uuid| uuid.str()));
            } else if options.contains("date") {
                let option = options.lookup_value("date", Some(glib::VariantTy::STRING));
                let date = option.as_ref().and_then(|date| date.str()).unwrap_or_default();

                match eds::e_time_parse_date_and_time(date) {
                    Some((year, month, day, hour, minute, _)) => {
                        let initial_date =
                            glib::DateTime::new(&obj.context().timezone(), year, month, day, hour, minute, 0.0).ok();

                        self.initial_date.replace(initial_date);
                    }
                    None => {
                        glib::g_warning!(G_LOG_DOMAIN, "Date {} is invalid", date);
                    }
                }
            }

            obj.activate();

            let arguments = command_line.arguments();
            if arguments.len() > 1 {
                let mut files: Vec<gio::File> = Vec::with_capacity(arguments.len() - 1);

                for arg in &arguments[1..] {
                    let file = command_line.create_file_for_arg(arg);

                    if arg.as_encoded_bytes().starts_with(b"-") || files.iter().any(|f| f.equal(&file)) {
                        continue;
                    }

                    files.push(file);
                }

                if !files.is_empty() {
                    obj.open(&files, "");
                }
            }

            glib::ExitCode::SUCCESS
        }

        fn handle_local_options(&self, options: &glib::VariantDict) -> ControlFlow<glib::ExitCode> {
            if options.contains("version") {
                glib::g_print!("kiwi-calendar: Version {}\n", PACKAGE_VERSION);
                return ControlFlow::Break(glib::ExitCode::SUCCESS);
            }

            ControlFlow::Continue(())
        }

        fn open(&self, files: &[gio::File], _hint: &str) {
            self.obj().activate();

            if let Some(window) = self.window.upgrade() {
                window.import_files(files);
            }
        }
    }

    impl GtkApplicationImpl for GcalApplication {}
    impl AdwApplicationImpl for GcalApplication {}
}

glib::wrapper! {
    pub struct GcalApplication(ObjectSubclass<imp::GcalApplication>)
        @extends adw::Application, gtk::Application, gio::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

/*
 * Callbacks
 */

fn open_event(app: &GcalApplication, parameter: Option<&glib::Variant>) {
    let event_uuid = parameter.and_then(|parameter| parameter.str()).expect("an event uuid");

    glib::g_debug!(G_LOG_DOMAIN, "Opening event {}", event_uuid);

    // C dereferences the window unconditionally; without one there is nothing to show.
    let Some(window) = app.imp().window.upgrade() else {
        return;
    };

    window.open_event_by_uuid(event_uuid);
    window.present();
}

fn sync(app: &GcalApplication) {
    let context = app.context();
    let weather_service = context.weather_service();

    context.manager().refresh();
    weather_service.update();
}

fn build_about_copyright() -> String {
    let dt = glib::DateTime::now_local().expect("current time");

    c_format(&gettext("Copyright © 2012–%d The Calendar authors"), &[&dt.year()])
}

fn build_system_information() -> String {
    // SAFETY: plain integers exported by GLib and libedataserver.
    let (glib_version, eds_version) = unsafe {
        (
            (glib_major_version, glib_minor_version, glib_micro_version),
            (eds_major_version, eds_minor_version, eds_micro_version),
        )
    };
    let display = gtk::gdk::Display::default().map(|display| display.type_().name()).unwrap_or("(null)");

    // The parenthesized compile-time versions of C have no equivalent without C headers.
    let mut str = format!("Kiwi Calendar (`{VERSION}`)\n\n");
    str += &format!("* Flatpak: {}\n", if std::path::Path::new("/.flatpak-info").exists() { "yes" } else { "no" });
    str += &format!("* GLib: {}.{}.{}\n", glib_version.0, glib_version.1, glib_version.2);
    str += &format!("* GTK: {}.{}.{}\n", gtk::major_version(), gtk::minor_version(), gtk::micro_version());
    str += &format!("* Libadwaita: {}.{}.{}\n", adw::major_version(), adw::minor_version(), adw::micro_version());
    str += &format!("* Soup: {}.{}.{}\n", soup::major_version(), soup::minor_version(), soup::micro_version());
    str += &format!("* EDS: {}.{}.{}\n", eds_version.0, eds_version.1, eds_version.2);
    str += &format!("* GdkDisplay: {display}");

    str
}

fn show_about(app: &GcalApplication) {
    const DEVELOPERS: &[&str] = &[
        "Erick Pérez Castellanos <erickpc@gnome.org>",
        "Georges Basile Stavracas Neto <georges.stavracas@gmail.com>",
        "Isaque Galdino <igaldino@gmail.com>",
        "Titouan Real <titouan.real@gmail.com>",
    ];
    const DESIGNERS: &[&str] = &[
        "Jakub Steiner <jimmac@gmail.com>",
        "Lapo Calamandrei <calamandrei@gmail.com>",
        "Philipp Sauberzweig",
        "Reda Lazri <the.red.shortcut@gmail.com>",
        "William Jon McCann <jmccann@redhat.com>",
    ];

    let copyright = build_about_copyright();
    let troubleshooting = build_system_information();

    let about = adw::AboutDialog::from_appdata("/io/github/kem_a/kiwicalendar/appdata", Some(RELEASE_TAG));

    about.set_designers(DESIGNERS);
    about.set_copyright(&copyright);
    about.set_developers(DEVELOPERS);
    about.set_debug_info(&troubleshooting);
    about.set_debug_info_filename("Calendar.txt");
    about.set_translator_credits(&gettext("translator-credits"));

    let weather_service = app.context().weather_service();
    about.add_legal_section(
        &gettext("Weather"),
        None,
        gtk::License::Custom,
        weather_service.attribution().as_deref(),
    );

    about.present(app.imp().window.upgrade().as_ref());
}

fn quit(app: &GcalApplication) {
    // C destroys the window unconditionally (a critical without one).
    if let Some(window) = app.imp().window.upgrade() {
        window.destroy();
    }
}

/* Public API */
impl GcalApplication {
    pub fn new() -> GcalApplication {
        glib::Object::builder()
            .property("resource-base-path", "/io/github/kem_a/kiwicalendar")
            .property("application-id", APPLICATION_ID)
            .property(
                "flags",
                gio::ApplicationFlags::HANDLES_COMMAND_LINE | gio::ApplicationFlags::HANDLES_OPEN,
            )
            .build()
    }

    /// Also the read-only "context" property. Widgets reach it through
    /// `crate::utils::utils::gcal_default_application().context()`.
    pub fn context(&self) -> GcalContext {
        self.imp().context.get().expect("constructed").clone()
    }

    /// The event to open on the next activation (`--uuid`).
    pub fn set_uuid(&self, app_uuid: Option<&str>) {
        self.imp().uuid.replace(app_uuid.map(str::to_owned));
    }
}

impl Default for GcalApplication {
    fn default() -> Self {
        Self::new()
    }
}
