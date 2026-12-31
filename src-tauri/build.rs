use std::{env, path::PathBuf, process::Command};

fn apple_support() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        other => panic!("Unsupported Mac architecture: {other}"),
    };
    let files = [
        "src/Apple.swift",
        "src/DesktopPin.swift",
        "src/DingTalkDrop.swift",
        "src/QuickLook.swift",
        "src/ShortcutRecorder.swift",
        "src/smart/TranslationBridge.swift",
    ];
    for path in files {
        println!("cargo:rerun-if-changed={path}");
    }
    let xcrun = |key: &str| {
        let output = Command::new("xcrun")
            .args(["--sdk", "macosx", key])
            .output()
            .unwrap();
        assert!(output.status.success(), "macOS SDK not found");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let sdk = xcrun("--show-sdk-path");
    let swift = Command::new("xcrun")
        .args(["--find", "swiftc"])
        .output()
        .unwrap();
    let swiftc = PathBuf::from(String::from_utf8(swift.stdout).unwrap().trim());
    let runtime = swiftc
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("lib/swift/macosx");
    let result = Command::new(&swiftc)
        .args([
            "-target",
            &format!("{arch}-apple-macosx11.0"),
            "-sdk",
            &sdk,
            "-swift-version",
            "5",
            "-O",
            "-parse-as-library",
            "-module-name",
            "GGGApple",
            "-emit-library",
            "-static",
        ])
        .args(files)
        .arg("-o")
        .arg(out.join("libGGGApple.a"))
        .status()
        .expect("Swift compiler missing");
    assert!(result.success(), "Failed to build macOS integration");
    for path in [out, runtime, PathBuf::from(sdk).join("usr/lib/swift")] {
        println!("cargo:rustc-link-search=native={}", path.display());
    }
    println!("cargo:rustc-link-lib=static=GGGApple");
    println!("cargo:rustc-link-arg=-Wl,-weak_framework,Translation");
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        apple_support();
    }
    tauri_build::build();
}
