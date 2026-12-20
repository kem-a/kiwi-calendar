// Registers the GResource bundles compiled by build.rs.

pub fn register() {
    gio::resources_register_include!("appdata.gresource").unwrap();
    gio::resources_register_include!("gui.gresource").unwrap();
    gio::resources_register_include!("calendar-management.gresource").unwrap();
    gio::resources_register_include!("common.gresource").unwrap();
    gio::resources_register_include!("event-editor.gresource").unwrap();
    gio::resources_register_include!("icons.gresource").unwrap();
    gio::resources_register_include!("importer.gresource").unwrap();
    gio::resources_register_include!("views.gresource").unwrap();
    gio::resources_register_include!("theme.gresource").unwrap();
}

/// Makes the development schema visible when the app is not installed. It must not touch the
/// default `SettingsSchemaSource`: that caches the schema directories before the variable is set.
pub fn ensure_schema() {
    if std::env::var_os("GSETTINGS_SCHEMA_DIR").is_some() {
        return;
    }
    let mut dirs = vec![glib::user_data_dir()];
    dirs.extend(glib::system_data_dirs());
    let installed = dirs.iter().any(|dir| {
        let dir = dir.join("glib-2.0").join("schemas");
        dir.join("gschemas.compiled").exists()
            && gio::SettingsSchemaSource::from_directory(&dir, None, false)
                .ok()
                .and_then(|source| source.lookup(crate::config::APPLICATION_ID, false))
                .is_some()
    });
    if !installed {
        // SAFETY: called at startup before any other thread exists.
        unsafe { std::env::set_var("GSETTINGS_SCHEMA_DIR", crate::config::DEV_SCHEMA_DIR) };
    }
}
