fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=../../icons/icon.ico");
        tauri_winres::WindowsResource::new()
            .set_icon("../../icons/icon.ico")
            .set("ProductName", "neisora")
            .set("FileDescription", "neisora Update Helper")
            .set("OriginalFilename", "neisora-update.exe")
            .compile()
            .expect("embed updater icon and version");
    }
}
