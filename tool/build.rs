use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-env-changed=SPARE_DONGLE_IMAGES");
    let stream = match std::env::var_os("SPARE_DONGLE_IMAGES") {
        Some(path) => {
            assert!(
                std::path::Path::new(&path).is_absolute(),
                "SPARE_DONGLE_IMAGES must be an absolute path, as build scripts run in tool/: {}",
                path.display()
            );
            let path = std::fs::canonicalize(&path)
                .unwrap_or_else(|e| panic!("SPARE_DONGLE_IMAGES {}: {e}", path.display()));
            println!("cargo:rerun-if-changed={}", path.display());
            format!("Some(include_bytes!({:?}))", path.display().to_string())
        }
        None => "None".into(),
    };
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    std::fs::write(
        out.join("images.rs"),
        format!("pub const STREAM: Option<&[u8]> = {stream};\n"),
    )
    .expect("writing images.rs");
}
