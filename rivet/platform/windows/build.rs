//! Names this build of the row maker.
//!
//! A row made on a person's computer is trusted only by the Rivet build that made it. The name is
//! the package version and a hash of everything the made row depends on: this crate's sources and
//! the checked-in descriptions. The launcher and the runtime are built from the same sources, so
//! both carry the same name, and a Rivet built from other sources makes its rows again.

use std::path::{Path, PathBuf};
use std::{env, fs};

fn collect(folder: &Path, files: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(folder).expect("the sources of the row maker can be listed");
    for entry in entries {
        let path = entry.expect("a source entry can be read").path();
        if path.is_dir() {
            collect(&path, files);
        } else {
            files.push(path);
        }
    }
}

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("a manifest folder"));
    let mut files = Vec::new();
    collect(&manifest.join("src"), &mut files);
    files.push(manifest.join("rows").join("descriptions.json"));
    files.push(manifest.join("chrome-builds.json"));
    files.sort();
    // FNV-1a over each file's name and bytes. Line endings are left out, so a checkout that
    // converts them gives the same name.
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut mix = |byte: u8| {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for file in &files {
        println!("cargo:rerun-if-changed={}", file.display());
        let name = file
            .strip_prefix(&manifest)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/");
        name.bytes().for_each(&mut mix);
        mix(0);
        let bytes = fs::read(file).expect("a source of the row maker can be read");
        bytes
            .into_iter()
            .filter(|byte| *byte != b'\r')
            .for_each(&mut mix);
        mix(0);
    }
    println!(
        "cargo:rerun-if-changed={}",
        manifest.join("src").display()
    );
    println!("cargo:rerun-if-changed=build.rs");
    let version = env::var("CARGO_PKG_VERSION").expect("a package version");
    println!("cargo:rustc-env=RIVET_ROW_MAKER={version}-{hash:016x}");
}
