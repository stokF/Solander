//! Gives the Windows .exe its icon and version details, which Explorer,
//! the taskbar's jump list and Task Manager show, and has it load Windows'
//! own DLLs from the Windows folder only. Other builds skip this.

use std::env;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    // Checked at run time rather than with #[cfg(windows)], because a build
    // script runs on the machine doing the build, not the one it's for.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // 0x800 is LOAD_LIBRARY_SEARCH_SYSTEM32. Without it, a DLL planted beside
    // the .exe under the right name would be loaded in place of Windows' own.
    // Only Microsoft's linker can set this; see also main.rs.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/icon.ico")
        .set("ProductName", "Solander")
        .set("FileDescription", "Solander")
        .set("InternalName", "solander")
        .set("OriginalFilename", "solander.exe");
    if let Err(error) = resource.compile() {
        // The app still draws its own window icon; only Explorer would show
        // a generic one. Not worth failing the build over.
        println!("cargo:warning=Couldn't add the icon to the .exe: {error}");
    }
}
