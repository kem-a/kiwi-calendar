fn main() {
    println!("cargo:rustc-check-cfg=cfg(libical4)");
    for lib in [
        "libecal-2.0",
        "libedataserver-1.2",
        "libedataserverui4-1.0",
        "libical-glib",
        "libgeoclue-2.0",
    ] {
        let found = pkg_config::Config::new()
            .probe(lib)
            .unwrap_or_else(|e| panic!("{lib}: {e}"));
        // libical 4 renamed a few functions and error codes, see src/manual.rs
        if lib == "libical-glib" && found.version.split('.').next().and_then(|v| v.parse().ok()) >= Some(4u32) {
            println!("cargo:rustc-cfg=libical4");
        }
    }
}
