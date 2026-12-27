// SPDX-License-Identifier: GPL-3.0-or-later
//
// A settings portal that is installed but does not start. A test binary of its own, because the
// bus address is read once per process.

use gtk::prelude::*;
use kiwi_calendar::enums::GcalTimeFormat;
use kiwi_calendar::gui::application::GcalApplication;
use kiwi_calendar::gui::event_editor::date_chooser_row::GcalDateChooserRow;

#[test]
fn broken_settings_portal() {
    let services = glib::mkdtemp(glib::tmp_dir().join("kiwi-calendar-portal-XXXXXX")).expect("a temporary directory");
    std::fs::write(
        services.join("org.freedesktop.portal.Desktop.service"),
        "[D-BUS Service]\nName=org.freedesktop.portal.Desktop\nExec=/bin/false\n",
    )
    .unwrap();

    // g_test_dbus_up() unsets these, and GTK needs them.
    let display = ["DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR"].map(|name| (name, std::env::var_os(name)));
    let bus = gio::TestDBus::new(gio::TestDBusFlags::NONE);
    bus.add_service_dir(services.to_str().unwrap());
    bus.up();
    // SAFETY: the only test of this process, before GTK starts.
    unsafe {
        std::env::set_var("GTK_A11Y", "none");
        for (name, value) in &display {
            if let Some(value) = value {
                std::env::set_var(name, value);
            }
        }
    }

    gtk::init().expect("a display");
    kiwi_calendar::testing::init_gtk();

    // The app and the event editor's date rows start with the default settings
    let app = GcalApplication::new();
    app.set_default();
    app.context().startup();
    assert_eq!(app.context().time_format(), GcalTimeFormat::Format24h);
    let row = glib::Object::new::<GcalDateChooserRow>();
    let date = glib::DateTime::from_utc(2030, 5, 6, 0, 0, 0.0).unwrap();
    row.set_date(&date);
    assert_eq!(row.date(), date);

    bus.stop();
    let _ = std::fs::remove_dir_all(services);
}
