fn main() {
    println!("cargo:rerun-if-env-changed=MPV_LIB_DIR");
    if let Some(dir) = std::env::var_os("MPV_LIB_DIR") {
        let path = std::path::PathBuf::from(dir);
        assert!(
            path.is_absolute() && path.is_dir(),
            "MPV_LIB_DIR must be an absolute library directory"
        );
        println!("cargo:rustc-link-search=native={}", path.display());
    }
}
