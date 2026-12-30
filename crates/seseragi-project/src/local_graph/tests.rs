use super::*;
use crate::ModuleGraphError;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static NEXT_TEMP_GRAPH_ID: AtomicU64 = AtomicU64::new(0);

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[test]
fn discovers_the_canonical_path_dependency_graph() {
    let graph = discover_local_package_graph(
        repository_root().join("examples/spec/fixtures/projects/package-path-dependency"),
    )
    .unwrap();

    assert_eq!(
        graph.root().name().as_str(),
        "fixture/package-path-dependency"
    );
    assert_eq!(graph.packages().count(), 2);
    let order = graph.graph().topological_order().unwrap();
    assert_eq!(order[0].name().as_str(), "fixture/math");
    assert_eq!(&order[1], graph.root());
    let dependencies = graph.graph().dependencies_for(graph.root()).unwrap();
    assert_eq!(dependencies.len(), 1);
    assert_eq!(dependencies[0].0, "math");
    assert_eq!(dependencies[0].1.name().as_str(), "fixture/math");
}

#[test]
fn resolves_root_and_subpath_exports_through_the_declared_key() {
    let graph = discover_local_package_graph(
        repository_root().join("examples/spec/fixtures/projects/package-path-dependency"),
    )
    .unwrap();

    let root = graph.root();
    let root_export = graph.resolve_package_import(root, "math").unwrap();
    assert_eq!(root_export.dependency_key(), "math");
    assert_eq!(root_export.export_key(), ".");
    assert_eq!(root_export.package().name().as_str(), "fixture/math");
    assert_eq!(root_export.module().as_str(), "lib");

    let stats = graph.resolve_package_import(root, "math/stats").unwrap();
    assert_eq!(stats.export_key(), "stats");
    assert_eq!(stats.module().as_str(), "stats");

    let undeclared = graph
        .resolve_package_import(root, "other/stats")
        .unwrap_err();
    assert_eq!(undeclared.code(), "SES-K0103");
    let private = graph
        .resolve_package_import(root, "math/private")
        .unwrap_err();
    assert_eq!(private.code(), "SES-N0104");
}

#[test]
fn chooses_the_longest_declared_dependency_key() {
    let root = TempGraph::new();
    root.write(
        "seseragi.toml",
        &manifest(
            "fixture/app",
            concat!(
                "acme = { package = \"fixture/base\", path = \"base\" }\n",
                "\"acme/http\" = { package = \"fixture/http\", path = \"http\" }",
            ),
        ),
    );
    root.write(
        "base/seseragi.toml",
        &library_manifest("fixture/base", &[("http/client", "wrong")]),
    );
    root.write(
        "http/seseragi.toml",
        &library_manifest("fixture/http", &[("client", "http/client")]),
    );
    let graph = discover_local_package_graph(root.path()).unwrap();

    let resolved = graph
        .resolve_package_import(graph.root(), "acme/http/client")
        .unwrap();
    assert_eq!(resolved.dependency_key(), "acme/http");
    assert_eq!(resolved.package().name().as_str(), "fixture/http");
    assert_eq!(resolved.module().as_str(), "http/client");
}

#[test]
fn rejects_a_path_whose_manifest_declares_another_package() {
    let root = TempGraph::new();
    root.write(
        "seseragi.toml",
        &manifest(
            "fixture/app",
            "dep = { package = \"fixture/expected\", path = \"dep\" }",
        ),
    );
    root.write("dep/seseragi.toml", &manifest("fixture/actual", ""));

    let error = discover_local_package_graph(root.path()).unwrap_err();
    assert!(matches!(
        error,
        LocalPackageGraphError::DependencyNameMismatch { expected, actual, .. }
            if expected.as_str() == "fixture/expected" && actual.as_str() == "fixture/actual"
    ));
}

#[test]
fn rejects_a_cycle_between_local_packages() {
    let root = TempGraph::new();
    root.write(
        "seseragi.toml",
        &manifest(
            "fixture/app",
            "dep = { package = \"fixture/dep\", path = \"dep\" }",
        ),
    );
    root.write(
        "dep/seseragi.toml",
        &manifest(
            "fixture/dep",
            "app = { package = \"fixture/app\", path = \"..\" }",
        ),
    );

    let error = discover_local_package_graph(root.path()).unwrap_err();
    assert!(matches!(
        error,
        LocalPackageGraphError::Graph(error)
            if matches!(*error, ModuleGraphError::Cycle { ref modules } if modules.len() == 2)
    ));
}

#[test]
fn rejects_the_same_package_version_from_different_paths() {
    let root = TempGraph::new();
    root.write(
        "seseragi.toml",
        &manifest(
            "fixture/app",
            concat!(
                "first = { package = \"fixture/shared\", path = \"first\" }\n",
                "second = { package = \"fixture/shared\", path = \"second\" }",
            ),
        ),
    );
    root.write("first/seseragi.toml", &manifest("fixture/shared", ""));
    root.write("second/seseragi.toml", &manifest("fixture/shared", ""));

    let error = discover_local_package_graph(root.path()).unwrap_err();
    assert_eq!(error.code(), "SES-K0104");
    assert!(matches!(
        error,
        LocalPackageGraphError::DependencyConfusion { first, second }
            if first.name() == second.name()
                && first.version() == second.version()
                && first.source() != second.source()
    ));
}

#[test]
fn keeps_registry_resolution_out_of_the_local_path_graph() {
    let root = TempGraph::new();
    root.write(
        "seseragi.toml",
        &manifest("fixture/app", "http = \"^1.0.0\""),
    );

    let error = discover_local_package_graph(root.path()).unwrap_err();
    assert_eq!(error.code(), "SES-K0102");
    assert!(matches!(
        error,
        LocalPackageGraphError::RegistryDependencyUnsupported { key, .. } if key == "http"
    ));
}

fn manifest(name: &str, dependencies: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[dependencies]\n{dependencies}\n"
    )
}

fn library_manifest(name: &str, exports: &[(&str, &str)]) -> String {
    let exports = exports
        .iter()
        .map(|(key, module)| format!("\"{key}\" = \"{module}\""))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "[package]\nname = \"{name}\"\nversion = \"1.0.0\"\nlanguage = \"^0.1.0\"\n\n[exports]\n{exports}\n"
    )
}

struct TempGraph {
    path: PathBuf,
}

impl TempGraph {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT_TEMP_GRAPH_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "seseragi-local-package-graph-{}-{nonce}-{sequence}",
            std::process::id(),
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, relative: &str, source: &str) {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, source).unwrap();
    }
}

impl Drop for TempGraph {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn package_exports_match_in_both_unicode_forms() {
    for key in ["café", "cafe\u{301}"] {
        let root = TempGraph::new();
        root.write(
            "seseragi.toml",
            &manifest(
                "fixture/app",
                "dep = { package = 'fixture/dep', path = 'dep' }",
            ),
        );
        root.write(
            "dep/seseragi.toml",
            &library_manifest(
                "fixture/dep",
                &[(key, "lib"), ("alias", "lib"), ("Café", "other")],
            ),
        );
        let graph = discover_local_package_graph(root.path()).unwrap();
        for specifier in ["dep/café", "dep/cafe\u{301}"] {
            let resolved = graph
                .resolve_package_import(graph.root(), specifier)
                .unwrap();
            assert_eq!(resolved.export_key(), "café");
            assert_eq!(resolved.module().as_str(), "lib");
        }
        assert_eq!(
            graph
                .resolve_package_import(graph.root(), "dep/Café")
                .unwrap()
                .module()
                .as_str(),
            "other"
        );
    }
}

#[cfg(unix)]
#[test]
fn rejects_layout_roots_that_overlap_through_symlinks() {
    use std::os::unix::fs::symlink;

    // Exact same canonical directory (`checks -> src`).
    let same = TempGraph::new();
    same.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/root\"\nversion = \"0.0.0\"\nlanguage = \"^0.1.0\"\n[layout]\ntests = \"checks\"\n",
    );
    fs::create_dir_all(same.path().join("src")).unwrap();
    symlink("src", same.path().join("checks")).unwrap();
    let error = discover_local_package_graph(same.path()).unwrap_err();
    assert_eq!(error.code(), "SES-K0101");
    assert!(
        error
            .to_string()
            .contains("layout.source overlaps layout.tests"),
        "{error}"
    );

    // Child directory under source (`checks -> src/sub`).
    let child = TempGraph::new();
    child.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/root\"\nversion = \"0.0.0\"\nlanguage = \"^0.1.0\"\n[layout]\ntests = \"checks\"\n",
    );
    fs::create_dir_all(child.path().join("src/sub")).unwrap();
    symlink("src/sub", child.path().join("checks")).unwrap();
    let error = discover_local_package_graph(child.path()).unwrap_err();
    assert_eq!(error.code(), "SES-K0101");
    assert!(
        error
            .to_string()
            .contains("layout.source overlaps layout.tests"),
        "{error}"
    );

    // Parent directory containing source (`source = "app/src"`, `checks -> app`).
    let parent = TempGraph::new();
    parent.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/root\"\nversion = \"0.0.0\"\nlanguage = \"^0.1.0\"\n[layout]\nsource = \"app/src\"\ntests = \"checks\"\n",
    );
    fs::create_dir_all(parent.path().join("app/src")).unwrap();
    symlink("app", parent.path().join("checks")).unwrap();
    let error = discover_local_package_graph(parent.path()).unwrap_err();
    assert_eq!(error.code(), "SES-K0101");
    assert!(
        error
            .to_string()
            .contains("layout.source overlaps layout.tests"),
        "{error}"
    );

    // Disjoint in-package symlink (`checks -> real_tests`) stays allowed.
    let disjoint = TempGraph::new();
    disjoint.write(
        "seseragi.toml",
        "[package]\nname = \"fixture/root\"\nversion = \"0.0.0\"\nlanguage = \"^0.1.0\"\n[layout]\ntests = \"checks\"\n",
    );
    fs::create_dir_all(disjoint.path().join("src")).unwrap();
    fs::create_dir_all(disjoint.path().join("real_tests")).unwrap();
    symlink("real_tests", disjoint.path().join("checks")).unwrap();
    assert!(discover_local_package_graph(disjoint.path()).is_ok());

    // Outside-package symlink is left for RootEscape reporting.
    let outside_root = TempGraph::new();
    let pkg = outside_root.path().join("pkg");
    let external = outside_root.path().join("external");
    fs::create_dir_all(pkg.join("src")).unwrap();
    fs::create_dir_all(&external).unwrap();
    fs::write(
        pkg.join("seseragi.toml"),
        "[package]\nname = \"fixture/root\"\nversion = \"0.0.0\"\nlanguage = \"^0.1.0\"\n[layout]\ntests = \"checks\"\n",
    )
    .unwrap();
    symlink(&external, pkg.join("checks")).unwrap();
    assert!(discover_local_package_graph(&pkg).is_ok());
}
