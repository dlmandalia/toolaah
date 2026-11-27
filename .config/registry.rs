// Generated module registries (U0.9, m8). Every `crates/*/build.rs` includes
// this file; `tests/e2e` and `toolaah-ai-adapter` use it as their build
// script. It writes the `mod` lines into OUT_DIR, so a unit adds its own file
// and never edits a shared `lib.rs` or `mod.rs`.

use std::fs;
use std::path::{Path, PathBuf};

/// How a subdirectory registry orders its modules.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Order {
    /// Byte-wise by file name.
    Name,
    /// By a leading `//! ORDER: nn` line, then by file name. Files without
    /// the header come after every file with one.
    Header,
}

/// Subdirectory registries: directory, order, registry macro. Each is
/// generated only when the directory has its own `mod.rs`.
const SUBDIRS: &[(&str, Order, Option<&str>)] = &[
    ("routes", Order::Name, None),
    ("wire", Order::Header, Some("for_each_wire")),
    ("workers", Order::Header, Some("for_each_worker")),
];

/// Keywords that are valid module names only as raw identifiers.
const KEYWORDS: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "do", "dyn",
    "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl", "in", "let",
    "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref", "return",
    "static", "struct", "trait", "true", "try", "type", "typeof", "unsafe", "unsized", "use",
    "virtual", "where", "while", "yield",
];

/// Names that cannot be module names, even as raw identifiers.
const RESERVED: &[&str] = &["crate", "self", "Self", "super", "_"];

/// One registered module: its name and the file that holds it.
#[derive(Debug, PartialEq, Eq)]
struct Module {
    name: String,
    path: PathBuf,
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let root = if manifest.join("src").is_dir() {
        manifest.join("src")
    } else {
        manifest.clone()
    };

    println!(
        "cargo:rerun-if-changed={}",
        script_path(&manifest).display()
    );
    println!("cargo:rerun-if-changed={}", root.display());
    let mods = discover_root(&root).unwrap_or_else(|e| panic!("{e}"));
    write(&out.join("mods.rs"), &render(&mods, None));

    for &(dir, order, registry_macro) in SUBDIRS {
        let sub = root.join(dir);
        if !sub.join("mod.rs").is_file() {
            continue;
        }
        println!("cargo:rerun-if-changed={}", sub.display());
        let mods = discover_files(&sub, order).unwrap_or_else(|e| panic!("{e}"));
        write(
            &out.join(format!("{dir}_mods.rs")),
            &render(&mods, registry_macro),
        );
    }
}

/// This script, found by walking up from the package directory.
fn script_path(manifest: &Path) -> PathBuf {
    manifest
        .ancestors()
        .map(|dir| dir.join(".config").join("registry.rs"))
        .find(|path| path.is_file())
        .expect(".config/registry.rs above the package directory")
}

fn write(path: &Path, text: &str) {
    fs::write(path, text).unwrap_or_else(|e| panic!("writing {}: {e}", path.display()));
}

/// Directory entries as (file name, path), sorted byte-wise by name.
fn entries(dir: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let read = fs::read_dir(dir).map_err(|e| format!("reading {}: {e}", dir.display()))?;
    let mut entries = Vec::new();
    for entry in read {
        let path = entry
            .map_err(|e| format!("reading {}: {e}", dir.display()))?
            .path();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{} is not a UTF-8 file name", path.display()))?
            .to_string();
        entries.push((name, path));
    }
    entries.sort();
    Ok(entries)
}

/// Crate-root modules: every `<name>/mod.rs` and every `<name>.rs` except
/// `lib.rs`, `main.rs` and `build.rs`, sorted by name. Directories without
/// a `mod.rs` (such as `bin/`) are skipped.
fn discover_root(root: &Path) -> Result<Vec<Module>, String> {
    let mut mods = Vec::new();
    for (name, path) in entries(root)? {
        if path.is_dir() {
            let mod_rs = path.join("mod.rs");
            if mod_rs.is_file() {
                mods.push(Module { name, path: mod_rs });
            }
        } else if let Some(stem) = name.strip_suffix(".rs")
            && !matches!(stem, "lib" | "main" | "build")
        {
            mods.push(Module {
                name: stem.to_string(),
                path,
            });
        }
    }
    mods.sort_by(|a, b| a.name.cmp(&b.name));
    for pair in mods.windows(2) {
        if pair[0].name == pair[1].name {
            return Err(format!(
                "module `{}` is defined twice: {} and {}; keep one",
                pair[0].name,
                pair[0].path.display(),
                pair[1].path.display()
            ));
        }
    }
    Ok(mods)
}

/// Subdirectory modules: every `*.rs` except `mod.rs`, in `order`.
fn discover_files(dir: &Path, order: Order) -> Result<Vec<Module>, String> {
    let mut keyed = Vec::new();
    for (name, path) in entries(dir)? {
        let Some(stem) = name.strip_suffix(".rs") else {
            continue;
        };
        if stem == "mod" || !path.is_file() {
            continue;
        }
        let key = match order {
            Order::Name => None,
            Order::Header => order_header(&path)?,
        };
        keyed.push((
            key.is_none(),
            key,
            Module {
                name: stem.to_string(),
                path,
            },
        ));
    }
    keyed.sort_by(|a, b| (a.0, a.1, &a.2.name).cmp(&(b.0, b.1, &b.2.name)));
    Ok(keyed.into_iter().map(|(_, _, module)| module).collect())
}

/// The `nn` of a first line `//! ORDER: nn`, if the file has one.
fn order_header(path: &Path) -> Result<Option<u32>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let first = text.lines().next().unwrap_or("").trim();
    match first.strip_prefix("//! ORDER:") {
        None => Ok(None),
        Some(n) => n.trim().parse().map(Some).map_err(|_| {
            format!(
                "{}: `{first}` is not `//! ORDER: <integer>`",
                path.display()
            )
        }),
    }
}

/// The module name as a Rust identifier, raw for keywords.
fn ident(name: &str) -> Result<String, String> {
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid || RESERVED.contains(&name) {
        return Err(format!("`{name}` cannot be a module name"));
    }
    Ok(if KEYWORDS.contains(&name) {
        format!("r#{name}")
    } else {
        name.to_string()
    })
}

/// The generated file: one `pub mod` per module with an absolute `#[path]`,
/// `MODULES` in registry order, and the registry macro if one is named.
fn render(mods: &[Module], registry_macro: Option<&str>) -> String {
    let idents: Vec<String> = mods
        .iter()
        .map(|m| ident(&m.name).unwrap_or_else(|e| panic!("{}: {e}", m.path.display())))
        .collect();
    let mut out = String::from("// @generated by .config/registry.rs. Do not edit.\n");
    for (m, id) in mods.iter().zip(&idents) {
        out += &format!(
            "#[path = {:?}]\npub mod {id};\n",
            m.path.display().to_string()
        );
    }
    let names: Vec<String> = mods.iter().map(|m| format!("{:?}", m.name)).collect();
    out += &format!(
        "/// Module names in registry order.\npub const MODULES: &[&str] = &[{}];\n",
        names.join(", ")
    );
    if let Some(name) = registry_macro {
        out += &format!(
            "/// Invokes `$m!(<module>)` once per module above, in registry order.\n\
             #[allow(unused_macros)]\nmacro_rules! {name} {{\n    ($m:ident) => {{\n"
        );
        for id in &idents {
            out += &format!("        $m!({id});\n");
        }
        out += &format!("    }};\n}}\n#[allow(unused_imports)]\npub(crate) use {name};\n");
    }
    out
}
