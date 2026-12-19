//! Compiles the C programs in `tests/c/` and `examples/` against the
//! library this crate just built and runs them, and checks that
//! `include/aether.h` and the exported functions agree.
//!
//! Needs a C compiler: `$CC`, or `cc`. A C++ compiler (`$CXX`, or `c++`) is
//! used too, if there is one, to check the header compiles as C++.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// target/<profile>/, where the cdylib is built. The first call builds
/// it: `cargo test` doesn't rebuild a cdylib for an integration test, so
/// without this the C programs could link against a stale library.
fn lib_dir() -> PathBuf {
    static BUILT: std::sync::Once = std::sync::Once::new();
    let dir = std::env::current_exe()
        .unwrap()
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf();
    BUILT.call_once(|| {
        let mut command = Command::new(option_env!("CARGO").unwrap_or("cargo"));
        command.args(["build", "-p", "aether-c"]);
        if dir.file_name().is_some_and(|p| p == "release") {
            command.arg("--release");
        }
        let status = command.status().expect("failed to run cargo build");
        assert!(status.success(), "cargo build -p aether-c failed");
    });
    dir
}

fn out_dir() -> PathBuf {
    let dir = lib_dir().join("aether-c-tests");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn compiler(var: &str, default: &str) -> String {
    std::env::var(var).unwrap_or_else(|_| default.to_string())
}

/// Compiles `source` into an executable linked to libaether_c.
fn build(source: &Path, extra: &[&str]) -> PathBuf {
    let exe = out_dir().join(source.file_stem().unwrap());
    let lib = lib_dir();
    let output = Command::new(compiler("CC", "cc"))
        .arg(source)
        .arg("-I")
        .arg(crate_dir().join("include"))
        .args(["-std=c99", "-Wall", "-Wextra", "-Werror"])
        .args(extra)
        .arg("-L")
        .arg(&lib)
        .arg("-laether_c")
        .arg(format!("-Wl,-rpath,{}", lib.display()))
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("couldn't run the C compiler (set CC)");
    assert!(
        output.status.success(),
        "compiling {} failed:\n{}",
        source.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    exe
}

fn run(exe: &Path, args: &[&Path]) -> String {
    let output = Command::new(exe).args(args).output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{} failed:\n{stdout}\n{}",
        exe.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    stdout
}

#[test]
fn c_test_program_passes() {
    let exe = build(&crate_dir().join("tests/c/test_api.c"), &[]);
    let specs = crate_dir().join("../aether/examples/specs");
    let out = run(&exe, &[&specs]);
    assert!(out.contains("all C API checks passed"), "{out}");
}

#[test]
fn c_example_runs() {
    let exe = build(&crate_dir().join("examples/pipeline.c"), &[]);
    let out = run(&exe, &[]);
    assert!(out.contains("clip: 14 clipped"), "{out}");
    assert!(out.contains("capture: 20 items"), "{out}");
}

#[test]
fn header_compiles_as_cpp() {
    let cxx = compiler("CXX", "c++");
    let source = out_dir().join("header_check.cpp");
    std::fs::write(
        &source,
        "#include \"aether.h\"\nint main() { return aether_version() ? 0 : 1; }\n",
    )
    .unwrap();
    let Ok(output) = Command::new(&cxx)
        .arg(&source)
        .arg("-I")
        .arg(crate_dir().join("include"))
        .args(["-Wall", "-Wextra", "-Werror", "-fsyntax-only"])
        .output()
    else {
        eprintln!("no C++ compiler ({cxx}); skipping");
        return;
    };
    assert!(
        output.status.success(),
        "aether.h doesn't compile as C++:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Every `aether_*` function name followed by `(` in `text`.
fn function_names(text: &str, prefix: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (i, _) in text.match_indices(prefix) {
        let rest = &text[i..];
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if rest[end..].starts_with('(') {
            names.insert(rest[..end].to_string());
        }
    }
    names
}

#[test]
fn header_matches_exported_functions() {
    let header = std::fs::read_to_string(crate_dir().join("include/aether.h")).unwrap();
    let declared = function_names(&header, "aether_");

    let mut exported = BTreeSet::new();
    for entry in std::fs::read_dir(crate_dir().join("src")).unwrap() {
        let source = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        // Exported functions are `extern "C" fn aether_...(`; the macro in
        // ports.rs names them as `aether_ports_...` arguments.
        for (i, _) in source.match_indices("extern \"C\" fn ") {
            exported.extend(function_names(
                &source[i..i + 80.min(source.len() - i)],
                "aether_",
            ));
        }
        // edit.rs's `edit_link!` and `handle_link!` take the name first.
        for (i, _) in source.match_indices("_link!(aether_") {
            let rest = &source[i + "_link!(".len()..];
            exported.insert(rest[..rest.find(',').unwrap()].to_string());
        }
        for (i, _) in source.match_indices("scalar_fns!(") {
            let line = &source[i..source[i..].find(')').map_or(source.len(), |e| i + e)];
            for name in line
                .split(',')
                .map(str::trim)
                .filter(|s| s.starts_with("aether_"))
            {
                exported.insert(name.to_string());
            }
        }
    }
    let missing: Vec<_> = declared.difference(&exported).collect();
    let undeclared: Vec<_> = exported.difference(&declared).collect();
    assert!(
        missing.is_empty() && undeclared.is_empty(),
        "aether.h and the Rust exports differ.\n  declared but not exported: {missing:?}\n  exported but not declared: {undeclared:?}"
    );

    // And the test program calls every one of them.
    let test = std::fs::read_to_string(crate_dir().join("tests/c/test_api.c")).unwrap();
    let called = function_names(&test, "aether_");
    let untested: Vec<_> = declared.difference(&called).collect();
    assert!(
        untested.is_empty(),
        "tests/c/test_api.c never calls {untested:?}"
    );
}
