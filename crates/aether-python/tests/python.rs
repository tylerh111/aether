//! Runs the Python test suite (`tests/python/`) against the extension
//! module this crate just built, so `cargo test -p aether-python` covers
//! the bindings end to end.
//!
//! The test stages an importable `aether` package in a temporary
//! directory, with the pure-Python files from `python/aether/` and the
//! freshly built library renamed to `_aether.so` / `.pyd`, the same layout
//! maturin produces. Set `PYO3_PYTHON` (or `PYTHON`) to choose the
//! interpreter; it must be the one the extension was built for.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Builds the extension module. `cargo test` doesn't rebuild a cdylib
/// for an integration test, so without this the suite could run against
/// a stale library.
fn build_library(profile_dir: &Path) {
    let cargo = option_env!("CARGO").unwrap_or("cargo");
    let mut command = Command::new(cargo);
    command.args(["build", "-p", "aether-python"]);
    if profile_dir.file_name().is_some_and(|p| p == "release") {
        command.arg("--release");
    }
    let status = command.status().expect("failed to run cargo build");
    assert!(status.success(), "cargo build -p aether-python failed");
}

fn built_library() -> PathBuf {
    // The test binary lives in target/<profile>/deps/; the cdylib is in
    // target/<profile>/.
    let profile_dir = std::env::current_exe()
        .unwrap()
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf();
    build_library(&profile_dir);
    let name = if cfg!(windows) {
        "_aether.dll"
    } else if cfg!(target_os = "macos") {
        "lib_aether.dylib"
    } else {
        "lib_aether.so"
    };
    let lib = profile_dir.join(name);
    assert!(
        lib.exists(),
        "{} wasn't built; run `cargo build -p aether-python` first",
        lib.display()
    );
    lib
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            std::fs::copy(&path, to.join(path.file_name().unwrap())).unwrap();
        }
    }
}

#[test]
fn python_test_suite() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let stage = std::env::temp_dir().join(format!("aether-python-test-{}", std::process::id()));
    let package = stage.join("aether");
    copy_dir(&crate_dir.join("python/aether"), &package);
    let module = if cfg!(windows) {
        "_aether.pyd"
    } else {
        "_aether.so"
    };
    std::fs::copy(built_library(), package.join(module)).unwrap();

    let python = std::env::var("PYO3_PYTHON")
        .or_else(|_| std::env::var("PYTHON"))
        .unwrap_or_else(|_| "python3".into());
    let status = Command::new(&python)
        .args(["-m", "unittest", "discover", "-v", "-s"])
        .arg(crate_dir.join("tests/python"))
        .arg("-t")
        .arg(crate_dir.join("tests/python"))
        .env("PYTHONPATH", &stage)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .status()
        .unwrap_or_else(|e| panic!("couldn't run {python}: {e}"));
    std::fs::remove_dir_all(&stage).ok();
    assert!(status.success(), "the Python test suite failed");
}
