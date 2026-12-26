//! Icon and program name for the Windows start menu, taskbar and volume mixer

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("assets/icon.ico").set("ProductName", "OpenGameBar").set("FileDescription", "OpenGameBar").compile().expect("embed the icon");
}
