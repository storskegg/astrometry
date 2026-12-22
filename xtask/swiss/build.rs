//! Compiles the Swiss Ephemeris' C library from the source directory in `SWISS_SRC`, which
//! `cargo xtask fixtures` unpacks under `target/swisseph` from a pinned, hash-checked archive.
//! The Swiss Ephemeris is AGPL-3.0: none of its source is in this repository.

use std::path::PathBuf;

/// The library's own files (its Makefile's `SWEOBJ`); not swetest or the other programs.
const SOURCES: [&str; 9] = [
    "swedate.c",
    "swehouse.c",
    "swejpl.c",
    "swemmoon.c",
    "swemplan.c",
    "sweph.c",
    "swephlib.c",
    "swecl.c",
    "swehel.c",
];

fn main() {
    println!("cargo:rerun-if-env-changed=SWISS_SRC");
    let Some(src) = std::env::var_os("SWISS_SRC").map(PathBuf::from) else {
        eprintln!(
            "swiss-driver: SWISS_SRC is not set. It names the unpacked Swiss Ephemeris source; \
             run this through `cargo xtask fixtures`, which downloads and checks it."
        );
        std::process::exit(1);
    };
    for f in SOURCES {
        let path = src.join(f);
        if !path.is_file() {
            eprintln!(
                "swiss-driver: {} is not a file; SWISS_SRC should be the Swiss Ephemeris source \
                 directory",
                path.display()
            );
            std::process::exit(1);
        }
        println!("cargo:rerun-if-changed={}", path.display());
    }
    cc::Build::new()
        .files(SOURCES.map(|f| src.join(f)))
        .include(&src)
        .warnings(false)
        .compile("swe");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "linux") {
        println!("cargo:rustc-link-lib=m");
        println!("cargo:rustc-link-lib=dl");
    }
}
