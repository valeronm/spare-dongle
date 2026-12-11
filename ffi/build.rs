use std::path::PathBuf;

const CRATES: &[&str] = &["wire", "report", "hidmap", "hidkeys", "nuphy"];

fn main() {
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let config = cbindgen::Config::from_file(dir.join("cbindgen.toml")).unwrap();
    // The C build names the header's path, since it cannot find OUT_DIR.
    let header = PathBuf::from(
        std::env::var("DIAGWIRE_HEADER")
            .unwrap_or_else(|_| format!("{}/diagwire.h", std::env::var("OUT_DIR").unwrap())),
    );
    cbindgen::Builder::new()
        .with_config(config)
        .with_crate(&dir)
        .generate()
        .unwrap()
        .write_to_file(&header);
    println!("cargo::rerun-if-changed=cbindgen.toml");
    println!("cargo::rerun-if-changed=src");
    for name in CRATES {
        println!("cargo::rerun-if-changed=../{name}/src");
    }
    println!("cargo::rerun-if-env-changed=DIAGWIRE_HEADER");
}
