use std::fs;
use std::path::{Path, PathBuf};

pub fn expected_file(project: &Path) -> PathBuf {
    let manifest = project.join("project.expect.json");
    let expectation: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let file = expectation["stdout"]
        .as_str()
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| panic!("{} requires a stdout file", manifest.display()));
    project.join(file)
}
