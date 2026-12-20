fn main() {
    for lib in [
        "libecal-2.0",
        "libedataserver-1.2",
        "libedataserverui4-1.0",
        "libical-glib",
        "libgeoclue-2.0",
    ] {
        pkg_config::Config::new()
            .probe(lib)
            .unwrap_or_else(|e| panic!("{lib}: {e}"));
    }
}
