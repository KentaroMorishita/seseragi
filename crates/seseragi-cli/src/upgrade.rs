//! `seseragi upgrade`: tells whether a newer release exists and installs it
//! with that release's own install script, so the update checks the archive
//! checksum exactly like a first install.

use std::path::{Path, PathBuf};
use std::process::Command;

const REPOSITORY: &str = "https://github.com/KentaroMorishita/seseragi";

pub(crate) fn upgrade(arguments: &[String]) -> Result<i32, String> {
    let check_only = match arguments {
        [] => false,
        [flag] if flag == "--check" => true,
        _ => return Err("usage: seseragi upgrade [--check]".to_owned()),
    };
    let current = seseragi_release::TOOLCHAIN_VERSION;
    // SESERAGI_VERSION picks a release the same way the install scripts do.
    let requested = std::env::var("SESERAGI_VERSION")
        .ok()
        .filter(|version| !version.is_empty());
    let target = match &requested {
        Some(version) => normalize(version)?,
        None => latest_version()?,
    };
    if target == current {
        println!("seseragi {current} is up to date");
        return Ok(0);
    }
    if requested.is_none() && !is_newer(&target, current) {
        println!("seseragi {current} is up to date (latest release: {target})");
        return Ok(0);
    }
    if requested.is_some() {
        // Whether this release exists is not checked, and it can be older.
        println!("SESERAGI_VERSION selects seseragi {target} (installed: {current})");
    } else {
        println!("seseragi {target} is available (installed: {current})");
    }
    let executable = std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|error| format!("could not locate this seseragi executable: {error}"))?;
    let installation = Installation::of(&executable);
    match (&installation, check_only) {
        // Replacing files inside a Homebrew keg would leave Homebrew's
        // record of the installed version wrong.
        (Installation::Homebrew, _) => {
            if requested.is_some() {
                println!(
                    "This seseragi was installed with Homebrew, which has only the latest release. Without SESERAGI_VERSION, update it with:\n  brew upgrade seseragi"
                );
            } else {
                println!(
                    "This seseragi was installed with Homebrew. Update it with:\n  brew upgrade seseragi"
                );
            }
            Ok(0)
        }
        (Installation::Script(_), true) => {
            println!("Run `seseragi upgrade` to install it.");
            Ok(0)
        }
        (Installation::Script(root), false) => install(root, &target),
        (Installation::Cargo { .. } | Installation::Other, true) => {
            println!(
                "{}",
                installation.manual_advice(&executable, &target, requested.is_some())
            );
            Ok(0)
        }
        (Installation::Cargo { .. } | Installation::Other, false) => {
            Err(installation.manual_advice(&executable, &target, requested.is_some()))
        }
    }
}

/// How this CLI was installed, which decides who can replace it.
#[derive(Debug, Eq, PartialEq)]
enum Installation {
    /// The install script's layout, with its root.
    Script(PathBuf),
    Homebrew,
    /// `cargo install`, which keeps a record of its binaries.
    Cargo {
        lsp: bool,
    },
    Other,
}

impl Installation {
    fn of(executable: &Path) -> Self {
        if installed_by_homebrew(executable) {
            Self::Homebrew
        } else if cargo_installed(executable, "seseragi-cli") {
            Self::Cargo {
                lsp: cargo_installed(executable, "seseragi-lsp"),
            }
        } else {
            install_root(executable).map_or(Self::Other, Self::Script)
        }
    }

    /// `selected` says that SESERAGI_VERSION chose the version, so the command
    /// has to name it instead of taking the latest release.
    fn manual_advice(&self, executable: &Path, version: &str, selected: bool) -> String {
        let executable = executable.display();
        if let Self::Cargo { lsp } = self {
            let packages = if *lsp {
                "seseragi-cli seseragi-lsp"
            } else {
                "seseragi-cli"
            };
            return format!(
                "this seseragi ({executable}) was installed with Cargo, so `seseragi upgrade` cannot replace it; install the release with:\n  cargo install --git {REPOSITORY} --tag v{version} --locked {packages}"
            );
        }
        format!(
            "this seseragi ({executable}) was not installed by the install script, so `seseragi upgrade` cannot replace it; install the release with:\n{}",
            install_command(selected.then_some(version), cfg!(windows))
        )
    }
}

/// The command of a first install, for `version` or for the latest release.
fn install_command(version: Option<&str>, windows: bool) -> String {
    let latest = format!("{REPOSITORY}/releases/latest/download");
    match (version, windows) {
        (None, false) => format!("  curl -fsSL {latest}/install.sh | sh"),
        (Some(version), false) => {
            format!("  curl -fsSL {latest}/install.sh | SESERAGI_VERSION={version} sh")
        }
        (None, true) => {
            format!("  powershell -ExecutionPolicy Bypass -c \"irm {latest}/install.ps1 | iex\"")
        }
        (Some(version), true) => {
            format!("  $env:SESERAGI_VERSION = '{version}'\n  irm {latest}/install.ps1 | iex")
        }
    }
}

/// Reads the newest release from the redirect of `releases/latest`, like
/// the install scripts, so no API token or rate-limited endpoint is needed.
fn latest_version() -> Result<String, String> {
    let output = Command::new("curl")
        .args(["-fsSLI", "-o", null_device(), "-w", "%{url_effective}"])
        .arg(format!("{REPOSITORY}/releases/latest"))
        .output()
        .map_err(|error| format!("could not run curl to find the latest release: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "could not find the latest release: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let url = String::from_utf8_lossy(&output.stdout);
    normalize(url.trim().rsplit('/').next().unwrap_or_default())
}

fn null_device() -> &'static str {
    if cfg!(windows) {
        "NUL"
    } else {
        "/dev/null"
    }
}

fn normalize(version: &str) -> Result<String, String> {
    let version = version.strip_prefix('v').unwrap_or(version);
    if parse(version).is_none() {
        return Err(format!("invalid release version `{version}`"));
    }
    Ok(version.to_owned())
}

/// The three numbers of a release version, as its tag spells them.
fn parse(version: &str) -> Option<[u64; 3]> {
    let number = |part: &str| {
        let digits = part.bytes().all(|byte| byte.is_ascii_digit());
        let canonical = part == "0" || !part.starts_with('0');
        (digits && canonical).then(|| part.parse().ok())?
    };
    let parts = version
        .split('.')
        .map(number)
        .collect::<Option<Vec<u64>>>()?;
    parts.try_into().ok()
}

fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse(candidate), parse(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

/// Whether this CLI runs from a Homebrew keg,
/// `<prefix>/Cellar/seseragi/<version>/bin/seseragi`. Homebrew links it
/// from `<prefix>/bin` next to `seseragi-lsp`, which looks like the install
/// script's layout, so the resolved path is checked first.
fn installed_by_homebrew(executable: &Path) -> bool {
    let parts = executable
        .components()
        .map(|component| component.as_os_str())
        .collect::<Vec<_>>();
    parts
        .windows(2)
        .any(|pair| pair[0] == "Cellar" && pair[1] == "seseragi")
}

/// Whether Cargo's record in `<root>/.crates.toml` has `package`. With both the
/// CLI and the LSP, `<root>/bin` looks like the install script's layout.
fn cargo_installed(executable: &Path, package: &str) -> bool {
    executable
        .parent()
        .and_then(Path::parent)
        .and_then(|root| std::fs::read_to_string(root.join(".crates.toml")).ok())
        .is_some_and(|record| {
            record
                .lines()
                .any(|line| line.starts_with(&format!("\"{package} ")))
        })
}

/// The install root, when this CLI runs from `<root>/bin` next to the LSP,
/// as the install scripts lay it out.
fn install_root(executable: &Path) -> Option<PathBuf> {
    let bin = executable.parent()?;
    let lsp = bin.join(format!("seseragi-lsp{}", std::env::consts::EXE_SUFFIX));
    (bin.file_name()? == "bin" && lsp.is_file()).then(|| bin.parent().map(Path::to_path_buf))?
}

fn install(root: &Path, version: &str) -> Result<i32, String> {
    if cfg!(windows) {
        // Windows locks a running executable, so the script must run after
        // this process exits.
        println!(
            "Close this terminal's seseragi processes, then run in PowerShell:\n{}",
            windows_upgrade_command(root, version)
        );
        return Ok(0);
    }
    let directory = tempfile::Builder::new()
        .prefix("seseragi-upgrade-")
        .tempdir()
        .map_err(|error| format!("could not create a download directory: {error}"))?;
    let script = "install.sh";
    let installer = directory.path().join(script);
    let downloaded = Command::new("curl")
        .args(["-fsSL", "-o"])
        .arg(&installer)
        .arg(format!(
            "{REPOSITORY}/releases/download/v{version}/{script}"
        ))
        .status()
        .map_err(|error| format!("could not run curl: {error}"))?;
    if !downloaded.success() {
        return Err(format!("could not download the {version} install script"));
    }
    let status = Command::new("sh")
        .arg(&installer)
        .env("SESERAGI_VERSION", version)
        .env("SESERAGI_INSTALL", root)
        .status()
        .map_err(|error| format!("could not run the install script: {error}"))?;
    Ok(status.code().unwrap_or(1))
}

/// PowerShell lines that reinstall `version` into `root`. The install root
/// is passed explicitly, so a custom `SESERAGI_INSTALL` that is no longer set
/// in this shell still updates the same installation.
fn windows_upgrade_command(root: &Path, version: &str) -> String {
    // A single-quoted PowerShell string escapes `'` by doubling it.
    let root = root.display().to_string().replace('\'', "''");
    format!(
        "  $env:SESERAGI_INSTALL = '{root}'\n  $env:SESERAGI_VERSION = '{version}'\n  irm {REPOSITORY}/releases/download/v{version}/install.ps1 | iex"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("0.61.172", "0.61.171"));
        assert!(is_newer("0.62.0", "0.61.999"));
        assert!(is_newer("0.61.10", "0.61.9"));
        assert!(!is_newer("0.61.171", "0.61.171"));
        assert!(!is_newer("0.61.170", "0.61.171"));
        assert!(!is_newer("latest", "0.61.171"));
    }

    #[test]
    fn accepts_tags_and_rejects_other_text() {
        assert_eq!(normalize("v0.61.172").unwrap(), "0.61.172");
        assert_eq!(normalize("0.61.172").unwrap(), "0.61.172");
        assert!(normalize("releases").is_err());
        for version in ["", "1", "0.91", "0.91.0.1", "+0.91.0", "0.091.0", "0..1"] {
            assert!(normalize(version).is_err(), "{version}");
        }
    }

    #[test]
    fn windows_command_keeps_the_detected_install_root() {
        let command =
            windows_upgrade_command(Path::new(r"C:\Users\O'Neil\tools\seseragi"), "0.61.173");
        assert!(
            command.contains(r"$env:SESERAGI_INSTALL = 'C:\Users\O''Neil\tools\seseragi'"),
            "{command}"
        );
        assert!(
            command.contains("$env:SESERAGI_VERSION = '0.61.173'"),
            "{command}"
        );
        assert!(
            command.contains("/releases/download/v0.61.173/install.ps1 | iex"),
            "{command}"
        );
    }

    #[test]
    fn the_install_command_names_a_selected_release() {
        for windows in [false, true] {
            let latest = install_command(None, windows);
            assert!(!latest.contains("SESERAGI_VERSION"), "{latest}");
        }
        assert!(install_command(Some("0.90.0"), false).ends_with("| SESERAGI_VERSION=0.90.0 sh"));
        assert!(install_command(Some("0.90.0"), true)
            .starts_with("  $env:SESERAGI_VERSION = '0.90.0'\n  irm "));
    }

    #[test]
    fn recognizes_a_homebrew_keg_only() {
        for path in [
            "/opt/homebrew/Cellar/seseragi/0.61.178/bin/seseragi",
            "/usr/local/Cellar/seseragi/0.61.178/bin/seseragi",
            "/home/linuxbrew/.linuxbrew/Cellar/seseragi/0.61.178/bin/seseragi",
        ] {
            assert!(installed_by_homebrew(Path::new(path)), "{path}");
        }
        for path in [
            "/Users/me/.seseragi/bin/seseragi",
            "/opt/homebrew/bin/seseragi",
            "/opt/Cellar-backup/seseragi/bin/seseragi",
            "/opt/homebrew/Cellar/other/1.0/bin/seseragi",
        ] {
            assert!(!installed_by_homebrew(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn finds_the_install_root_only_for_the_script_layout() {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let cli = bin.join("seseragi");
        // Only the CLI.
        assert_eq!(install_root(&cli), None);
        std::fs::write(
            bin.join(format!("seseragi-lsp{}", std::env::consts::EXE_SUFFIX)),
            "",
        )
        .unwrap();
        assert_eq!(install_root(&cli), Some(root.path().to_path_buf()));
        assert_eq!(install_root(&root.path().join("seseragi")), None);

        // Cargo's own record tells its layout from the script's.
        assert_eq!(
            Installation::of(&cli),
            Installation::Script(root.path().to_path_buf())
        );
        let record = root.path().join(".crates.toml");
        std::fs::write(&record, "[v1]\n\"other 1.0.0 (path)\" = [\"other\"]\n").unwrap();
        assert_eq!(
            Installation::of(&cli),
            Installation::Script(root.path().to_path_buf())
        );
        std::fs::write(
            &record,
            "[v1]\n\"seseragi-cli 0.0.0 (path)\" = [\"seseragi\"]\n",
        )
        .unwrap();
        assert_eq!(Installation::of(&cli), Installation::Cargo { lsp: false });
    }
}
