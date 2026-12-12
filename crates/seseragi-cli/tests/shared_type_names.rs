//! Type mismatch messages that show two types with the same short name
//! (#1683). Each such type is written with its full name, so a module's own
//! `Never` is told apart from the Prelude's. A type keeps its short name when
//! the name means only that type.
//!
//! `effects.die` fails with the Prelude's `Never` and never succeeds, so
//! `effects.die "x" |> effects.mapError (\_ -> Fake)` is a value whose success
//! is the Prelude's `Never`. It is bound with `let` first, so the mismatch is
//! reported against the declared result of the function.

use std::{fs, process::Command};

fn lint_file(source: &str) -> String {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("main.ssrg");
    fs::write(&input, source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("lint")
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn lint(main: &str) -> String {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("seseragi.toml"),
        "[package]\n\
         name = \"fixture/shared-type-names\"\n\
         version = \"0.0.0\"\n\
         language = \">=0.1.0 <0.2.0\"\n\n\
         [run]\n\
         entry = \"main\"\n\
         target = \"process\"\n",
    )
    .unwrap();
    fs::write(
        root.join("src/errors.ssrg"),
        "pub type Never =\n  | Fake\n\n\
         pub type User =\n  | User String\n\n\
         pub fn makeUser name: String -> User = User name\n",
    )
    .unwrap();
    fs::write(root.join("src/main.ssrg"), main).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("lint")
        .arg(root)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn tells_an_imported_never_from_the_prelude_never() {
    let stderr = lint(
        "import * as effects from \"std/effect\"\n\
         import { Never, Fake } from \"./errors\"\n\n\
         fn quiet -> Effect<{}, Never, Never> = {\n\
           let failing = effects.die \"x\" |> effects.mapError (\\_ -> Fake)\n\
           failing\n\
         }\n\n\
         pub effect fn main = println \"ok\"\n",
    );

    let own = "fixture/shared-type-names@0.0.0::errors::Never";
    assert!(
        stderr.contains(&format!(
            "= diff: Effect type argument 3: expected {own}, actual std/prelude::Never"
        )),
        "{stderr}"
    );
    assert!(!stderr.contains("Effect type argument 2"), "{stderr}");
}

#[test]
fn keeps_the_short_name_of_an_imported_type() {
    let stderr = lint(
        "import { User, makeUser } from \"./errors\"\n\n\
         fn pair -> (User, Int) = (makeUser \"a\", \"b\")\n\n\
         pub effect fn main = println \"ok\"\n",
    );

    assert!(stderr.contains("= expected: (User, Int)"), "{stderr}");
    assert!(stderr.contains("= actual: (User, String)"), "{stderr}");
    assert!(!stderr.contains("errors::User"), "{stderr}");
}

#[test]
fn tells_a_module_never_from_the_prelude_never() {
    let stderr = lint_file(
        "import * as effects from \"std/effect\"\n\n\
         type Never =\n  | Fake\n\n\
         fn quiet -> Effect<{}, Never, Never> = {\n\
           let failing = effects.die \"x\" |> effects.mapError (\\_ -> Fake)\n\
           failing\n\
         }\n\n\
         pub effect fn main = println \"ok\"\n",
    );

    assert!(
        stderr.contains("body produces Effect<{}, single-file/main::Never, std/prelude::Never>"),
        "{stderr}"
    );
    // The failure is the module's `Never` on both sides; only the success differs.
    assert!(
        stderr.contains(
            "= diff: Effect type argument 3: expected single-file/main::Never, actual std/prelude::Never"
        ),
        "{stderr}"
    );
    assert!(!stderr.contains("Effect type argument 2"), "{stderr}");
}

#[test]
fn tells_a_type_parameter_never_from_the_prelude_never() {
    let stderr = lint_file(
        "import * as effects from \"std/effect\"\n\n\
         fn quiet<Never> failure: Never -> Effect<{}, Never, Int> = {\n\
           let failing = effects.die \"x\" |> effects.mapError (\\_ -> failure)\n\
           failing\n\
         }\n\n\
         pub effect fn main = println \"ok\"\n",
    );

    assert!(
        stderr.contains(
            "declared Effect<{}, Never, Int>, body produces Effect<{}, Never, std/prelude::Never>"
        ),
        "{stderr}"
    );
}

#[test]
fn keeps_short_names_when_each_name_means_one_type() {
    let stderr = lint_file(
        "import * as effects from \"std/effect\"\n\n\
         type Oops =\n  | Fake\n\n\
         fn quiet -> Effect<{}, Oops, Int> = {\n\
           let failing = effects.die \"x\" |> effects.mapError (\\_ -> Fake)\n\
           failing\n\
         }\n\n\
         pub effect fn main = println \"ok\"\n",
    );

    assert!(
        stderr.contains("declared Effect<{}, Oops, Int>, body produces Effect<{}, Oops, Never>"),
        "{stderr}"
    );
    assert!(
        stderr.contains("= diff: Effect type argument 3: expected Int, actual Never"),
        "{stderr}"
    );
}
