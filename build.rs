// Embeds assets/icon.ico as the Windows executable icon (shown in Explorer, shortcuts and the taskbar)
// and provides assets/icon-256.rgba, which is compiled into the binary for the window icon and the
// in-app logo.
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/icon.rc");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // The resource compiler is only wired up for the GNU toolchain; an MSVC build would need rc.exe.
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let obj = out_dir.join("takadl-icon.o");

    // Prefer WINDRES, then windres on PATH, then the copy installed next to the project's binutils.
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = std::env::var_os("WINDRES") {
        candidates.push(PathBuf::from(p));
    }
    candidates.push(PathBuf::from("windres"));
    candidates.push(PathBuf::from(r"D:\APP\mingw-binutils\mingw64\bin\windres.exe"));

    // windres normally preprocesses the .rc with gcc, which a Rust GNU toolchain does not ship.
    // The resource file has no preprocessor directives, so a tiny batch shim just echoes it.
    let rc_input = std::env::current_dir()
        .map(|d| d.join("assets").join("icon.rc"))
        .unwrap_or_else(|_| PathBuf::from("assets").join("icon.rc"));
    let shim = out_dir.join("rc-preprocess.bat");
    let shim_body = format!("@echo off\r\ntype \"{}\"\r\n", rc_input.display());
    if std::fs::write(&shim, shim_body).is_err() {
        println!("cargo:warning=TaKaDL could not write the resource preprocessor shim; exe icon skipped");
        return;
    }

    let mut last_err = String::new();
    for tool in &candidates {
        let result = Command::new(tool)
            .args([
                "--preprocessor",
                shim.to_str().expect("OUT_DIR is valid UTF-8"),
                "--input",
                rc_input.to_str().expect("rc path is valid UTF-8"),
                "--output",
                obj.to_str().expect("OUT_DIR is valid UTF-8"),
                "--output-format",
                "coff",
                "--target",
                "pe-x86-64",
                "--include-dir",
                "assets",
            ])
            .output();
        match result {
            Ok(out) if out.status.success() => {
                println!("cargo:rustc-link-arg-bin=TaKaDL={}", obj.display());
                return;
            }
            Ok(out) => {
                last_err = format!(
                    "{} failed: {} {}",
                    tool.display(),
                    String::from_utf8_lossy(&out.stderr).trim(),
                    String::from_utf8_lossy(&out.stdout).trim()
                );
            }
            Err(e) => last_err = format!("{} could not run: {e}", tool.display()),
        }
    }
    // Do not break the build if no resource compiler is available; the app still gets its
    // runtime window icon and in-app logo from icon-256.rgba.
    println!("cargo:warning=TaKaDL executable icon was not embedded ({last_err})");
}
