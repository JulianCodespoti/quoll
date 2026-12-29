//! Asks Windows for its newer heap, which gives back what lies free between small blocks (`src/pages.rs` has the large ones).
fn main() {
    let file = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("graphite.manifest");
    println!("cargo:rerun-if-changed=graphite.manifest");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", file.display());
}
