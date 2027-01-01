//! Tells the program what has built it: the results depend on the compiler
use std::process::Command;

fn main() {
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let version = Command::new(rustc).arg("--version").output().ok().and_then(|o| String::from_utf8(o.stdout).ok());
    println!("cargo:rustc-env=PT_BENCH_RUSTC={}", version.as_deref().map_or("rustc", str::trim));
    println!("cargo:rustc-env=PT_BENCH_TARGET={}", std::env::var("TARGET").unwrap_or_default());
    println!("cargo:rerun-if-changed=build.rs");
}
