fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-env-changed=PLATFORM_CAMERA_SERVER");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/icon.ico").set("ProductName", "Platform Camera").set("FileDescription", "Platform Camera").set("LegalCopyright", "PolyForm NC");
    r.compile().expect("resources");
}
