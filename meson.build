project(
  'kiwi-calendar',
           version: '52.alpha',
           license: 'GPL3+',
     meson_version: '>= 0.58.0'
)


###########
# Version #
###########

calendar_version = meson.project_version()
version_array = calendar_version.split('.')
calendar_major_version = version_array[0]
calendar_minor_version = version_array[1]


#################
# Default paths #
#################

calendar_prefix = get_option('prefix')
calendar_bindir = calendar_prefix / get_option('bindir')
calendar_localedir = calendar_prefix / get_option('localedir')
calendar_datadir = calendar_prefix / get_option('datadir')
calendar_pkgdatadir = calendar_datadir / meson.project_name()
calendar_schemadir = calendar_datadir / 'glib-2.0' / 'schemas'


###########
# Options #
###########

if get_option('profile') == 'development'
  find_program('git')
  rev_txt = run_command('git','rev-parse','--short','HEAD', check: true).stdout().strip()
  profile = 'Devel'
  name_suffix = ' (Development)'
  rev = '-@0@'.format(rev_txt)
else
  profile = ''
  name_suffix = ''
  rev = ''
endif

if profile == ''
  application_id = 'io.github.kem_a.kiwicalendar'
else
  application_id = 'io.github.kem_a.kiwicalendar.@0@'.format(profile)
endif
calendar_buildtype = get_option('buildtype')
development_release = calendar_minor_version.startswith('alpha') or \
                      calendar_minor_version.startswith('beta') or \
                      calendar_minor_version.startswith('rc')
calendar_debug = development_release or calendar_buildtype.contains('debug')

# release tag for the about dialog and metainfo release infos
if development_release
  release_tag = calendar_version.replace('.', '~')
else
  release_tag = calendar_version
endif


################
# Dependencies #
################

# Linked by cargo (rust/); checked here so a missing library fails at configure time.
dependency('libical-glib', version: '>= 3.0')
dependency('libedataserverui4-1.0', version: '>= 3.45.1')
dependency('libedataserver-1.2', version: '>= 3.45.1')
dependency('libecal-2.0', version: '>= 3.45.1')
dependency('libsoup-3.0')
dependency('libadwaita-1', version: '>= 1.8.alpha')
dependency('glib-2.0', version: '>= 2.80.0')
dependency('gio-2.0', version: '>= 2.80.0')
dependency('gtk4', version: '>= 4.22.0')
dependency('gweather4')
dependency('libgeoclue-2.0', version: '>=2.4')

gnome = import('gnome')
i18n = import('i18n')

data_dir = meson.global_source_root() / 'data'
po_dir = meson.global_source_root() / 'po'


###########
# Subdirs #
###########

subdir('data')
subdir('rust')
subdir('po')

summary({
  'Source': meson.global_source_root(),
  'Prefix': calendar_prefix,
})
summary({
  'Debug': calendar_debug,
}, section: 'Development')


###########
# Scripts #
###########

gnome.post_install(
  glib_compile_schemas: true,
  gtk_update_icon_cache: true,
)
