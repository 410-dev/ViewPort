fn main() {
    let mut attributes = tauri_build::Attributes::new();
    // Tauri embeds its manifest in the app only. Test executables need one too: the
    // dialog code imports TaskDialogIndirect, which exists only in Common Controls v6, and
    // without the manifest a test binary fails to start (STATUS_ENTRYPOINT_NOT_FOUND).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        attributes = attributes.windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest());
        let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("windows-app-manifest.xml");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        println!("cargo:rerun-if-changed=ios/native.m");
        // Modules link the system frameworks by themselves.
        cc::Build::new()
            .file("ios/native.m")
            .flag("-fobjc-arc")
            .flag("-fmodules")
            .flag("-Wno-deprecated-declarations")
            .flag("-Wno-unused-parameter")
            .flag("-Wno-unguarded-availability-new")
            .compile("viewport_ios");
    }
    tauri_build::try_build(attributes).expect("tauri build");
}
