//! `seseragi upgrade` without the network: SESERAGI_VERSION names the release
//! instead of the latest one, as it does for the install scripts.

use std::fs;
use std::path::Path;
use std::process::Command;

const CURRENT: &str = env!("CARGO_PKG_VERSION");

fn upgrade(version: &str, arguments: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
        .arg("upgrade")
        .args(arguments)
        .env("SESERAGI_VERSION", version)
        .output()
        .unwrap()
}

#[test]
fn the_installed_release_is_up_to_date() {
    let output = upgrade(CURRENT, &["--check"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("seseragi {CURRENT} is up to date\n")
    );
}

/// Puts the CLI into `<root>/<directory>` and runs `upgrade` there.
fn upgrade_from(
    root: &Path,
    directory: &str,
    version: &str,
    arguments: &[&str],
) -> std::process::Output {
    let bin = root.join(directory);
    fs::create_dir_all(&bin).unwrap();
    let suffix = std::env::consts::EXE_SUFFIX;
    let cli = bin.join(format!("seseragi{suffix}"));
    // macOS kills an executable whose file was overwritten after it had run.
    if cli.exists() {
        fs::remove_file(&cli).unwrap();
    }
    fs::copy(env!("CARGO_BIN_EXE_seseragi"), &cli).unwrap();
    fs::write(bin.join(format!("seseragi-lsp{suffix}")), "").unwrap();
    Command::new(cli)
        .arg("upgrade")
        .args(arguments)
        .env("SESERAGI_VERSION", version)
        .output()
        .unwrap()
}

#[test]
fn check_names_a_selected_release_without_calling_it_newer() {
    let root = tempfile::tempdir().unwrap();
    for version in ["999.0.0", "0.0.1"] {
        let output = upgrade_from(root.path(), "bin", version, &["--check"]);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!(
                "SESERAGI_VERSION selects seseragi {version} (installed: {CURRENT})\nRun `seseragi upgrade` to install it.\n"
            )
        );
    }
}

#[test]
fn check_gives_the_advice_of_the_command_itself() {
    let check = upgrade("999.0.0", &["--check"]);
    assert_eq!(check.status.code(), Some(0), "{check:?}");
    let stdout = String::from_utf8_lossy(&check.stdout);
    assert!(stdout.contains("cannot replace it"), "{stdout}");
    assert!(!stdout.contains("Run `seseragi upgrade`"), "{stdout}");
    assert!(stdout.contains("SESERAGI_VERSION"), "{stdout}");
    assert!(stdout.contains("999.0.0"), "{stdout}");
}

#[test]
fn an_installation_of_cargo_is_left_alone() {
    let cli = "\"seseragi-cli 0.0.0 (path)\" = [\"seseragi\"]\n";
    let lsp = "\"seseragi-lsp 0.0.0 (path)\" = [\"seseragi-lsp\"]\n";
    for (record, packages) in [
        (format!("[v1]\n{cli}"), "seseragi-cli"),
        (format!("[v1]\n{cli}{lsp}"), "seseragi-cli seseragi-lsp"),
    ] {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(".crates.toml"), record).unwrap();
        let output = upgrade_from(root.path(), "bin", "999.0.0", &[]);
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(&format!("--tag v999.0.0 --locked {packages}\n")),
            "{stderr}"
        );
    }
}

#[test]
fn homebrew_cannot_select_a_release() {
    let root = tempfile::tempdir().unwrap();
    let output = upgrade_from(root.path(), "Cellar/seseragi/0.0.0/bin", "0.0.1", &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("only the latest release"), "{stdout}");
    assert!(stdout.contains("brew upgrade seseragi"), "{stdout}");
}

#[test]
fn a_build_outside_the_install_layout_is_left_alone() {
    // Test binaries live in Cargo's target directory, not `<root>/bin`.
    let output = upgrade("999.0.0", &[]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("was not installed by the install script"),
        "{stderr}"
    );
    assert!(
        stderr.contains("releases/latest/download/install"),
        "{stderr}"
    );
}

#[test]
fn rejects_unknown_arguments_and_versions() {
    let output = upgrade(CURRENT, &["--force"]);
    assert_eq!(output.status.code(), Some(2));
    for version in ["latest", "0.91", "0.091.0"] {
        let output = upgrade(version, &["--check"]);
        assert_eq!(output.status.code(), Some(2), "{version}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("invalid release version"));
    }
}
