fn main() {
    println!("cargo:rerun-if-changed=lumen.ico");
    let mut r = winresource::WindowsResource::new();
    r.set_icon_with_id("lumen.ico", "1").set("ProductName", "Lumen").set("FileDescription", "Lumen");
    r.compile().expect("icon");
}
