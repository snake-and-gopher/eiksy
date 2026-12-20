fn main() {
    println!("cargo:rerun-if-env-changed=EIKSY_VERSION");
    let version =
        std::env::var("EIKSY_VERSION").unwrap_or_else(|_| env!("CARGO_PKG_VERSION").into());
    println!("cargo:rustc-env=EIKSY_VERSION={version}");
}
