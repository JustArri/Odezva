fn main() {
    // The license is baked into every program; a new text rebuilds them.
    println!("cargo:rerun-if-changed=../LICENSE.md");
    // The commit a build is made from, when the build gives it: a source
    // tree without its history, such as a copy to a build machine, has none.
    println!("cargo:rerun-if-env-changed=ODEZVA_COMMIT");
    let commit = std::env::var("ODEZVA_COMMIT")
        .ok()
        .filter(|commit| !commit.trim().is_empty())
        .unwrap_or_else(|| "unrecorded".into());
    println!("cargo:rustc-env=ODEZVA_COMMIT={}", commit.trim());
}
