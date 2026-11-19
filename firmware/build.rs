//! This build script copies the `memory.x` file from the crate root into
//! a directory where the linker can always find it at build time.
//! For many projects this is optional, as the linker always searches the
//! project root directory -- wherever `Cargo.toml` is. However, if you
//! are using a workspace or have a more complicated build setup, this
//! build script becomes required. Additionally, by requesting that
//! Cargo re-run the build script whenever `memory.x` is changed,
//! updating `memory.x` ensures a rebuild of the application with the
//! new memory settings.
//! Also generates the firmware's identity: the commit hash of the source tree.

use std::env;
use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    // Put `memory.x` in our output directory and ensure it's
    // on the linker search path.
    let out = &PathBuf::from(env::var_os("OUT_DIR").unwrap());
    File::create(out.join("memory.x"))
        .unwrap()
        .write_all(include_bytes!("memory.x"))
        .unwrap();
    println!("cargo:rustc-link-search={}", out.display());

    // By default, Cargo will re-run a build script whenever
    // any file in the project changes. By specifying `memory.x`
    // here, we ensure the build script is only re-run when
    // `memory.x` is changed.
    println!("cargo:rerun-if-changed=memory.x");

    println!("cargo:rustc-link-arg-bins=--nmagic");
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    println!("cargo:rustc-link-arg-bins=-Tdefmt.x");
    // You must tell cargo to link interrupt groups if the rt feature is enabled.
    println!("cargo:rustc-link-arg-bins=-Tinterrupt_group.x");

    // The commit hash as a 160-bit little-endian value: least significant
    // byte first, so the digest goes in reversed.
    // Rebuild when HEAD, refs, or packed refs change.
    if let Some(git) = Command::new("git").args(["rev-parse", "--git-dir"]).output().ok() {
        if git.status.success() {
            if let Ok(dir) = std::str::from_utf8(&git.stdout) {
                let dir = PathBuf::from(dir.trim());
                for p in ["HEAD", "packed-refs", "refs/heads", "refs/tags"] {
                    let p = dir.join(p);
                    if p.exists() {
                        println!("cargo:rerun-if-changed={}", p.display());
                    }
                }
            }
        }
    }
    let mut commit = [0u8; 20];
    if let Some(git) = Command::new("git").args(["rev-parse", "HEAD"]).output().ok() {
        if git.status.success() {
            if let Ok(hex) = std::str::from_utf8(&git.stdout) {
                let hex = hex.trim();
                if hex.len() == 40 {
                    for (i, byte) in commit.iter_mut().enumerate() {
                        let j = 19 - i;
                        *byte = u8::from_str_radix(&hex[2 * j..2 * j + 2], 16).unwrap_or(0);
                    }
                }
            }
        }
    }
    File::create(out.join("fw_commit.rs"))
        .unwrap()
        .write_all(format!("pub const FW_COMMIT: [u8; 20] = {commit:?};\n").as_bytes())
        .unwrap();
}
