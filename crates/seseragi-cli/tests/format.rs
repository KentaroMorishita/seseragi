use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const UNFORMATTED: &str = "let  answer =   42\n";
const FORMATTED: &str = "let answer = 42\n";

fn seseragi(directory: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(arguments)
        .current_dir(directory)
        .output()
        .unwrap()
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

#[test]
fn formats_files_directories_and_the_current_package() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(
        &root.join("pkg/seseragi.toml"),
        "[package]\nname = \"fixture/pkg\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n",
    );
    write(&root.join("pkg/.gitignore"), "generated/\n*.skip.ssrg\n");
    for file in [
        "pkg/src/main.ssrg",
        "pkg/src/nested/util.ssrg",
        "pkg/tests/main.ssrg",
        "pkg/generated/out.ssrg",
        "pkg/src/old.skip.ssrg",
        "pkg/dist/out.ssrg",
        "pkg/node_modules/dep/x.ssrg",
        "pkg/.seseragi/cache.ssrg",
        "loose/a.ssrg",
        "loose/b.ssrg",
    ] {
        write(&root.join(file), UNFORMATTED);
    }
    write(&root.join("pkg/src/broken.ssrg"), "let = \n");
    write(&root.join("outside/elsewhere.ssrg"), UNFORMATTED);
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("outside"), root.join("pkg/src/linked")).unwrap();

    // --check lists every file that needs formatting, keeps going past a
    // syntax error, and changes nothing.
    let checked = seseragi(root, &["format", "--check", "pkg"]);
    assert_eq!(checked.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&checked.stderr);
    for file in [
        "pkg/src/main.ssrg",
        "pkg/src/nested/util.ssrg",
        "pkg/tests/main.ssrg",
    ] {
        assert!(
            stderr.contains(&format!("{file} is not canonically formatted")),
            "{file}: {stderr}"
        );
    }
    assert!(stderr.contains("broken.ssrg"), "{stderr}");
    for skipped in ["generated", "old.skip", "dist", "node_modules", ".seseragi"] {
        assert!(!stderr.contains(skipped), "{skipped}: {stderr}");
    }
    assert_eq!(
        fs::read_to_string(root.join("pkg/src/main.ssrg")).unwrap(),
        UNFORMATTED
    );

    // Without a path, format works on the package containing the directory.
    let formatted = seseragi(&root.join("pkg/src/nested"), &["format"]);
    assert_eq!(
        formatted.status.code(),
        Some(2),
        "the broken file still fails"
    );
    for file in [
        "pkg/src/main.ssrg",
        "pkg/src/nested/util.ssrg",
        "pkg/tests/main.ssrg",
    ] {
        assert_eq!(
            fs::read_to_string(root.join(file)).unwrap(),
            FORMATTED,
            "{file}"
        );
    }
    for file in [
        "pkg/generated/out.ssrg",
        "pkg/dist/out.ssrg",
        "pkg/src/old.skip.ssrg",
    ] {
        assert_eq!(
            fs::read_to_string(root.join(file)).unwrap(),
            UNFORMATTED,
            "{file}"
        );
    }
    assert_eq!(
        fs::read_to_string(root.join("pkg/src/broken.ssrg")).unwrap(),
        "let = \n"
    );
    assert_eq!(
        fs::read_to_string(root.join("outside/elsewhere.ssrg")).unwrap(),
        UNFORMATTED,
        "links out of the package are not followed"
    );

    // Several explicit files.
    let checked = seseragi(root, &["format", "--check", "loose/a.ssrg", "loose/b.ssrg"]);
    assert_eq!(checked.status.code(), Some(1));
    let formatted = seseragi(root, &["format", "loose/a.ssrg", "loose/b.ssrg"]);
    assert_eq!(formatted.status.code(), Some(0));
    let checked = seseragi(root, &["format", "--check", "loose"]);
    assert_eq!(
        checked.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );

    let outside = seseragi(root, &["format"]);
    assert_eq!(outside.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&outside.stderr).contains("not inside a package"));
}

#[test]
fn formats_standard_input_to_standard_output() {
    let directory = tempfile::tempdir().unwrap();
    let format = |arguments: &[&str], input: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(arguments)
            .current_dir(directory.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    let output = format(&["format", "-"], UNFORMATTED);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), FORMATTED);

    let output = format(&["format", "--check", "-"], UNFORMATTED);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());

    let output = format(&["format", "-"], "let = \n");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
}

fn seseragi_stdin(directory: &Path, arguments: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(arguments)
        .current_dir(directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn stdin_file_names_the_source_in_diagnostics() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let formatted = seseragi_stdin(root, &["format", "--stdin-file", "src/a.ssrg"], UNFORMATTED);
    assert_eq!(formatted.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&formatted.stdout), FORMATTED);

    let checked = seseragi_stdin(
        root,
        &["format", "--check", "--stdin-file", "src/a.ssrg"],
        UNFORMATTED,
    );
    assert_eq!(checked.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&checked.stderr).contains("src/a.ssrg"));

    let broken = seseragi_stdin(
        root,
        &[
            "format",
            "--stdin-file",
            "src/a.ssrg",
            "--diagnostic-format",
            "json",
        ],
        "let = \n",
    );
    assert_eq!(broken.status.code(), Some(2));
    let report: serde_json::Value = serde_json::from_slice(&broken.stderr).unwrap();
    assert_eq!(report["schema"], 1);
    assert_eq!(report["diagnostics"][0]["path"], "src/a.ssrg");
    assert_eq!(
        report["diagnostics"][0]["diagnostics"]["diagnostics"][0]["severity"],
        "Error"
    );

    // --stdin-file is the input, so a path beside it is rejected.
    let both = seseragi(root, &["format", "--stdin-file", "a.ssrg", "b.ssrg"]);
    assert_eq!(both.status.code(), Some(2));
}

#[test]
fn a_byte_range_formats_only_the_declarations_it_touches() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let source = "let  first =   1\nlet  second =   2\n";
    let second = source.find("let  second").unwrap();
    write(&root.join("a.ssrg"), source);
    let formatted = seseragi(
        root,
        &[
            "format",
            "a.ssrg",
            "--range-start-byte",
            &second.to_string(),
            "--range-end-byte",
            &(source.len() - 1).to_string(),
        ],
    );
    assert_eq!(formatted.status.code(), Some(0), "{formatted:?}");
    assert_eq!(
        fs::read_to_string(root.join("a.ssrg")).unwrap(),
        "let  first =   1\nlet second = 2\n"
    );

    let stdin = seseragi_stdin(
        root,
        &[
            "format",
            "-",
            "--range-start-byte",
            "0",
            "--range-end-byte",
            &(second - 1).to_string(),
        ],
        source,
    );
    assert_eq!(stdin.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&stdin.stdout),
        "let first = 1\nlet  second =   2\n"
    );

    for arguments in [
        vec!["format", "a.ssrg", "--range-start-byte", "0"],
        vec!["format", "a.ssrg", "--range-end-byte", "3"],
        vec![
            "format",
            "a.ssrg",
            "--range-start-byte",
            "4",
            "--range-end-byte",
            "3",
        ],
        vec![
            "format",
            "a.ssrg",
            "--range-start-byte",
            "-1",
            "--range-end-byte",
            "3",
        ],
        vec![
            "format",
            "a.ssrg",
            "--range-start-byte",
            "0",
            "--range-end-byte",
            "999",
        ],
        vec![
            "format",
            ".",
            "--range-start-byte",
            "0",
            "--range-end-byte",
            "3",
        ],
    ] {
        let rejected = seseragi(root, &arguments);
        assert_eq!(rejected.status.code(), Some(2), "{arguments:?}");
    }
}

#[test]
fn file_diagnostics_can_be_json() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    write(&root.join("broken.ssrg"), "let = \n");
    let output = seseragi(
        root,
        &["format", "--diagnostic-format", "json", "broken.ssrg"],
    );
    assert_eq!(output.status.code(), Some(2));
    let report: serde_json::Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(report["diagnostics"][0]["path"], "broken.ssrg");
    for arguments in [
        vec!["format", "--diagnostic-format", "human", "broken.ssrg"],
        vec![
            "format",
            "--diagnostic-format",
            "json",
            "--diagnostic-format",
            "json",
            "broken.ssrg",
        ],
    ] {
        assert_eq!(seseragi(root, &arguments).status.code(), Some(2));
    }
}

#[test]
fn reads_sources_with_a_byte_order_mark_and_removes_it() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let file = root.join("marked.ssrg");
    write(&file, &format!("\u{feff}{FORMATTED}"));

    let checked = seseragi(root, &["format", "--check", "marked.ssrg"]);
    assert_eq!(checked.status.code(), Some(1), "{checked:?}");
    let stdin = seseragi_stdin(
        root,
        &["format", "--stdin-file", "a.ssrg"],
        &format!("\u{feff}{UNFORMATTED}"),
    );
    assert_eq!(String::from_utf8(stdin.stdout).unwrap(), FORMATTED);
    // The range counts the bytes of the input, which include the mark.
    let input = format!("\u{feff}{UNFORMATTED}{UNFORMATTED}");
    let end = (3 + UNFORMATTED.len() - 1).to_string();
    let ranged = seseragi_stdin(
        root,
        &[
            "format",
            "--stdin-file",
            "a.ssrg",
            "--range-start-byte",
            "3",
            "--range-end-byte",
            &end,
        ],
        &input,
    );
    assert_eq!(
        String::from_utf8(ranged.stdout).unwrap(),
        format!("{FORMATTED}{UNFORMATTED}")
    );
    let written = seseragi(root, &["format", "marked.ssrg"]);
    assert!(written.status.success(), "{written:?}");
    assert_eq!(fs::read_to_string(&file).unwrap(), FORMATTED);

    // The column does not count the mark, in a single file and in a package.
    let source = "\u{feff}let answer: Int = \"a\"\n";
    write(&root.join("wrong.ssrg"), source);
    write(
        &root.join("pkg/seseragi.toml"),
        "[package]\nname = \"fixture/pkg\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n",
    );
    write(&root.join("pkg/src/main.ssrg"), source);
    let locked = seseragi(root, &["lock", "update", "pkg"]);
    assert!(locked.status.success(), "{locked:?}");
    for path in ["wrong.ssrg", "pkg"] {
        let output = seseragi(root, &["run", path]);
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(output.status.code(), Some(2), "{error}");
        assert!(error.contains(".ssrg:1:19: error[SES-T0101]"), "{error}");
    }
}
