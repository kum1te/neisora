use std::{env, path::PathBuf, process::Command};

fn run(command: &mut Command) {
    assert!(
        command.status().expect("start native build tool").success(),
        "Qt bridge build failed"
    );
}

fn main() {
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=../../icons/icon.ico");
        tauri_winres::WindowsResource::new()
            .set_icon("../../icons/icon.ico")
            .set("ProductName", "neisora")
            .set("FileDescription", "neisora")
            .set("OriginalFilename", "neisora.exe")
            .set("InternalName", "neisora")
            .compile_for(&["neisora-qt"])
            .expect("embed Windows application icon and version");
    }

    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("qt");
    run(Command::new("cmake")
        .args(["-S", "native", "-B"])
        .arg(&output)
        .arg(if env::var_os("CARGO_FEATURE_UI_FIXTURES").is_some() {
            "-DNEISORA_UI_FIXTURES=ON"
        } else {
            "-DNEISORA_UI_FIXTURES=OFF"
        })
        .args([
            "-DCMAKE_BUILD_TYPE=Release",
            "-DCMAKE_POSITION_INDEPENDENT_CODE=ON",
        ]));
    run(Command::new("cmake").arg("--build").arg(&output).args([
        "--config",
        "Release",
        "--parallel",
        "2",
    ]));
    println!("cargo:rustc-link-search=native={}", output.display());
    println!("cargo:rustc-link-lib=static=neisora-qt-ui");
    let os = env::var("CARGO_CFG_TARGET_OS").unwrap();
    if os == "macos" {
        // Leave Mach-O load-command space for macdeployqt and install_name_tool.
        println!("cargo:rustc-link-arg=-Wl,-headerpad_max_install_names");
        println!("cargo:rustc-link-lib=dylib=c++");
    } else if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        println!("cargo:rustc-link-lib=dylib=stdc++");
    }
    let links =
        std::fs::read_to_string(output.join("qt-link-Release.txt")).expect("CMake Qt libraries");
    let mut rpaths = std::collections::BTreeSet::new();
    for lib in links.lines() {
        assert!(
            std::path::Path::new(lib).is_file(),
            "missing Qt library {lib}"
        );
        println!("cargo:rustc-link-arg={lib}");
        if os == "macos" {
            let parent = std::path::Path::new(lib)
                .ancestors()
                .find(|p| p.extension().is_some_and(|e| e == "framework"))
                .unwrap_or_else(|| std::path::Path::new(lib))
                .parent()
                .unwrap();
            rpaths.insert(parent);
        }
    }
    for path in rpaths {
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", path.display());
    }
    if os == "linux" {
        let flags = Command::new("pkg-config")
            .arg("--libs")
            .arg("gio-2.0")
            .output()
            .expect("pkg-config Qt6");
        assert!(
            flags.status.success(),
            "Qt6 development libraries are required"
        );
        for flag in String::from_utf8(flags.stdout).unwrap().split_whitespace() {
            if let Some(lib) = flag.strip_prefix("-l") {
                println!("cargo:rustc-link-lib={lib}");
            }
            if let Some(path) = flag.strip_prefix("-L") {
                println!("cargo:rustc-link-search=native={path}");
            }
        }
    }
    for key in ["CMAKE_PREFIX_PATH", "CMAKE_GENERATOR", "Qt6_DIR"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    println!("cargo:rerun-if-changed=native");
    println!("cargo:rerun-if-changed=../../icons/icon.png");
    if env::var("PROFILE").as_deref() == Ok("release")
        || env::var_os("CARGO_FEATURE_UI_FIXTURES").is_some()
    {
        println!("cargo:rerun-if-changed=qml");
    }
    println!("cargo:rerun-if-changed=../native-shell/ui/icons");
}
