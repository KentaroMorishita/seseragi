//! Import mistakes are source errors: every target reports the same
//! diagnostic at the import instead of a compiler value.
#[allow(dead_code)]
#[path = "support/generic_impl_process.rs"]
mod process;

use process::{bounded, successful};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const DOMAIN: &str = "pub fn twice x: Int -> Int = x * 2\n\
     fn hidden x: Int -> Int = x\n\
     pub struct Box { value: Int }\n";
const MAIN: &str = "pub effect fn main = println \"x\"\n";

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
}

fn package(directory: &Path, imports: &str) -> PathBuf {
    let package = directory.join("package");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::write(package.join("src/domain.ssrg"), DOMAIN).unwrap();
    fs::write(package.join("src/main.ssrg"), format!("{imports}{MAIN}")).unwrap();
    prepared(package, directory)
}

/// Adds the manifest and the lock file to a package that has its sources.
fn prepared(package: PathBuf, directory: &Path) -> PathBuf {
    fs::write(package.join("seseragi.toml"), "[package]\nname = \"fixture/import-diagnostics\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n").unwrap();
    successful(bounded(
        cli().args(["lock", "update"]).arg(&package),
        directory,
    ));
    package
}

/// The diagnostics of a command that has to reject the package.
fn rejected(arguments: &[&str], path: &Path, directory: &Path) -> String {
    let output = bounded(cli().args(arguments).arg(path), directory);
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(!output.status.success(), "{arguments:?}: {stderr}");
    assert!(
        !stderr.contains("compiler rejected package") && !stderr.contains("ModuleIdentity"),
        "{arguments:?}: {stderr}"
    );
    stderr
}

/// Checks that TS, native and `doc` agree, and returns their diagnostic.
fn import_error(imports: &str) -> String {
    let directory = tempfile::tempdir().unwrap();
    let package = package(directory.path(), imports);
    let run = rejected(&["run"], &package, directory.path());
    for arguments in [
        &["build"][..],
        &["run", "--target", "native"],
        &["doc"],
        &["doc", "--include-private"],
    ] {
        assert_eq!(rejected(arguments, &package, directory.path()), run);
    }
    let file = package.join("src/main.ssrg");
    assert_eq!(rejected(&["run"], &file, directory.path()), run);
    run
}

fn assert_contains(output: &str, expected: &[&str]) {
    for text in expected {
        assert!(output.contains(text), "missing {text:?} in:\n{output}");
    }
}

#[test]
fn a_misspelled_import_names_the_module_and_a_close_export() {
    assert_contains(
        &import_error("import { twise } from \"./domain\"\n"),
        &[
            "src/main.ssrg:1:10: error[SES-N0104]",
            "`./domain` has no export `twise`",
            "Did you mean `twice`?",
        ],
    );
}

#[test]
fn a_missing_standard_export_names_the_module_that_has_it() {
    let output = import_error("import { trim } from \"std/array\"\n");
    assert_contains(
        &output,
        &[
            "src/main.ssrg:1:10: error[SES-N0104]",
            "`std/array` has no export `trim`; `std/",
        ],
    );
}

#[test]
fn a_private_or_repeated_import_is_reported_at_its_name() {
    assert_contains(
        &import_error("import { hidden } from \"./domain\"\n"),
        &[
            "src/main.ssrg:1:10: error[SES-N0102]",
            "`hidden` is private to `./domain`",
        ],
    );
    assert_contains(
        &import_error("import { twice } from \"./domain\"\nimport { twice } from \"./domain\"\n"),
        &[
            "src/main.ssrg:2:10: error[SES-N0101]",
            "`twice` is already declared or imported in this module",
        ],
    );
    // A struct is a type and a constructor, but it is one mistake.
    let output =
        import_error("import { Box } from \"./domain\"\nimport { Box } from \"./domain\"\n");
    assert_eq!(output.matches("error[").count(), 1, "{output}");
}

#[test]
fn an_unknown_standard_module_is_reported_at_its_specifier() {
    let output = import_error("import { trim } from \"std/nothing\"\n");
    assert_contains(
        &output,
        &[
            "src/main.ssrg:1:22: error[SES-N0104]",
            "there is no standard module `std/nothing`",
        ],
    );
    assert!(!output.contains("Did you mean"), "{output}");
    assert_contains(
        &import_error("import { trim } from \"std/arry\"\n"),
        &["Did you mean `std/array`?"],
    );
}

#[test]
fn the_json_format_carries_the_same_diagnostic_and_its_fix() {
    let directory = tempfile::tempdir().unwrap();
    let package = package(directory.path(), "import { twise } from \"./domain\"\n");
    let output = rejected(
        &["run", "--diagnostic-format", "json"],
        &package,
        directory.path(),
    );
    assert_contains(
        &output,
        &[
            "\"SES-N0104\"",
            "`./domain` has no export `twise`",
            "\"replacement\":\"twice\"",
        ],
    );
}

/// A package whose modules `a` and `b` import each other. `main` and the test
/// module only lead to the cycle.
fn cyclic_package(directory: &Path) -> PathBuf {
    let package = directory.join("package");
    for (path, source) in [
        (
            "src/a.ssrg",
            "import { b } from \"./b\"\npub fn a x: Int -> Int = b x\n",
        ),
        (
            "src/b.ssrg",
            "import { a } from \"./a\"\npub fn b x: Int -> Int = a x\n",
        ),
        (
            "src/main.ssrg",
            "import { a } from \"./a\"\npub effect fn main = println (show (a 1))\n",
        ),
        (
            "tests/a.ssrg",
            "import { a } from \"self/a\"\npub let value: Int = a 1\n",
        ),
    ] {
        let path = package.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    prepared(package, directory)
}

#[test]
fn every_command_reports_an_import_cycle_at_the_import_that_closes_it() {
    let directory = tempfile::tempdir().unwrap();
    let package = cyclic_package(directory.path());
    let run = rejected(&["run"], &package, directory.path());
    assert_contains(
        &run,
        &[
            "src/b.ssrg:1:19: error[SES-N0103]: Modules import each other in a cycle",
            "this import closes the cycle `a` -> `b` -> `a`",
        ],
    );
    assert_eq!(run.matches("error[").count(), 1, "{run}");
    for arguments in [
        &["run", "--target", "native"][..],
        &["build"],
        &["build", "--target", "native"],
        &["test"],
        &["lint"],
        &["doc"],
        &["doc", "--include-private"],
    ] {
        assert_eq!(
            rejected(arguments, &package, directory.path()),
            run,
            "{arguments:?}"
        );
    }
    let file = package.join("src/main.ssrg");
    for arguments in [&["run"][..], &["run", "--target", "native"]] {
        assert_eq!(rejected(arguments, &file, directory.path()), run);
    }
}

#[test]
fn the_json_format_carries_an_import_cycle() {
    let directory = tempfile::tempdir().unwrap();
    let package = cyclic_package(directory.path());
    let output = rejected(
        &["run", "--diagnostic-format", "json"],
        &package,
        directory.path(),
    );
    assert_contains(
        &output,
        &[
            "\"SES-N0103\"",
            "`a` -> `b` -> `a`",
            "\"primary\":{\"end\":23,\"start\":18}",
        ],
    );
}

#[test]
fn doc_reports_a_type_error_as_run_does() {
    let directory = tempfile::tempdir().unwrap();
    let package = package(directory.path(), "pub fn half x: Int -> Int = \"a\"\n");
    let run = rejected(&["run"], &package, directory.path());
    assert_contains(&run, &["src/main.ssrg:1:29: error[SES-T0101]"]);
    for arguments in [
        &["doc"][..],
        &["doc", "--include-private"],
        &["doc", "--test"],
    ] {
        assert_eq!(rejected(arguments, &package, directory.path()), run);
    }
}

#[test]
fn an_import_that_leads_nowhere_is_reported_at_its_specifier() {
    for (specifier, code, title, reason) in [
        (
            "./nope",
            "SES-N0104",
            "Module specifier unresolved",
            "there is no file `src/nope.ssrg`",
        ),
        (
            "../../nope",
            "SES-N0104",
            "Module specifier unresolved",
            "relative module specifier escapes its root",
        ),
        (
            "acme/http",
            "SES-K0103",
            "Import of a package that is not a dependency",
            "imports undeclared dependency `acme/http`",
        ),
    ] {
        let output = import_error(&format!("import {{ a }} from \"{specifier}\"\n"));
        assert_contains(
            &output,
            &[
                &format!("src/main.ssrg:1:19: error[{code}]: {title}"),
                reason,
            ],
        );
        assert_eq!(output.matches("error[").count(), 1, "{output}");
    }
}

#[test]
fn every_command_reports_a_broken_manifest_at_its_position() {
    for (added, position, reason) in [
        (
            "[compiler]\nmagic = true\n",
            "8:1",
            "unknown field `compiler`",
        ),
        ("[test]\ntarget = 3\n", "9:10", "invalid type: integer `3`"),
        ("[test\n", "8:6", "invalid table header"),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let package = package(directory.path(), "");
        let manifest = package.join("seseragi.toml");
        let valid = fs::read_to_string(&manifest).unwrap();
        fs::write(&manifest, format!("{valid}{added}")).unwrap();
        let run = rejected(&["run"], &package, directory.path());
        assert_contains(
            &run,
            &[
                &format!("seseragi.toml:{position}: error[SES-K0101]: Invalid package manifest"),
                reason,
            ],
        );
        assert_eq!(run.matches("SES-K").count(), 1, "{run}");
        for arguments in [
            &["run", "--target", "native"][..],
            &["build"],
            &["build", "--target", "native"],
            &["run", "--locked"],
            &["build", "--locked"],
            &["build", "--target", "native", "--locked"],
            &["test"],
            &["lint"],
            &["doc"],
            &["lock", "update"],
        ] {
            assert_eq!(
                rejected(arguments, &package, directory.path()),
                run,
                "{arguments:?}"
            );
        }
    }
}
