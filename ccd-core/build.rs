fn main() {
    println!("cargo:rustc-check-cfg=cfg(ccd_embedded)");
    println!("cargo:rustc-cfg=ccd_embedded");
    let mut build = cc::Build::new();
    for name in ["Clipboard", "Cleanup", "Keychain", "Identity"] {
        let path = format!("../src-tauri/native/{name}.m");
        println!("cargo:rerun-if-changed={path}");
        build.file(path);
    }
    println!("cargo:rerun-if-changed=legacy.m");
    build
        .file("legacy.m")
        .flag("-fobjc-arc")
        .compile("ccd_native");
}
