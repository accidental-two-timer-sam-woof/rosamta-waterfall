//! Checks the module rules of `rosamta-core` (SDS §3.2, §11.3):
//!
//! - each module uses only the modules in its "may depend on" column;
//! - read-only modules never name the write or lock capabilities;
//! - `init` reaches apply only through `ApplyUseCase`;
//! - restricted methods and constructors have fixed callers;
//! - only `rosamta-platform` and `rosamta-testkit` implement the lock
//!   capability traits.
#![expect(
    clippy::disallowed_methods,
    reason = "the architecture test reads Rust source files"
)]

use std::fs;
use std::path::{Path, PathBuf};

use syn::punctuated::Punctuated;
use syn::visit::Visit;
use syn::{Attribute, Expr, ExprLit, ItemImpl, ItemUse, Lit, Meta, Token, UseTree};

/// Each module, its layer, and every module it may depend on (§3.2).
/// Layer 1 and up may use all of layer 0.
const MODULES: &[(&str, u8, &[&str])] = &[
    ("diag", 0, &["name", "path"]),
    ("name", 0, &[]),
    ("host", 0, &[]),
    ("path", 0, &["host"]),
    ("ports", 0, &["diag", "path"]),
    ("layout", 0, &["diag", "host", "path"]),
    (
        "config",
        1,
        &["diag", "name", "host", "path", "ports", "layout"],
    ),
    ("docedit", 1, &["diag"]),
    (
        "resolve",
        1,
        &["diag", "name", "host", "path", "ports", "layout", "config"],
    ),
    (
        "template",
        1,
        &["diag", "name", "host", "path", "ports", "layout", "config"],
    ),
    (
        "state",
        1,
        &["diag", "name", "host", "path", "ports", "layout"],
    ),
    (
        "plan",
        2,
        &[
            "diag", "name", "host", "path", "ports", "layout", "config", "resolve", "template",
            "state",
        ],
    ),
    (
        "preflight",
        2,
        &[
            "diag", "name", "host", "path", "ports", "layout", "config", "resolve", "template",
            "state", "plan",
        ],
    ),
    (
        "journal",
        2,
        &["diag", "name", "host", "path", "ports", "layout"],
    ),
    (
        "recovery",
        2,
        &[
            "diag", "name", "host", "path", "ports", "layout", "state", "journal",
        ],
    ),
    (
        "exec",
        2,
        &[
            "diag", "name", "host", "path", "ports", "layout", "state", "plan", "recovery",
        ],
    ),
    (
        "apply",
        3,
        &[
            "diag",
            "name",
            "host",
            "path",
            "ports",
            "layout",
            "config",
            "resolve",
            "template",
            "state",
            "plan",
            "preflight",
            "journal",
            "recovery",
            "exec",
        ],
    ),
    (
        "manage",
        3,
        &[
            "diag", "name", "host", "path", "ports", "layout", "config", "docedit", "state",
            "journal",
        ],
    ),
    (
        "query",
        3,
        &[
            "diag", "name", "host", "path", "ports", "layout", "config", "resolve", "template",
        ],
    ),
    (
        "init",
        3,
        &[
            "diag", "name", "host", "path", "ports", "layout", "config", "docedit", "journal",
            "apply",
        ],
    ),
];

/// Dependencies inside one layer that §3.2 allows.
const SAME_LAYER: &[(&str, &str)] = &[
    ("diag", "name"),
    ("diag", "path"),
    ("path", "host"),
    ("ports", "diag"),
    ("ports", "path"),
    ("layout", "diag"),
    ("layout", "host"),
    ("layout", "path"),
    ("resolve", "config"),
    ("template", "config"),
    ("preflight", "plan"),
    ("recovery", "journal"),
    ("exec", "plan"),
    ("exec", "recovery"),
    ("init", "apply"),
];

/// Modules that must not obtain write or lock capabilities (§3.2).
const READ_ONLY: &[&str] = &["config", "template", "plan", "preflight", "query"];
const WRITE_CAPABILITIES: &[&str] = &["FsMutate", "FsLockAcquire"];

/// What `init` may take from `apply` (§4.16).
const INIT_FROM_APPLY: &[&str] = &[
    "ApplyUseCase",
    "ApplyRequest",
    "ApplyReport",
    "ApplyOutcome",
];

/// Methods and the modules that may call them. `ports` defines them and
/// forwards them through `BoundFs` and `WriteLock`.
const RESTRICTED_METHODS: &[(&str, &[&str])] = &[
    ("raw_temp_name", &["ports", "journal"]),
    ("remove_temp", &["ports", "journal", "recovery"]),
    ("lock_exclusive", &["ports"]),
];

/// `pub(crate)` constructors and the only module that may call them.
const RESTRICTED_CONSTRUCTORS: &[(&str, &str)] = &[
    ("TemplateValues", "preflight"),
    ("DesiredContent", "plan"),
    ("ApprovedPlan", "apply"),
    ("StagedTemp", "journal"),
];

/// Traits that only `rosamta-platform` and `rosamta-testkit` may implement.
const RESTRICTED_TRAITS: &[&str] = &["FsLockAcquire", "FsIdentity"];
const TRAIT_IMPLEMENTERS: &[&str] = &["platform", "testkit"];

fn allowed_dependencies(module: &str) -> Vec<&'static str> {
    MODULES
        .iter()
        .find(|&&(name, ..)| name == module)
        .map(|&(_, _, deps)| deps.to_vec())
        .unwrap_or_default()
}

#[test]
fn core_modules_follow_the_layer_map() {
    let source = source_dir();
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

    // The table itself points only down, or sideways where §3.2 allows.
    let layer = |name: &str| {
        MODULES
            .iter()
            .find(|&&(m, ..)| m == name)
            .map(|&(_, l, _)| l)
            .unwrap_or_else(|| panic!("unknown module {name}"))
    };
    for &(module, module_layer, deps) in MODULES {
        for &dep in deps {
            let dep_layer = layer(dep);
            assert!(
                dep_layer < module_layer
                    || (dep_layer == module_layer && SAME_LAYER.contains(&(module, dep))),
                "{module} (layer {module_layer}) cannot depend on {dep} (layer {dep_layer})"
            );
        }
    }

    for &(module, ..) in MODULES {
        let mut check = DependencyCheck {
            module,
            allowed: allowed_dependencies(module),
        };
        for file in module_files(&source, module) {
            check.visit_file(&parse(&file));
        }
    }
}

#[test]
fn read_only_modules_cannot_name_write_or_lock_capabilities() {
    let source = source_dir();
    for &module in READ_ONLY {
        for file in module_files(&source, module) {
            let refs = References::of(&file, false);
            for path in &refs.paths {
                for capability in WRITE_CAPABILITIES {
                    assert!(
                        !path.iter().any(|segment| segment == capability),
                        "{} names {} in {module}, a read-only module (SDS §3.2)",
                        file.display(),
                        path.join("::")
                    );
                }
            }
        }
    }
}

#[test]
fn init_uses_apply_only_through_apply_use_case() {
    let source = source_dir();
    for file in module_files(&source, "init") {
        let refs = References::of(&file, false);
        for path in &refs.paths {
            assert!(
                !path.iter().any(|segment| segment == "ApplyService"),
                "{} names ApplyService; init must use ApplyUseCase (SDS §4.16)",
                file.display()
            );
            if let [krate, module, item, ..] = path.as_slice()
                && krate == "crate"
                && module == "apply"
            {
                assert!(
                    INIT_FROM_APPLY.contains(&item.as_str()),
                    "{} uses crate::apply::{item}; init may only use {INIT_FROM_APPLY:?}",
                    file.display()
                );
            }
        }
    }
}

#[test]
fn restricted_methods_and_constructors_have_fixed_callers() {
    let source = source_dir();
    for &(module, ..) in MODULES {
        for file in module_files(&source, module) {
            // Builders for tests (`testing.rs`) and `#[cfg(test)]` items may
            // build these values directly (§11.3).
            if file.file_name().is_some_and(|name| name == "testing.rs") {
                continue;
            }
            let refs = References::of(&file, true);
            let called = refs
                .methods
                .iter()
                .chain(refs.paths.iter().filter_map(|p| p.last()));
            for name in called {
                for &(method, callers) in RESTRICTED_METHODS {
                    assert!(
                        name != method || callers.contains(&module),
                        "{} calls {method}; only {callers:?} may (SDS §11.3)",
                        file.display()
                    );
                }
            }
            for path in &refs.paths {
                for &(ty, caller) in RESTRICTED_CONSTRUCTORS {
                    let builds = path
                        .windows(2)
                        .any(|pair| pair[0] == ty && pair[1] == "new");
                    assert!(
                        !builds || module == caller,
                        "{} calls {ty}::new; only {caller} may (SDS §11.3)",
                        file.display()
                    );
                }
            }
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

fn source_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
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
            "{} cannot depend on {name} (SDS §3.2)",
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

/// Every path, imported path, and method call in one file.
#[derive(Default)]
struct References {
    /// Skip items whose `#[cfg(...)]` only holds in test builds (see
    /// [`is_test_only_cfg`]).
    skip_tests: bool,
    paths: Vec<Vec<String>>,
    methods: Vec<String>,
}

impl References {
    fn of(file: &Path, skip_tests: bool) -> Self {
        let mut refs = Self {
            skip_tests,
            ..Self::default()
        };
        refs.visit_file(&parse(file));
        refs
    }

    fn is_test_only(&self, attrs: &[Attribute]) -> bool {
        self.skip_tests && attrs.iter().any(is_test_only_cfg)
    }

    fn add_use(&mut self, tree: &UseTree, prefix: &mut Vec<String>) {
        match tree {
            UseTree::Path(path) => {
                prefix.push(path.ident.to_string());
                self.add_use(&path.tree, prefix);
                prefix.pop();
            }
            UseTree::Name(name) => {
                let mut full = prefix.clone();
                full.push(name.ident.to_string());
                self.paths.push(full);
            }
            UseTree::Rename(rename) => {
                let mut full = prefix.clone();
                full.push(rename.ident.to_string());
                self.paths.push(full);
            }
            UseTree::Glob(_) => {
                let mut full = prefix.clone();
                full.push("*".to_owned());
                self.paths.push(full);
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.add_use(item, prefix);
                }
            }
        }
    }
}

/// Whether `attr` is a `#[cfg(...)]` whose predicate only holds in test
/// builds, so the item is never part of the shipped program.
fn is_test_only_cfg(attr: &Attribute) -> bool {
    attr.path().is_ident("cfg")
        && attr
            .parse_args::<Meta>()
            .is_ok_and(|predicate| cfg_is_test_only(&predicate))
}

/// Evaluates a `cfg` predicate structurally:
///
/// - `test` and `feature = "test-support"` are test-only. `test-support`
///   only exposes builders for the tests of other crates (see
///   `crates/core/Cargo.toml`), which is what `testing.rs` files use.
/// - `all(...)` is test-only when any of its parts is.
/// - `any(...)` is test-only only when every part is: `any(test, unix)`
///   also holds in a normal build.
/// - `not(...)`, any other name, and any other key are not: `not(test)`
///   holds exactly in a normal build.
fn cfg_is_test_only(predicate: &Meta) -> bool {
    match predicate {
        Meta::Path(path) => path.is_ident("test"),
        Meta::NameValue(pair) => {
            pair.path.is_ident("feature")
                && matches!(&pair.value, Expr::Lit(ExprLit { lit: Lit::Str(name), .. })
                    if name.value() == "test-support")
        }
        Meta::List(list) => {
            let Ok(parts) = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            else {
                return false;
            };
            if list.path.is_ident("all") {
                parts.iter().any(cfg_is_test_only)
            } else if list.path.is_ident("any") {
                !parts.is_empty() && parts.iter().all(cfg_is_test_only)
            } else {
                false
            }
        }
    }
}

#[test]
fn cfg_predicates_are_evaluated_structurally() {
    use syn::parse::Parser;

    let cases = [
        ("#[cfg(test)]", true),
        ("#[cfg(not(test))]", false),
        ("#[cfg(all(unix, test))]", true),
        ("#[cfg(any(test, unix))]", false),
        ("#[cfg(not(all(test, unix)))]", false),
        ("#[cfg(any(test, feature = \"test-support\"))]", true),
        ("#[cfg(any(test, feature = \"other\"))]", false),
        ("#[cfg(all(not(test), unix))]", false),
        ("#[cfg(unix)]", false),
        ("#[cfg(any())]", false),
        ("#[allow(test)]", false),
    ];
    for (text, expected) in cases {
        let attrs = Attribute::parse_outer
            .parse_str(text)
            .unwrap_or_else(|e| panic!("{text}: {e}"));
        assert_eq!(attrs.len(), 1, "{text}");
        assert_eq!(is_test_only_cfg(&attrs[0]), expected, "{text}");
    }
}

impl<'ast> Visit<'ast> for References {
    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        if !self.is_test_only(&item.attrs) {
            syn::visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        if !self.is_test_only(&item.attrs) {
            syn::visit::visit_item_fn(self, item);
        }
    }

    fn visit_item_impl(&mut self, item: &'ast ItemImpl) {
        if !self.is_test_only(&item.attrs) {
            syn::visit::visit_item_impl(self, item);
        }
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        if !self.is_test_only(&item.attrs) {
            syn::visit::visit_impl_item_fn(self, item);
        }
    }

    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        if !self.is_test_only(&item.attrs) {
            self.add_use(&item.tree, &mut Vec::new());
        }
    }

    fn visit_path(&mut self, path: &'ast syn::Path) {
        self.paths
            .push(path.segments.iter().map(|s| s.ident.to_string()).collect());
        syn::visit::visit_path(self, path);
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.methods.push(call.method.to_string());
        syn::visit::visit_expr_method_call(self, call);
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
