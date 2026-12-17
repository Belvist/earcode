fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" {
        println!("cargo:rerun-if-changed=native/window.m");
        println!("cargo:rerun-if-changed=native/computer.m");
        println!("cargo:rustc-link-lib=framework=ApplicationServices");
        cc::Build::new()
            .file("native/window.m")
            .file("native/computer.m")
            .flag("-fobjc-arc")
            .compile("earai_window");
        println!("cargo:rustc-link-lib=framework=AppKit");
        println!("cargo:rustc-link-lib=framework=WebKit");
    }
}
