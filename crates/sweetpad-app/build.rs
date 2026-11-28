fn main() {
    // The release workflow stamps the version from the git tag; local builds are "0.0.0".
    let version = std::env::var("SWEETPAD_VERSION").unwrap_or_else(|_| "0.0.0".into());
    println!("cargo:rustc-env=SWEETPAD_VERSION={version}");
    println!("cargo:rerun-if-env-changed=SWEETPAD_VERSION");
    println!("cargo:rerun-if-changed=../../assets/sweetpad.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let numeric = version.split('-').next().unwrap_or("0.0.0");
        let mut parts = numeric.split('.').map(|p| p.parse::<u16>().unwrap_or(0));
        let major = parts.next().unwrap_or(0);
        let minor = parts.next().unwrap_or(0);
        let patch = parts.next().unwrap_or(0);
        let ver_u64 = ((major as u64) << 48) | ((minor as u64) << 32) | ((patch as u64) << 16);

        let mut res = winresource::WindowsResource::new();
        let icon = std::path::Path::new("../../assets/sweetpad.ico");
        if icon.exists() {
            res.set_icon("../../assets/sweetpad.ico");
        }
        res.set_version_info(winresource::VersionInfo::FILEVERSION, ver_u64);
        res.set_version_info(winresource::VersionInfo::PRODUCTVERSION, ver_u64);
        res.set("ProductName", "SweetPad");
        res.set("FileDescription", "SweetPad");
        res.set("FileVersion", numeric);
        res.set("ProductVersion", &version);
        if let Err(e) = res.compile() {
            panic!("failed to compile Windows resource: {e}");
        }
    }
}
