// Compiles blueprints, GResource bundles and (for development runs) the GSettings schema.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

const APP_ID: &str = "io.github.kem_a.kiwicalendar";

fn find(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let p = entry.unwrap().path();
        if p.is_dir() {
            find(&p, ext, out);
        } else if p.to_string_lossy().ends_with(ext) {
            out.push(p);
        }
    }
}

fn main() {
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = manifest.join("src");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=data");
    println!("cargo:rerun-if-changed=data/{APP_ID}.gschema.xml.in");
    println!("cargo:rerun-if-changed=data/{APP_ID}.enums.xml");

    // Blueprints: one batch per directory, output mirrors the source tree.
    let mut blps = Vec::new();
    find(&src, ".blp", &mut blps);
    let mut dirs: Vec<PathBuf> = blps.iter().map(|p| p.parent().unwrap().to_path_buf()).collect();
    dirs.sort();
    dirs.dedup();
    for dir in &dirs {
        let rel = dir.strip_prefix(&src).unwrap();
        let target = out.join("ui").join(rel);
        fs::create_dir_all(&target).unwrap();
        let files: Vec<&PathBuf> = blps.iter().filter(|p| p.parent().unwrap() == dir).collect();
        let status = Command::new("blueprint-compiler")
            .arg("batch-compile")
            .arg(&target)
            .arg(dir)
            .args(&files)
            .status()
            .expect("blueprint-compiler not found");
        assert!(status.success(), "blueprint-compiler failed in {}", dir.display());
    }

    // Metainfo for the about dialog: `make` passes the translated file in KIWI_METAINFO;
    // plain cargo builds use the untranslated template.
    println!("cargo:rerun-if-env-changed=KIWI_METAINFO");
    let appdata = out.join("appdata");
    fs::create_dir_all(&appdata).unwrap();
    let metainfo = match env::var_os("KIWI_METAINFO") {
        Some(path) => {
            println!("cargo:rerun-if-changed={}", PathBuf::from(&path).display());
            fs::read_to_string(&path).expect("KIWI_METAINFO")
        }
        None => fs::read_to_string(src.join(format!("appdata/{APP_ID}.metainfo.xml.in.in")))
            .unwrap()
            .replace("@appid@", APP_ID),
    };
    fs::write(appdata.join(format!("{APP_ID}.metainfo.xml")), metainfo).unwrap();
    let gres = fs::read_to_string(src.join("appdata/appdata.gresource.xml.in"))
        .unwrap()
        .replace("@appid@", APP_ID);
    fs::write(appdata.join("appdata.gresource.xml"), gres).unwrap();
    glib_build_tools::compile_resources(&[&appdata], appdata.join("appdata.gresource.xml").to_str().unwrap(), "appdata.gresource");

    // GResource bundles, named after their manifest.
    let mut manifests = Vec::new();
    find(&src, ".gresource.xml", &mut manifests);
    for m in manifests {
        let dir = m.parent().unwrap();
        let rel = dir.strip_prefix(&src).unwrap();
        let ui_dir = out.join("ui").join(rel);
        let name = m.file_name().unwrap().to_string_lossy().replace(".gresource.xml", ".gresource");
        glib_build_tools::compile_resources(&[ui_dir.as_path(), dir], m.to_str().unwrap(), &name);
    }

    // GSettings schema for running from the build tree.
    let schemas = out.join("schemas");
    fs::create_dir_all(&schemas).unwrap();
    let schema = fs::read_to_string(manifest.join(format!("data/{APP_ID}.gschema.xml.in")))
        .unwrap()
        .replace("@GETTEXT_PACKAGE@", "kiwi-calendar");
    fs::write(schemas.join(format!("{APP_ID}.gschema.xml")), schema).unwrap();
    fs::copy(manifest.join(format!("data/{APP_ID}.enums.xml")), schemas.join(format!("{APP_ID}.enums.xml"))).unwrap();
    let status = Command::new("glib-compile-schemas").arg(&schemas).status().expect("glib-compile-schemas");
    assert!(status.success());
}
