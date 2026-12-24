//! The manifest rules of section 11 that only a whole package can break.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PACKAGE: &str =
    "[package]\nname = \"acme/app\"\nversion = \"1.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n";
const RUN: &str = "\n[run]\nentry = \"main\"\ntarget = \"process\"\n";
const MAIN: &str =
    "pub effect fn main -> Unit\nwith Console\nfails ConsoleError = println \"ok\"\n";

struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "seseragi-manifest-rules-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        Self(root)
    }

    fn write(&self, path: &str, contents: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn cli(&self, arguments: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_seseragi"))
            .args(arguments)
            .current_dir(self.0.join("app"))
            .output()
            .unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(Path::new(&self.0));
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn an_export_must_name_a_module_of_the_source_root() {
    let project = Project::new("exports");
    project.write("app/src/main.ssrg", MAIN);
    for (target, reason) in [
        ("nope", "the source root has no module `nope`"),
        ("Main", "the file name is spelled `main.ssrg`"),
    ] {
        project.write(
            "app/seseragi.toml",
            &format!("{PACKAGE}\n[exports]\n\".\" = \"{target}\"\n{RUN}"),
        );
        project.cli(&["lock", "update", "."]);
        let output = project.cli(&["build", "."]);
        let stderr = stderr(&output);
        assert_eq!(output.status.code(), Some(2), "{stderr}");
        assert!(stderr.contains("seseragi.toml:7:7"), "{stderr}");
        assert!(stderr.contains("SES-K0101"), "{stderr}");
        assert!(stderr.contains(reason), "{stderr}");
    }
    project.write(
        "app/seseragi.toml",
        &format!("{PACKAGE}\n[exports]\n\".\" = \"main\"\n{RUN}"),
    );
    assert!(project.cli(&["lock", "update", "."]).status.success());
    let output = project.cli(&["build", "."]);
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn a_release_build_warns_about_a_fixed_hash_seed() {
    let project = Project::new("hash-seed");
    project.write("app/src/main.ssrg", MAIN);
    project.write(
        "app/seseragi.toml",
        &format!("{PACKAGE}{RUN}hash_seed = 1\n"),
    );
    assert!(project.cli(&["lock", "update", "."]).status.success());
    let release = project.cli(&["build", "--profile", "release", "."]);
    assert!(release.status.success(), "{}", stderr(&release));
    assert!(
        stderr(&release).contains("warning[SES-K0105]"),
        "{}",
        stderr(&release)
    );
    assert!(
        stderr(&release).contains("seseragi.toml:9:13"),
        "{}",
        stderr(&release)
    );
    let denied = project.cli(&["build", "--profile", "release", "--deny-warnings", "."]);
    assert_eq!(denied.status.code(), Some(1), "{}", stderr(&denied));
    let development = project.cli(&["build", "."]);
    assert!(development.status.success(), "{}", stderr(&development));
    assert_eq!(stderr(&development), "");
}

#[test]
fn a_package_cycle_is_shown_by_package_name() {
    let project = Project::new("cycle");
    project.write("app/src/main.ssrg", MAIN);
    project.write(
        "app/seseragi.toml",
        &format!("{PACKAGE}\n[dependencies]\n\"http\" = {{ package = \"acme/http\", path = \"../http\" }}\n{RUN}"),
    );
    project.write(
        "http/seseragi.toml",
        &format!(
            "{}\n[dependencies]\n\"app\" = {{ package = \"acme/app\", path = \"../app\" }}\n",
            PACKAGE.replace("acme/app", "acme/http")
        ),
    );
    let output = project.cli(&["lock", "update", "."]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr(&output).trim_end(),
        "seseragi: SES-K0001: packages depend on each other in a cycle: `acme/app` -> `acme/http` -> `acme/app`"
    );
}
