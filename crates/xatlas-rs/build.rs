use std::env;

fn main() {
    let target = env::var("TARGET").unwrap_or_default();
    let mut build = cc::Build::new();
    build
        .cpp(true)
        .include("vendor")
        .file("vendor/xatlas.cpp")
        .file("vendor/xatlas_c_api.cpp")
        .flag_if_supported("-std=c++11")
        .flag_if_supported("-DNDEBUG")
        .opt_level(3)
        .warnings(false);

    if target.contains("android") {
        // Statically link LLVM libc++ so APK has no runtime libc++_shared.so dependency.
        build.cpp_link_stdlib("c++_static");
        build.flag_if_supported("-fPIC");
    } else if target.contains("darwin") || target.contains("ios") {
        build.cpp_link_stdlib("c++");
    } else if target.contains("linux") {
        build.cpp_link_stdlib("stdc++");
    }

    build.compile("xatlas");

    println!("cargo:rerun-if-changed=vendor/xatlas.cpp");
    println!("cargo:rerun-if-changed=vendor/xatlas.h");
    println!("cargo:rerun-if-changed=vendor/xatlas_c_api.cpp");
}
