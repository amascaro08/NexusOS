//! NexusOS targets Linux. With `static-ffmpeg`, the statically linked FFmpeg's VA-API
//! hwaccel needs the host's libva / libva-drm / libdrm (always dynamic: they load the
//! host GPU's VA driver, which must never be bundled).
fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_STATIC_FFMPEG");
    if std::env::var_os("CARGO_FEATURE_STATIC_FFMPEG").is_some() {
        for lib in ["va", "va-drm", "drm"] {
            println!("cargo:rustc-link-lib=dylib={lib}");
        }
    }
}
