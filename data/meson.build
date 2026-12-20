subdir('icons')

# The enums used by the schema (static copy of the former glib-mkenums output)
enums_xml = []
configure_file(
  input: meson.global_source_root() / 'rust' / 'kiwi-calendar' / 'data' / 'io.github.kem_a.kiwicalendar.enums.xml',
  output: 'io.github.kem_a.kiwicalendar.enums.xml',
  copy: true,
  install: true,
  install_dir: calendar_schemadir
)

# Desktop files
# Note: This name is registered in rust/kiwi-calendar/src/weather/weather_service.rs.
desktop_conf = configuration_data()
desktop_conf.set('icon', application_id)
desktop = i18n.merge_file(
  type: 'desktop',
  input: configure_file(
    input: files('io.github.kem_a.kiwicalendar.desktop.in.in'),
    output: 'io.github.kem_a.kiwicalendar.desktop.in',
    configuration: desktop_conf
  ),
  output: '@0@.desktop'.format(application_id),
  po_dir: po_dir,
  install: true,
  install_dir: calendar_datadir / 'applications'
)

# GSettings schema
schema_conf = configuration_data()
schema_conf.set('GETTEXT_PACKAGE', meson.project_name())

schema = 'io.github.kem_a.kiwicalendar.gschema.xml'

schema_xml = configure_file(
  input: schema + '.in',
  output: schema,
  install: true,
  install_dir: calendar_schemadir,
  configuration: schema_conf
)

output = 'gschemas.compiled'

# for unit tests - gnome.compile_schemas() only looks in srcdir
compiled_schemas = custom_target(
   output,
    input: schema_xml,
   output: output,
  command: [find_program('glib-compile-schemas'), meson.current_build_dir()],
  depends: enums_xml
)

# DBus service files
service_conf = configuration_data()
service_conf.set('appid', application_id)
service_conf.set('bindir', calendar_bindir)
service = 'io.github.kem_a.kiwicalendar.service'

configure_file(
          input: service + '.in',
         output: '@0@.service'.format(application_id),
        install: true,
    install_dir: calendar_datadir / 'dbus-1' / 'services',
  configuration: service_conf
)
