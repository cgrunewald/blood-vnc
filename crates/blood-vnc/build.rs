//! Compiles the Blood core to a static library. Needs Blood 0.0.25: `blood` on the PATH, in ~/.blood/bin, or
//! named by BLOOD_BIN. Or BV_LIB_DIR names the folder of a libbv.a that is compiled already. BLOOD_CPU chooses the CPU as usual (x86-64-v3 unless set).
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=BV_LIB_DIR");
    if let Some(dir) = std::env::var_os("BV_LIB_DIR") {
        println!("cargo:rerun-if-changed={}/libbv.a", dir.display());
        println!("cargo:rustc-link-search=native={}", dir.display());
        println!("cargo:rustc-link-lib=static=bv");
        return;
    }
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    println!("cargo:rerun-if-changed={}", source.display());
    println!("cargo:rerun-if-env-changed=BLOOD_BIN");
    println!("cargo:rerun-if-env-changed=BLOOD_CPU");

    // Blood keeps its database beside the sources, so it works on a copy.
    let work = out.join("bv");
    let core = work.join("core");
    let _ = std::fs::remove_dir_all(&core);
    std::fs::create_dir_all(&core).unwrap();
    std::fs::write(work.join("workspace.blood"), "Workspace {\n    members: [\"core\"]\n    toolchain: \"0.0.25\"\n}\n").unwrap();
    for file in std::fs::read_dir(&source).unwrap().flatten() {
        let name = file.file_name().into_string().unwrap();
        if name.ends_with(".blood") && !name.ends_with("_tests.blood") {
            std::fs::copy(file.path(), core.join(name)).unwrap();
        }
    }

    let blood = std::env::var_os("BLOOD_BIN").map(PathBuf::from).unwrap_or_else(|| {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".blood/bin/blood");
        if home.exists() { home } else { "blood".into() }
    });
    // A runtime prefix of its own lets a program link other Blood libraries as well.
    let run = Command::new(&blood)
        .current_dir(&core)
        .args(["build", "bv.root", "--release", "--opt", "3", "--emit", "staticlib", "--rt-prefix", "bvrt", "-o"])
        .arg(out.join("libbv.a"))
        .output();
    match run {
        Err(e) => panic!("could not run {}: {e}. Install Blood 0.0.25, or set BLOOD_BIN to it.", blood.display()),
        Ok(o) if !o.status.success() => panic!(
            "the Blood core did not compile:\n{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
        Ok(_) => {}
    }
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=bv");
}
