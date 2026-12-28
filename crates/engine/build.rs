//! Writes down which version of each tracer is built in.

use std::path::Path;

use tracerforge_shared::update;

fn main() {
    let folder = Path::new("../..");
    for file in ["Cargo.toml", "Cargo.lock"] {
        println!("cargo:rerun-if-changed=../../{file}");
    }
    for (_, source) in update::sources(folder).unwrap_or_default() {
        if Path::new(&source).is_absolute() {
            for file in ["src", "Cargo.toml", ".git/HEAD", ".git/index"] {
                println!("cargo:rerun-if-changed={source}/{file}");
            }
        }
    }
    let versions = update::versions(folder).unwrap_or_default();
    let versions = serde_json::to_string(&versions).unwrap_or_default();
    println!("cargo:rustc-env=TRACERS={versions}");
}
