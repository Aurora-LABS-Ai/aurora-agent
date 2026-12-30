fn main() {
    stage_sidecar_binaries();
    pass_antigravity_client();
}

/// The client secret of Antigravity's own sign-in is not in the repository. A
/// build finds it in the environment (GitHub) or in `engine/private` (a PC);
/// without it that one sign-in says it is not in this build, and all else works.
fn pass_antigravity_client() {
    const NAME: &str = "ANTIGRAVITY_CLIENT_SECRET";
    let file = "private/antigravity-client-secret.txt";
    println!("cargo:rerun-if-env-changed={NAME}");
    println!("cargo:rerun-if-changed={file}");
    let secret = std::env::var(NAME)
        .ok()
        .filter(|found| !found.trim().is_empty())
        .or_else(|| std::fs::read_to_string(file).ok())
        .unwrap_or_default();
    println!("cargo:rustc-env=AURORA_{NAME}={}", secret.trim());
}

/// Copy the vendored helper executables from `engine/binaries/` into the
/// Cargo target directory, with the target-triple suffix stripped.
///
/// The installer takes them from there (`installer/package-windows.ps1`), so a
/// `cargo run` and an installed program find ripgrep in the same place: beside
/// the program (`crate::sidecar`).
fn stage_sidecar_binaries() {
    use std::path::{Path, PathBuf};

    let (Ok(manifest_dir), Ok(target_triple)) =
        (std::env::var("CARGO_MANIFEST_DIR"), std::env::var("TARGET"))
    else {
        return;
    };
    let vendor_dir = PathBuf::from(&manifest_dir).join("binaries");
    println!("cargo:rerun-if-changed={}", vendor_dir.display());

    if !vendor_dir.is_dir() {
        println!(
            "cargo:warning=Sidecar directory missing: {}. `grep` will fall back to a PATH ripgrep. \
             Populate it with rg-{}{} before shipping.",
            vendor_dir.display(),
            target_triple,
            std::env::consts::EXE_SUFFIX
        );
        return;
    }

    let Ok(out_dir) = std::env::var("OUT_DIR") else {
        return;
    };
    // The folder the programs are built into holds Cargo's `build` folder.
    // How deep `OUT_DIR` sits under it differs between Rust versions
    // (`build/<pkg>-<hash>/out`, newer `build/<pkg>/<hash>/out`), and the
    // target folder itself may also be called `build`, so take the nearest.
    let Some(target_dir) = PathBuf::from(out_dir)
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == "build"))
        .and_then(Path::parent)
        .map(Path::to_path_buf)
    else {
        return;
    };

    // Same three launch directories the ONNX staging covers: `cargo run`,
    // `cargo test` (exe lives in deps/), and `cargo run --example`.
    let stage_dirs = [
        target_dir.clone(),
        target_dir.join("deps"),
        target_dir.join("examples"),
    ];

    for (name, without_it) in [
        ("rg", "`grep` will fall back to a PATH ripgrep"),
        (
            "quantum-speech",
            "the Quantum Speech dictation model will not start; build it with `pnpm speech:build` (64-bit Windows only)",
        ),
    ] {
        let source = vendor_dir.join(format!(
            "{name}-{target_triple}{}",
            std::env::consts::EXE_SUFFIX
        ));
        if !source.is_file() {
            println!(
                "cargo:warning=Missing sidecar {}: {without_it}.",
                source.display()
            );
            continue;
        }

        for stage in &stage_dirs {
            if !stage.is_dir() && std::fs::create_dir_all(stage).is_err() {
                continue;
            }
            let dest = stage.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
            if files_are_identical(&source, &dest) {
                continue;
            }
            if let Err(err) = std::fs::copy(&source, &dest) {
                println!(
                    "cargo:warning=Failed to stage {} into {}: {}",
                    source.display(),
                    dest.display(),
                    err
                );
            }
        }
    }
}


/// Cheap "already staged?" check — size plus a not-older mtime, so a rebuild
/// does not re-copy the sidecar binaries every time.
fn files_are_identical(a: &std::path::Path, b: &std::path::Path) -> bool {
    let Ok(meta_a) = std::fs::metadata(a) else {
        return false;
    };
    let Ok(meta_b) = std::fs::metadata(b) else {
        return false;
    };
    if meta_a.len() != meta_b.len() {
        return false;
    }
    match (meta_a.modified(), meta_b.modified()) {
        (Ok(ma), Ok(mb)) => mb >= ma,
        _ => false,
    }
}
