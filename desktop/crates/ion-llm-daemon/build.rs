fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // ion-llm-core's draft-vocab bridge links the C++ standard library
    // statically on Windows; link the daemon with the static C startup and VC
    // runtime and the dynamic Universal CRT to match (see ion-llm-core's build.rs).
    if std::env::var("TARGET").as_deref() == Ok("x86_64-pc-windows-msvc") {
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
