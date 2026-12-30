fn main() {
    #[cfg(target_os = "macos")]
    {
        println!("cargo:rerun-if-changed=native/mac_bridge.m");
        println!("cargo:rerun-if-changed=native/mac_mirror_bridge.m");
        cc::Build::new()
            .file("native/mac_bridge.m")
            .file("native/mac_mirror_bridge.m")
            .flag("-fobjc-arc")
            .flag("-Wno-deprecated-declarations")
            .compile("eman_mac_bridge");

        for fw in [
            "ScreenCaptureKit",
            "VideoToolbox",
            "CoreMedia",
            "CoreVideo",
            "CoreGraphics",
            "ApplicationServices",
            "AppKit",
            "QuartzCore",
            "CoreImage",
            "CoreFoundation",
            "Foundation",
        ] {
            println!("cargo:rustc-link-lib=framework={fw}");
        }
    }
}
