use std::env;
use std::path::PathBuf;

fn main() {
    // libselinux runtime ships libselinux.so.1 without a dev symlink;
    // link against it via a local libselinux.so alias in OUT_DIR.
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let candidates = [
        "/usr/lib/x86_64-linux-gnu/libselinux.so.1",
        "/lib/x86_64-linux-gnu/libselinux.so.1",
        "/usr/lib64/libselinux.so.1",
        "/usr/lib/libselinux.so.1",
    ];
    let found = candidates.iter().find(|p| PathBuf::from(p).exists());
    let Some(src) = found else {
        panic!(
            "libselinux.so.1 not found — runcon requires the SELinux \
             userspace library (libselinux) at build time"
        );
    };
    let dst = out.join("libselinux.so");
    std::os::unix::fs::symlink(src, &dst).ok();
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=dylib=selinux");
    println!("cargo:rerun-if-changed=build.rs");
}
