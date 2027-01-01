fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=risorse/icona.ico");
    // Controlli moderni di Windows per la finestrella della città
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'");
    winresource::WindowsResource::new()
        .set_icon("risorse/icona.ico")
        .set("ProductName", "LiquidNotch")
        .set("FileDescription", "LiquidNotch")
        .set("OriginalFilename", "LiquidNotch.exe")
        .compile()
        .expect("risorse dell'exe");
}
