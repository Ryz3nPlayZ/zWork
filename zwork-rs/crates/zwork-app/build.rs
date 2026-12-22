fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // The exe's icon and the name Task Manager shows. Windows reads both from the file.
    #[cfg(windows)]
    {
        let icon = "../../../app/src-tauri/icons/icon.ico";
        println!("cargo:rerun-if-changed={icon}");
        winresource::WindowsResource::new()
            .set_icon(icon)
            .set("ProductName", "zWork Test")
            .set("FileDescription", "zWork Test")
            .compile()
            .expect("could not add the icon to the exe");
    }
}
