fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=risorse/icona.ico");
    // Controlli moderni di Windows per la finestrella della città
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'");
    winresource::WindowsResource::new()
        .set_icon("risorse/icona.ico")
        .set("ProductName", "Island")
        .set("FileDescription", "Island")
        .set("OriginalFilename", "Island.exe")
        .set("CompanyName", "Atharv Shukla")
        .set("LegalCopyright", "Copyright (c) 2026 Heska99, 2027 Atharv Shukla. MIT License.")
        .compile()
        .expect("risorse dell'exe");
}
