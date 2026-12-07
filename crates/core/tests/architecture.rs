//! Checks the module layers in `rosamta-core` and who may implement the
//! lock capability traits (SDS §2.1, DD-2).
#![expect(
    clippy::disallowed_methods,
    reason = "the architecture test reads Rust source files"
)]

use std::fs;
use std::path::{Path, PathBuf};

use syn::visit::Visit;
use syn::{ItemImpl, ItemUse, UseTree};

/// Each module, its layer, and the modules in the same layer it may use.
/// A module may always use modules in lower layers.
const MODULES: &[(&str, u8, &[&str])] = &[
    ("diag", 0, &["name", "path"]),
    ("name", 0, &[]),
    ("host", 0, &[]),
    ("path", 0, &["host"]),
    ("ports", 0, &["diag", "path"]),
    ("layout", 0, &["diag", "host", "path"]),
    ("config", 1, &[]),
    ("docedit", 1, &[]),
    ("resolve", 1, &["config"]),
    ("template", 1, &["config"]),
    ("state", 1, &[]),
    ("plan", 2, &[]),
    ("preflight", 2, &["plan"]),
    ("journal", 2, &[]),
    ("recovery", 2, &["journal"]),
    ("exec", 2, &["plan", "recovery"]),
    ("apply", 3, &[]),
    ("manage", 3, &[]),
    ("query", 3, &[]),
    ("init", 3, &["apply"]),
];

/// Traits that only `rosamta-platform` and `rosamta-testkit` may implement.
const RESTRICTED_TRAITS: &[&str] = &["FsLockAcquire", "FsIdentity"];
const TRAIT_IMPLEMENTERS: &[&str] = &["platform", "testkit"];

#[test]
fn core_modules_follow_the_layer_map() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let library = parse(&source.join("lib.rs"));
    let mut actual: Vec<_> = library
        .items
        .iter()
        .filter_map(|item| match item {
            syn::Item::Mod(module) => Some(module.ident.to_string()),
            _ => None,
        })
        .collect();
    actual.sort();
    let mut expected: Vec<_> = MODULES.iter().map(|&(name, ..)| name.to_owned()).collect();
    expected.sort();
    assert_eq!(actual, expected, "add new modules to the layer map");

    for &(module, layer, same_layer) in MODULES {
        let allowed = MODULES
            .iter()
            .filter(|&&(other, other_layer, _)| {
                other_layer < layer || (other_layer == layer && same_layer.contains(&other))
            })
            .map(|&(other, ..)| other)
            .collect();
        let mut check = DependencyCheck { module, allowed };
        for file in module_files(&source, module) {
            check.visit_file(&parse(&file));
        }
    }
}

#[test]
fn only_platform_and_testkit_impl_lock_acquire() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates directory")
        .to_owned();
    let mut found = Vec::new();
    for entry in fs::read_dir(&crates).unwrap() {
        let crate_dir = entry.unwrap().path();
        let name = crate_dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        for sub in ["src", "tests"] {
            let mut files = Vec::new();
            rust_files(&crate_dir.join(sub), &mut files);
            for file in files {
                let mut finder = ImplFinder::default();
                finder.visit_file(&parse(&file));
                for trait_name in finder.traits {
                    assert!(
                        TRAIT_IMPLEMENTERS.contains(&name.as_str()),
                        "{} implements {trait_name}; only {TRAIT_IMPLEMENTERS:?} may",
                        file.display()
                    );
                    found.push(name.clone());
                }
            }
        }
    }
    assert!(
        found.iter().any(|name| name == "testkit"),
        "expected the testkit doubles to implement {RESTRICTED_TRAITS:?}"
    );
}

fn parse(path: &Path) -> syn::File {
    let text =
        fs::read_to_string(path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    syn::parse_file(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The files of a top-level module: `name.rs` and everything under `name/`.
fn module_files(source: &Path, module: &str) -> Vec<PathBuf> {
    let dir = source.join(module);
    let mut files = Vec::new();
    let file = dir.with_extension("rs");
    if file.is_file() {
        files.push(file);
    }
    rust_files(&dir, &mut files);
    assert!(!files.is_empty(), "no source files for module {module}");
    files
}

fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    if !dir.is_dir() {
        return;
    }
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
}

struct DependencyCheck<'a> {
    module: &'a str,
    allowed: Vec<&'a str>,
}

impl DependencyCheck<'_> {
    fn require_dependency(&self, name: &str) {
        assert!(
            name == self.module || self.allowed.contains(&name),
            "{} cannot depend on {name} (SDS §2.1)",
            self.module
        );
    }

    fn check_import(&self, tree: &UseTree, parent: Option<&str>) {
        let segment = match tree {
            UseTree::Group(group) => {
                for item in &group.items {
                    self.check_import(item, parent);
                }
                return;
            }
            UseTree::Path(path) => path.ident.to_string(),
            UseTree::Name(name) => name.ident.to_string(),
            UseTree::Rename(rename) => rename.ident.to_string(),
            UseTree::Glob(_) => "*".to_owned(),
        };
        if parent == Some("crate") {
            self.require_dependency(&segment);
        }
        assert!(
            parent != Some("super") || segment != "super",
            "{} uses super::super",
            self.module
        );
        if let UseTree::Path(path) = tree {
            self.check_import(&path.tree, Some(&segment));
        }
    }
}

impl<'ast> Visit<'ast> for DependencyCheck<'_> {
    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        self.check_import(&item.tree, None);
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        let mut segments = path.segments.iter();
        if let (Some(first), Some(second)) = (segments.next(), segments.next()) {
            if first.ident == "crate" {
                self.require_dependency(&second.ident.to_string());
            }
            assert!(
                first.ident != "super" || second.ident != "super",
                "{} uses super::super",
                self.module
            );
        }
        syn::visit::visit_path(self, path);
    }
}

/// Collects the restricted traits implemented in one file, including
/// implementations nested inside functions.
#[derive(Default)]
struct ImplFinder {
    traits: Vec<String>,
}

impl<'ast> Visit<'ast> for ImplFinder {
    fn visit_item_impl(&mut self, item: &'ast ItemImpl) {
        if let Some((path, _)) = &item.trait_
            && let Some(last) = path.segments.last()
            && RESTRICTED_TRAITS.contains(&last.ident.to_string().as_str())
        {
            self.traits.push(last.ident.to_string());
        }
        syn::visit::visit_item_impl(self, item);
    }
}
