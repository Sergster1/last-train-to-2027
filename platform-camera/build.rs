fn main() {
    println!("cargo:rerun-if-changed=assets");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("assets/icon.ico").set("ProductName", "Platform Camera").set("FileDescription", "Platform Camera").set("LegalCopyright", "MIT licence");
    r.compile().expect("resources");
}
