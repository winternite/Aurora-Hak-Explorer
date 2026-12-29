fn main() {
    let version = std::env::var("CARGO_PKG_VERSION").expect("Cargo package version");
    // Public letter suffixes use 1.3.9c; Cargo stores them as 1.3.9+c.
    println!(
        "cargo:rustc-env=AHE_DISPLAY_VERSION={}",
        version.replace('+', "")
    );
    println!("cargo:rerun-if-changed=assets/aheicon.ico");
    println!("cargo:rerun-if-changed=packaging/aurora-hak-explorer.rc");
    println!("cargo:rerun-if-env-changed=RC");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("packaging/aurora-hak-explorer.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
}
