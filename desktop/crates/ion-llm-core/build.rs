fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("TARGET").as_deref() == Ok("x86_64-pc-windows-msvc") {
        println!("cargo:rerun-if-changed=native/draft-vocab");
        // The bridge links the C++ standard library statically (/MT), so no
        // executable needs MSVCP140.dll. An executable that links it must use
        // the static C startup and VC runtime with the Universal CRT, which
        // Windows ships, dynamic: tauri-build sets this for ion-llm, these
        // lines for this package's tests, and ion-llm-daemon's build.rs for it.
        cc::Build::new()
            .cpp(true)
            .static_crt(true)
            .std("c++17")
            .flag("/EHsc")
            .include("native/draft-vocab/include")
            .file("native/draft-vocab/bridge.cpp")
            .compile("ion_draft_vocab");
        for arg in [
            "/NODEFAULTLIB:msvcrt.lib",
            "/NODEFAULTLIB:vcruntime.lib",
            "/NODEFAULTLIB:libucrt.lib",
            "/DEFAULTLIB:libcmt.lib",
            "/DEFAULTLIB:libvcruntime.lib",
            "/DEFAULTLIB:ucrt.lib",
        ] {
            println!("cargo:rustc-link-arg={arg}");
        }
    }
}
