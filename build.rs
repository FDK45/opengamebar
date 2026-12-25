//! Symbol und Programmname fuer Startmenue, Taskleiste und Lautstaerkemixer von Windows

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("assets/icon.ico").set("ProductName", "OpenGameBar").set("FileDescription", "OpenGameBar").compile().expect("Symbol einbetten");
}
