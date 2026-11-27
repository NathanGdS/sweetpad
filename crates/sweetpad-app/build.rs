fn main() {
    // The release workflow stamps the version from the git tag; local builds are "0.0.0".
    let version = std::env::var("SWEETPAD_VERSION").unwrap_or_else(|_| "0.0.0".into());
    println!("cargo:rustc-env=SWEETPAD_VERSION={version}");
    println!("cargo:rerun-if-env-changed=SWEETPAD_VERSION");
}
