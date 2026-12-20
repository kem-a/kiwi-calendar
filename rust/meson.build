# Builds Kiwi Calendar with cargo (called from the top-level meson.build).
# Keep CARGO_TARGET_DIR outside synced folders; it defaults to the Meson build dir.

cargo = find_program('cargo')

cargo_target_dir = run_command('sh', '-c', 'printf %s "$CARGO_TARGET_DIR"', check: false).stdout().strip()
if cargo_target_dir == ''
  cargo_target_dir = meson.current_build_dir() / 'target'
endif

if get_option('buildtype') == 'debug'
  rust_profile_dir = 'debug'
  cargo_profile_args = []
else
  rust_profile_dir = 'release'
  cargo_profile_args = ['--release']
endif

# Translated metainfo, embedded for the about dialog (as src/appdata does for C)
appdata_conf = configuration_data()
appdata_conf.set('appid', application_id)
appdata = i18n.merge_file(
  input: configure_file(
    input: files('kiwi-calendar/src/appdata/io.github.kem_a.kiwicalendar.metainfo.xml.in.in'),
    output: 'io.github.kem_a.kiwicalendar.metainfo.xml.in',
    configuration: appdata_conf
  ),
  output: '@0@.metainfo.xml'.format(application_id),
  po_dir: po_dir,
  install: true,
  install_dir: calendar_datadir / 'metainfo'
)

cargo_env = environment()
cargo_env.set('CARGO_TARGET_DIR', cargo_target_dir)
cargo_env.set('KIWI_APPLICATION_ID', application_id)
cargo_env.set('KIWI_VERSION', calendar_version + rev)
cargo_env.set('KIWI_MAJOR_VERSION', calendar_major_version)
cargo_env.set('KIWI_RELEASE_TAG', release_tag)
cargo_env.set('KIWI_PROFILE', profile)
cargo_env.set('KIWI_NAME_SUFFIX', name_suffix)
cargo_env.set('KIWI_LOCALEDIR', calendar_localedir)
cargo_env.set('KIWI_PKGDATADIR', calendar_pkgdatadir)
cargo_env.set('KIWI_METAINFO', appdata.full_path())

cargo_args = ['--manifest-path', meson.current_source_dir() / 'Cargo.toml', '-p', 'kiwi-calendar'] + cargo_profile_args

custom_target(
  'kiwi-calendar',
  build_by_default: true,
  build_always_stale: true,
  console: true,
  depends: appdata,
  output: meson.project_name(),
  install: true,
  install_dir: calendar_bindir,
  env: cargo_env,
  command: [files('tools/cargo-build.sh'), cargo, '@OUTPUT@', rust_profile_dir] + cargo_args,
)

test(
  'cargo-test',
  cargo,
  args: ['test'] + cargo_args + ['--', '--test-threads=1'],
  env: cargo_env,
  timeout: 1800,
  is_parallel: false,
)
