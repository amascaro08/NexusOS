fn main() {
    println!("cargo:rerun-if-changed=native/bridge.c");
    println!("cargo:rerun-if-changed=native/bridge.h");
    println!("cargo:rerun-if-changed=../../vendor/moonlight-common-c");
    let target = std::env::var("CARGO_CFG_TARGET_OS").unwrap();
    if target != "linux" && target != "macos" {
        return;
    }
    let crypto = pkg_config::Config::new()
        .probe("openssl")
        .expect("PC streaming requires OpenSSL development headers and libcrypto");
    let source = "../../vendor/moonlight-common-c";
    let mut config = cmake::Config::new(source);
    config
        .define("BUILD_SHARED_LIBS", "OFF")
        .define("ENET_NO_INSTALL", "ON")
        .define("CMAKE_POSITION_INDEPENDENT_CODE", "ON")
        .build_target("moonlight-common-c");
    if let Some(include) = crypto.include_paths.first() {
        config.define("OPENSSL_INCLUDE_DIR", include);
    }
    let built = config.build();
    cc::Build::new()
        .file("native/bridge.c")
        .include(format!("{source}/src"))
        .flag_if_supported("-std=c11")
        .compile("nexus_pc_bridge");
    println!("cargo:rustc-link-search=native={}/build", built.display());
    println!(
        "cargo:rustc-link-search=native={}/build/enet",
        built.display()
    );
    println!("cargo:rustc-link-lib=static=moonlight-common-c");
    println!("cargo:rustc-link-lib=static=enet");
    println!("cargo:rustc-link-lib=pthread");
    // OpenSSL is dynamically provided by the supported system/runtime.
    for path in &crypto.link_paths {
        println!("cargo:rustc-link-search=native={}", path.display());
    }
    for lib in &crypto.libs {
        println!("cargo:rustc-link-lib={lib}");
    }
}
