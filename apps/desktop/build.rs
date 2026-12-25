// Lets the app find FFmpeg's shared libraries at run time (macOS/Linux):
// in the FFmpeg build it was linked against during development, and in
// the bundle's Frameworks folder (macOS) or beside the binary when shipped.
fn main() {
    // The version the app reports and compares against releases: the
    // release workflow sets GUME_VERSION from the tag.
    println!("cargo:rerun-if-env-changed=GUME_VERSION");
    let version = std::env::var("GUME_VERSION")
        .unwrap_or_else(|_| std::env::var("CARGO_PKG_VERSION").unwrap_or_default());
    let version = version.trim_start_matches("desktop-v").trim_start_matches('v');
    println!("cargo:rustc-env=GUME_VERSION={version}");

    println!("cargo:rerun-if-env-changed=FFMPEG_DIR");
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    // The app icon inside Gume.exe.
    if target == "windows" {
        println!("cargo:rerun-if-changed=packaging/windows/icon.ico");
        let mut resource = winresource::WindowsResource::new();
        resource.set_icon("packaging/windows/icon.ico");
        if let Err(error) = resource.compile() {
            println!("cargo:warning=could not embed the app icon: {error}");
        }
    }
    if target == "macos" {
        println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path/../Frameworks");
        println!("cargo:rustc-link-arg=-Wl,-rpath,@executable_path");
    } else if target == "linux" {
        println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
    }
    if target != "windows" {
        if let Some(dir) = std::env::var_os("FFMPEG_DIR") {
            let lib = std::path::Path::new(&dir).join("lib");
            println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib.display());
        }
    }
}
