//! Embeds the app icon and version information into the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("FileDescription", "Pixelift command-line image upscaler");
        res.set("ProductName", "Pixelift");
        if let Err(e) = res.compile() {
            // A missing resource compiler should not break the build.
            println!("cargo:warning=could not embed the Windows icon: {e}");
        }
    }
}
