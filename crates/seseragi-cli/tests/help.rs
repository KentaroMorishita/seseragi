use std::process::{Command, Output};

fn seseragi(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .args(arguments)
        .output()
        .unwrap()
}

#[test]
fn the_overview_lists_every_command_with_a_summary() {
    for arguments in [&["--help"][..], &["-h"], &["help"]] {
        let output = seseragi(arguments);
        assert_eq!(output.status.code(), Some(0), "{arguments:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in [
            "Usage: seseragi <command> [arguments]",
            "  new                  Create a project from a template",
            "  run                  Compile and run a program",
            "  format               Format source files",
            "  lock update          Write the package's seseragi.lock",
            "  help                 Show help for a command",
        ] {
            assert!(
                stdout.contains(line),
                "{arguments:?} missing {line:?}:\n{stdout}"
            );
        }
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn every_command_explains_its_arguments_and_options() {
    for command in [
        &["new"][..],
        &["run"],
        &["build"],
        &["dev"],
        &["test"],
        &["benchmark"],
        &["doc"],
        &["lint"],
        &["format"],
        &["lock", "update"],
        &["dts", "convert"],
        &["options"],
        &["target", "capabilities"],
        &["upgrade"],
        &["experimental", "build-native"],
    ] {
        for flag in ["--help", "-h"] {
            let mut arguments = command.to_vec();
            arguments.push(flag);
            let output = seseragi(&arguments);
            assert_eq!(output.status.code(), Some(0), "{arguments:?}");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                stdout.contains("Usage:\n  seseragi "),
                "{arguments:?}:\n{stdout}"
            );
            assert!(stdout.contains("Options:\n"), "{arguments:?}:\n{stdout}");
            assert!(output.stderr.is_empty(), "{arguments:?}");
        }
    }
    let run = String::from_utf8_lossy(&seseragi(&["help", "run"]).stdout).into_owned();
    assert!(run.contains("  --signal-mode cancel|forward\n"), "{run}");
    assert!(
        run.contains("      Default: the manifest's [run].signal_mode, else cancel\n"),
        "{run}"
    );
    assert!(
        run.contains("Examples:\n  seseragi run hello.ssrg\n"),
        "{run}"
    );
    assert_eq!(
        String::from_utf8_lossy(&seseragi(&["run", "app.ssrg", "--help"]).stdout),
        run
    );
}

#[test]
fn an_unknown_command_names_the_closest_one() {
    let output = seseragi(&["fromat", "x.ssrg"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "seseragi: unknown command `fromat`; did you mean `format`? Run `seseragi --help` for all commands\n"
    );
    assert!(output.stdout.is_empty());

    let output = seseragi(&["frobnicate"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "seseragi: unknown command `frobnicate`; run `seseragi --help` for all commands\n"
    );

    let output = seseragi(&["help", "tset"]);
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("did you mean `test`?"));
}

#[test]
fn help_rejects_unknown_options_after_the_topic() {
    for flag in ["--bogus", "-x"] {
        let output = seseragi(&["help", "run", flag]);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(flag));
    }
    assert!(seseragi(&["help", "lock", "update"]).status.success());
}

#[test]
fn test_and_benchmark_list_both_timeout_spellings() {
    for command in ["test", "benchmark"] {
        let output = seseragi(&[command, "--help"]);
        assert!(output.status.success());
        let page = String::from_utf8(output.stdout).unwrap();
        assert!(
            page.lines()
                .any(|line| line.contains("--timeout ms") && line.contains("--timeout-ms ms")),
            "{page}"
        );
    }
}

#[test]
fn experimental_usage_shows_profile_only_for_builds() {
    let output = seseragi(&["experimental", "build-native", "--help"]);
    assert!(output.status.success());
    let page = String::from_utf8(output.stdout).unwrap();
    for command in ["build-native", "build-wasm", "emit-rust"] {
        let prefix = format!("seseragi experimental {command} ");
        let usage = page
            .lines()
            .find(|line| line.trim_start().starts_with(&prefix))
            .unwrap();
        assert_eq!(
            usage.contains("[--profile development|release]"),
            command != "emit-rust",
            "{usage}"
        );
    }
}
