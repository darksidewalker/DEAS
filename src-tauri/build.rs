fn main() {
    // The server build has no window, no bundled interface and no Tauri permissions.
    #[cfg(feature = "desktop")]
    desktop();
}

#[cfg(feature = "desktop")]
fn desktop() {
    // On Windows MSVC hosts, embed the Common Controls v6 manifest via the linker
    // so `--lib` test executables also receive it (`rfd` imports
    // `comctl32.dll!TaskDialogIndirect`, which requires ComCtl32 v6), while
    // `tauri-build` keeps VERSIONINFO and the application icon in `resource.lib`.
    // Cross-builds from non-Windows hosts keep the default `tauri_build::build()`.
    if cfg!(windows)
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
        && std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    {
        tauri_build::try_build(
            tauri_build::Attributes::new()
                .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest()),
        )
        .expect("failed to run tauri-build");
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'"
        );
    } else {
        tauri_build::build();
    }
}
