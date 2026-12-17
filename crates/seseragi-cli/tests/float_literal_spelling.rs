use seseragi_driver::{compile_module, CompileInput};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[path = "support/generic_impl_process.rs"]
mod process;
use process::{bounded, runtime, successful};

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

const SPELLINGS: &[&str] = &[
    "0", "00", "01", "10", "1", "0.5", "00.5", "01.5", "1.50", ".5", "5.", ".", "1.e3", ".5e1",
    "1e3", "0e0", "01e3", "1E+3", "1e-3", "1.5e03", "1e", "1e+", "1.5e", "0x10", "1f",
];

fn is_literal(spelling: &str) -> bool {
    let source = format!("let value: Float = {spelling}\npub effect fn main = println \"ok\"\n");
    compile_module(CompileInput::new("main.ssrg", "single-file/main", &source)).is_ok()
}

// `float.parse` reads the spellings that a Float literal has.
#[test]
fn float_parse_accepts_the_spellings_of_a_literal() {
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "seseragi-float-literal-spelling-{}",
        std::process::id()
    )));
    fs::create_dir(&scratch.0).unwrap();
    let directory: &Path = &scratch.0;
    let texts = SPELLINGS
        .iter()
        .map(|spelling| format!("\"{spelling}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let input = directory.join("main.ssrg");
    fs::write(
        &input,
        format!(
            "import * as float from \"std/float\"
import * as text from \"std/text\"
fn accepted value: String -> String = match float.parse value {{
  Right _ -> value + \" accepted\"
  Left _ -> value + \" rejected\"
}}
pub effect fn main = println (text.join \"\\n\" (map accepted [{texts}]))
"
        ),
    )
    .unwrap();
    let expected = SPELLINGS
        .iter()
        .map(|spelling| {
            // An integer spelling is an Int literal and not a Float one.
            let literal = if spelling.contains(['.', 'e', 'E', 'x']) {
                is_literal(spelling)
            } else {
                is_literal(&format!("{spelling}.0"))
            };
            let answer = if literal { "accepted" } else { "rejected" };
            format!("{spelling} {answer}\n")
        })
        .collect::<String>();
    assert!(expected.contains("1.50 accepted") && expected.contains("01.5 rejected"));

    let native = directory.join("native");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(["experimental", "build-native"])
            .arg(&input)
            .args(["--entry", "main", "--out-dir"])
            .arg(&native),
        directory,
    ));
    let output = successful(bounded(
        Command::new(native.join(format!("program{}", std::env::consts::EXE_SUFFIX)))
            .env("PATH", ""),
        directory,
    ));
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "native");

    let ts = directory.join("ts");
    successful(bounded(
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .arg("build")
            .arg(&input)
            .args(["--target", "process", "--out-dir"])
            .arg(&ts),
        directory,
    ));
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(ts.join("artifact-manifest.json")).unwrap()).unwrap();
    let output = successful(bounded(
        Command::new(runtime("bun", directory))
            .arg(ts.join(manifest["entry"].as_str().unwrap()))
            .env("PATH", ""),
        directory,
    ));
    assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "bun");
}
