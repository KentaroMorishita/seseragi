//! A trait named through a namespace alias, as `where domain.Render<A>` or
//! `instance domain.Render<Badge>`, works across modules like a named import.

#[allow(dead_code)]
#[path = "support/generic_impl_process.rs"]
mod process;

use process::{bounded, successful};
use std::{fs, path::Path, process::Command};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_seseragi"))
}

fn package(directory: &Path, frame: &str, main: &str) -> std::path::PathBuf {
    let package = directory.join("package");
    let src = package.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(
        src.join("domain.ssrg"),
        "pub trait Render<A> { fn render value: A -> String }\npub fn shown<A> value: A -> String where Render<A> = render value\n",
    )
    .unwrap();
    fs::write(
        src.join("facade.ssrg"),
        "pub import { Render, shown } from \"./domain\"\n",
    )
    .unwrap();
    fs::write(src.join("frame.ssrg"), frame).unwrap();
    fs::write(src.join("main.ssrg"), main).unwrap();
    fs::write(package.join("seseragi.toml"), "[package]\nname = \"fixture/namespace-traits\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n[run]\nentry = \"main\"\ntarget = \"process\"\n").unwrap();
    successful(bounded(
        cli().args(["lock", "update"]).arg(&package),
        directory,
    ));
    package
}

#[test]
fn a_public_function_keeps_its_namespace_qualified_trait_constraint() {
    let main = "import * as domain from \"./domain\"\nimport { framed } from \"./frame\"\nstruct Badge { label: String }\ninstance domain.Render<Badge> {\n  fn render value: Badge -> String = value.label\n}\npub effect fn main = println (framed (Badge { label: \"ok\" }))\n";
    for frame in [
        "import * as domain from \"./domain\"\npub fn framed<A> value: A -> String where domain.Render<A> = \"[\" + domain.shown value + \"]\"\n",
        "import * as api from \"./facade\"\npub fn framed<A> value: A -> String where api.Render<A> = \"[\" + api.shown value + \"]\"\n",
        "import { Render, shown } from \"./domain\"\npub fn framed<A> value: A -> String where Render<A> = \"[\" + shown value + \"]\"\n",
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let directory = scratch.path();
        let package = package(directory, frame, main);
        let output = successful(bounded(cli().arg("run").arg(&package), directory));
        assert_eq!(output.stdout, b"[ok]\n", "{frame}");
    }
}
