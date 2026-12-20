//! Keeps the guides in `docs/` in step with the code:
//!
//! - `docs/aether/blocks.md` is generated from [`aether::catalog`], and
//!   this test fails if the checked-in copy differs. Regenerate it with
//!   `AETHER_BLESS=1 cargo test --test docs`.
//! - Every complete spec example (a `json`, `toml`, or `xml` code block
//!   with a `version` field) in the docs and the README must parse, and,
//!   unless it uses a block that opens files or sockets, build and run.
//!
//! The Rust snippets in `docs/aether/` are compiled and run as doctests
//! (see the bottom of `src/lib.rs`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use aether::catalog::{self, BlockDescriptor, Category, PortDescriptor};
use aether::spec::{self, ScopeSpec, SpecFormat};
use aether::variable::DataType;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// " on `channel`" for a port off its flow's default channel.
fn on(p: &PortDescriptor) -> String {
    p.channel()
        .map(|c| format!(" on `{c}`"))
        .unwrap_or_default()
}

fn ports(ports: &[PortDescriptor]) -> String {
    ports
        .iter()
        .map(|p| match p.label() {
            Some(label) => format!("`{label}: {}`{}", p.short_type_name(), on(p)),
            None => format!("`{}`{}", p.short_type_name(), on(p)),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn escape(text: &str) -> String {
    text.replace('|', "\\|")
}

fn describe(out: &mut String, d: &BlockDescriptor) {
    writeln!(out, "### `{}`\n\n{}\n", d.kind(), d.summary()).unwrap();
    if d.params().is_empty() {
        writeln!(out, "No params.\n").unwrap();
    } else {
        writeln!(
            out,
            "| Param | Type | Required | Default | Live | Description |"
        )
        .unwrap();
        writeln!(
            out,
            "|-------|------|----------|---------|------|-------------|"
        )
        .unwrap();
        for p in d.params() {
            let (required, default) = if p.is_required() {
                ("yes", format!("(suggested `{}`)", p.default()))
            } else {
                ("no", format!("`{}`", p.default()))
            };
            writeln!(
                out,
                "| `{}` | {} | {required} | {} | {} | {} |",
                p.name(),
                match p.constraint_text() {
                    c if c.is_empty() => p.data_type().name().to_string(),
                    c => format!("{} ({c})", p.data_type().name()),
                },
                escape(&default),
                if p.is_live() { "yes" } else { "" },
                escape(p.doc())
            )
            .unwrap();
        }
        writeln!(out).unwrap();
    }
    let rows = [
        ("Inputs", d.inputs()),
        ("Outputs", d.outputs()),
        ("Listeners", d.listeners()),
        ("Emitters", d.emitters()),
    ];
    for (label, list) in rows {
        if !list.is_empty() {
            writeln!(out, "- {label}: {}", ports(list)).unwrap();
        }
    }
    if d.is_opens_resources() {
        writeln!(
            out,
            "- Opens a file or socket when the flowgraph is built, so a load fails if the resource is unavailable."
        )
        .unwrap();
    }
    writeln!(out).unwrap();
}

/// The text of `docs/aether/blocks.md`.
fn block_reference() -> String {
    let mut out = String::new();
    out.push_str(
        "# Block reference\n\n\
         <!-- Generated from aether::catalog by crates/aether/tests/docs.rs. Do not edit by hand:\n     \
         run `AETHER_BLESS=1 cargo test --test docs` to regenerate. -->\n\n\
         Every block kind a spec file can use, with its params and ports. This page\n\
         is generated from the block catalog (`aether::catalog`), so it always\n\
         matches the code. The same information is available as JSON from\n\
         `aether::catalog::to_json()` or `cargo run -p aether-studio -- --catalog`.\n\n\
         Param values may be written as strings or plain numbers and booleans, and\n\
         lists as arrays or comma-separated text. Any param can also be a\n\
         `$variable` reference whose type matches the param's (a `usize` param also\n\
         takes an `i32` variable, a `path` a `string`, and an `f32_list` an\n\
         `i32_list`). Limits shown with a type, such as `usize (≥ 1)`, are checked\n\
         wherever a value arrives. See [Spec files](spec-format.md) for the file\n\
         format.\n\n\
         A param marked **Live** can also change while the flowgraph runs, set\n\
         directly or through a live variable. See\n\
         [Changing a running flowgraph](live-control.md).\n\n",
    );

    out.push_str("| Kind | Category | Summary |\n|------|----------|---------|\n");
    for category in Category::ALL {
        for d in catalog::blocks()
            .iter()
            .filter(|d| d.category() == category)
        {
            writeln!(
                out,
                "| [`{}`](#{}) | {} | {} |",
                d.kind(),
                d.kind(),
                category.label().trim_end_matches('s').to_lowercase(),
                escape(d.summary())
            )
            .unwrap();
        }
    }
    out.push('\n');

    for category in Category::ALL {
        writeln!(out, "## {}\n", category.label()).unwrap();
        for d in catalog::blocks()
            .iter()
            .filter(|d| d.category() == category)
        {
            describe(&mut out, d);
        }
    }

    out.push_str(
        "## Scope structure\n\n\
         These kinds are part of the spec language rather than real blocks. See\n\
         [Scopes](spec-format.md#scopes).\n\n\
         | Kind | Summary |\n|------|---------|\n",
    );
    for s in catalog::STRUCTURAL_KINDS {
        writeln!(out, "| `{}` | {} |", s.kind, escape(s.summary)).unwrap();
    }
    out.push_str("\n## Variable types\n\n");
    let types: Vec<_> = DataType::ALL
        .iter()
        .map(|t| format!("`{}`", t.name()))
        .collect();
    writeln!(out, "{}", types.join(", ")).unwrap();
    out
}

#[test]
fn block_reference_is_current() {
    let path = repo_root().join("docs/aether/blocks.md");
    let expected = block_reference();
    if std::env::var_os("AETHER_BLESS").is_some() {
        std::fs::write(&path, &expected).unwrap();
        return;
    }
    let actual = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        actual == expected,
        "docs/aether/blocks.md doesn't match the block catalog. Regenerate it with:\n  \
         AETHER_BLESS=1 cargo test --test docs"
    );
}

/// The `(language, body)` of every fenced code block in `markdown`.
fn code_blocks(markdown: &str) -> Vec<(String, String)> {
    let mut blocks = Vec::new();
    let mut current: Option<(String, String)> = None;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if let Some(info) = trimmed.strip_prefix("```") {
            match current.take() {
                Some(block) => blocks.push(block),
                None => {
                    let lang = info.split_whitespace().next().unwrap_or("").to_string();
                    current = Some((lang, String::new()));
                }
            }
        } else if let Some((_, body)) = &mut current {
            body.push_str(line);
            body.push('\n');
        }
    }
    blocks
}

fn opens_resources(scope: &ScopeSpec) -> bool {
    scope
        .blocks
        .iter()
        .any(|b| catalog::find(&b.kind).is_some_and(BlockDescriptor::is_opens_resources))
        || scope.scopes.iter().any(opens_resources)
}

fn markdown_files() -> Vec<PathBuf> {
    let root = repo_root();
    let mut files = vec![root.join("README.md")];
    let mut dirs = vec![root.join("docs")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "md") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

#[test]
fn spec_examples_in_docs_load() {
    let mut checked = 0;
    for file in markdown_files() {
        let text = std::fs::read_to_string(&file).unwrap();
        for (i, (lang, body)) in code_blocks(&text).into_iter().enumerate() {
            let format = match lang.as_str() {
                "json" => SpecFormat::Json,
                "toml" => SpecFormat::Toml,
                "xml" => SpecFormat::Xml,
                _ => continue,
            };
            // Fragments (a lone `variables` list, say) aren't whole specs.
            if !(body.contains("version") && body.contains("scope")) {
                continue;
            }
            let at = format!("{} (code block {})", file.display(), i + 1);
            let parsed = spec::parse(&body, format)
                .unwrap_or_else(|e| panic!("{at}: spec example doesn't parse: {e}"));
            checked += 1;
            if opens_resources(&parsed.scope) {
                continue;
            }
            let mut loaded = spec::build(parsed)
                .unwrap_or_else(|e| panic!("{at}: spec example doesn't build: {e}"));
            loaded.run();
        }
    }
    assert!(checked > 0, "found no spec examples in the docs");
}
