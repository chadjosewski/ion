fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("TARGET").as_deref() == Ok("x86_64-pc-windows-msvc") {
        println!("cargo:rerun-if-changed=native/draft-vocab");
        cc::Build::new()
            .cpp(true)
            .std("c++17")
            .flag("/EHsc")
            .include("native/draft-vocab/include")
            .file("native/draft-vocab/bridge.cpp")
            .compile("herd_draft_vocab");
    }
}
