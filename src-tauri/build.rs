use std::path::PathBuf;
use std::process::Command;

fn main() {
    build_apple_translation_bridge();
    tauri_build::build()
}

/// Spike（spike/apple-translation）：用系統 swiftc 把 swift/AppleTranslation.swift 編成 static lib。
/// 不需任何新 crate。部署目標 macOS 12（Swift Concurrency 隨 OS 內建的最低版本）；
/// Translation.framework 以 weak link 連結，舊系統可啟動，執行期由 #available 擋。
fn build_apple_translation_bridge() {
    let src = PathBuf::from("swift/AppleTranslation.swift");
    println!("cargo:rerun-if-changed={}", src.display());
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let lib = out.join("libsumi_apple_translation.a");

    // 依 SDK 版本加編譯條件，舊 SDK 也編得過（功能降級）：
    //   SDK ≥ 26.0 → SUMI_SDK_INSTALLED_SOURCE（無視窗 session、notInstalled 錯誤）
    //   SDK ≥ 26.4 → SUMI_SDK_STRATEGY（lowLatency / highFidelity）
    // SUMI_FORCE_SDK_VERSION=26.0 / 15.5 可在新 SDK 上模擬舊 SDK 的建置路徑（驗證降級用）。
    println!("cargo:rerun-if-env-changed=SUMI_FORCE_SDK_VERSION");
    let sdk_version = std::env::var("SUMI_FORCE_SDK_VERSION")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| xcrun(&["--show-sdk-version"]));
    let installed_source = sdk_at_least(&sdk_version, 26, 0);
    let strategy_api = sdk_at_least(&sdk_version, 26, 4);
    println!(
        "cargo:warning=Apple Translation bridge: SDK {sdk_version}, installedSource {}, strategy {}",
        if installed_source { "on" } else { "off" },
        if strategy_api { "on" } else { "off" }
    );

    let mut cmd = Command::new("xcrun");
    cmd.arg("swiftc");
    if installed_source {
        cmd.args(["-D", "SUMI_SDK_INSTALLED_SOURCE"]);
    }
    if strategy_api {
        cmd.args(["-D", "SUMI_SDK_STRATEGY"]);
    }
    let status = cmd
        .args(["-O", "-parse-as-library", "-emit-library", "-static"])
        .args(["-target", "arm64-apple-macos12.0"])
        .args(["-module-name", "SumiAppleTranslation"])
        // 不讓 autolink 強連 Translation；改在下面以 weak_framework 連。
        .args(["-Xfrontend", "-disable-autolink-framework", "-Xfrontend", "Translation"])
        // 體感實驗：FoundationModels 同樣 weak link（macOS 26 以前沒有這個 framework）。
        .args(["-Xfrontend", "-disable-autolink-framework", "-Xfrontend", "FoundationModels"])
        .arg("-o")
        .arg(&lib)
        .arg(&src)
        .status()
        .expect("failed to run xcrun swiftc");
    assert!(status.success(), "swiftc failed for {}", src.display());

    let sdk = xcrun(&["--show-sdk-path"]);
    let swiftc = xcrun(&["-f", "swiftc"]);
    let toolchain_lib = PathBuf::from(&swiftc)
        .parent()
        .unwrap()
        .join("../lib/swift/macosx");

    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=sumi_apple_translation");
    println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
    println!("cargo:rustc-link-search=native={}", toolchain_lib.display());
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    println!("cargo:rustc-link-arg=-Wl,-weak_framework,Translation");
    println!("cargo:rustc-link-arg=-Wl,-weak_framework,FoundationModels");
}

fn sdk_at_least(version: &str, major: u32, minor: u32) -> bool {
    let mut it = version.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let (ma, mi) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
    (ma, mi) >= (major, minor)
}

fn xcrun(args: &[&str]) -> String {
    let o = Command::new("xcrun").args(args).output().expect("xcrun");
    String::from_utf8(o.stdout).unwrap().trim().to_string()
}
