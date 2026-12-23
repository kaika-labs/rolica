//! The UI and the built-in roles are compiled into the binary, so rebuild when they change.
fn main() {
    println!("cargo:rerun-if-changed=ui/dist");
    println!("cargo:rerun-if-changed=assets/roles");
    if !std::path::Path::new("ui/dist/index.html").exists() {
        println!("cargo:warning=the UI is not built; run: cd ui && npm ci && npm run build");
    }
}
