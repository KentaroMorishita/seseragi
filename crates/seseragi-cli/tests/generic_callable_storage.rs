use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../test-support/temporary.rs"]
mod temporary_support;

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn diagnoses_generic_storage_before_build_or_execution() {
    let temporary = Temporary(temporary_support::temporary_directory(
        "seseragi-generic-storage",
    ));
    let source = temporary.0.join("main.ssrg");
    fs::write(&source, "fn identity<A> value: A -> A = value\nlet stored = [identity]\npub effect fn main = println \"unexpected\"\n").unwrap();
    for command in ["lint", "build", "run"] {
        let mut process = Command::new(env!("CARGO_BIN_EXE_seseragi"));
        process.arg(command).arg(&source);
        if command == "build" {
            process.arg("--out-dir").arg(temporary.0.join("output"));
        }
        let output = process.output().unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("SES-T0101"), "{error}");
        assert!(
            error.contains("Generic callable value type could not be inferred"),
            "{error}"
        );
        assert!(!temporary.0.join("output").exists());
    }
}

#[test]
fn executes_contextual_callable_storage() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/spec/fixtures/compile/generic-callable-storage.ssrg");
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        fs::read_to_string(fixture.with_extension("stdout")).unwrap()
    );
    assert!(output.stderr.is_empty());
}

/// Spec 2.12: an open Effect or Stream requirement defaults to `{}` and an
/// open failure to `Never`; any other open type argument is an error at the
/// call. Both targets must agree.
#[test]
fn open_generic_call_arguments_agree_on_ts_and_native() {
    let temporary = Temporary(temporary_support::temporary_directory(
        "seseragi-generic-application",
    ));
    let defaulted = temporary.0.join("defaulted.ssrg");
    fs::write(
        &defaulted,
        "import * as effects from \"std/effect\"\n\
         import * as stream from \"std/stream\"\n\
         \n\
         pub effect fn main = do {\n  \
           xs <- effects.attempt (stream.runCollect (stream.fromArray [1, 2, 3]))\n  \
           println (match xs { Left _ -> \"err\"; Right v -> show v })\n  \
           n <- stream.runFold 0 (\\a: Int -> \\b: Int -> a + b) (stream.fromArray [1, 2])\n  \
           println (show n)\n\
         }\n",
    )
    .unwrap();
    let ambiguous = temporary.0.join("ambiguous.ssrg");
    fs::write(
        &ambiguous,
        "import * as effects from \"std/effect\"\n\
         import * as queue from \"std/queue\"\n\
         \n\
         effect fn closeNew -> Unit = do {\n  \
           q <- queue.unbounded ()\n  \
           queue.close q\n\
         }\n\
         \n\
         pub effect fn main = do {\n  \
           closed <- effects.attempt (closeNew ())\n  \
           println (show closed)\n\
         }\n",
    )
    .unwrap();
    // The declared success type fixes the element type of the queue.
    let declared = temporary.0.join("declared.ssrg");
    fs::write(
        &declared,
        "import * as effects from \"std/effect\"\n\
         import * as queue from \"std/queue\"\n\
         \n\
         effect fn closedTake -> Int fails queue.QueueClosed = do {\n  \
           q <- queue.unbounded ()\n  \
           queue.close q\n  \
           queue.take q\n\
         }\n\
         \n\
         pub effect fn main = do {\n  \
           closed <- effects.attempt (closedTake ())\n  \
           println (show closed)\n\
         }\n",
    )
    .unwrap();

    for target in [&[][..], &["--target", "native"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .args(target)
            .arg(&defaulted)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{target:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "[1, 2, 3]\n3\n",
            "{target:?}"
        );

        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .args(target)
            .arg(&declared)
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "Left QueueClosed\n",
            "{target:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("run")
            .args(target)
            .arg(&ambiguous)
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{target:?}");
        assert!(output.stdout.is_empty(), "{target:?}");
        // Only the call whose type argument is open is reported; the later
        // statements that use its result do not cascade.
        assert_eq!(error.matches("error[").count(), 1, "{target:?}: {error}");
        assert!(
            error.contains("ambiguous.ssrg:5:8: error[SES-T0101]"),
            "{error}"
        );
        assert!(
            error.contains("Generic call type arguments could not be inferred"),
            "{error}"
        );
        assert!(
            error.contains("add explicit type arguments or a type annotation"),
            "{error}"
        );
    }
}

/// The children of `form` share its Action through IntoChildren (spec 13.2).
/// A sibling lambda that reads a field of its event, annotated or not, must
/// not stop that inference and leave `label` with an open Action.
#[test]
fn infers_an_event_free_child_from_the_surrounding_html_action() {
    let temporary = Temporary(temporary_support::temporary_directory(
        "seseragi-generic-html-children",
    ));
    let source = temporary.0.join("main.ssrg");
    fs::write(
        &source,
        "import * as html from \"std/web/html\"\n\
         \n\
         type Msg =\n  \
           | Changed String\n  \
           | Submitted\n\
         \n\
         pub fn view -> html.Html<Msg> = html.form {\n  \
           onSubmit: Submitted,\n  \
           children: [\n    \
             html.label { htmlFor: \"draft\", children: \"Draft\" },\n    \
             html.input { onChange: \\event: html.ChangeEvent -> Changed event.value },\n    \
             html.input { onInput: \\event -> Changed event.value }\n  \
           ]\n\
         }\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("lint")
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("error["),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// `html.main`'s Action is only related to its children through
/// `IntoChildren<C, Action>`. Without an expected type, solving that
/// constraint fixes it (spec 2.12, step 4); the name of the program's action
/// type must not matter.
#[test]
fn fixes_a_constraint_only_type_argument_without_an_expected_type() {
    let temporary = Temporary(temporary_support::temporary_directory(
        "seseragi-generic-constraint-output",
    ));
    let source = temporary.0.join("main.ssrg");
    fs::write(
        &source,
        "import * as html from \"std/web/html\"\n\
         \n\
         type Msg =\n  \
           | NoMsg\n\
         \n\
         fn card title: String -> html.Html<Msg> = html.article { children: [html.h2 { children: title }] }\n\
         \n\
         let page = html.main { children: [card \"Welcome\", card \"Tour\"] }\n\
         \n\
         pub effect fn main = html.renderToString page |> println\n",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("run")
        .arg(&source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "<main><article><h2>Welcome</h2></article><article><h2>Tour</h2></article></main>\n"
    );
}
