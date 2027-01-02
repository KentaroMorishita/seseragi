use serde_json::Value;
use std::fs;
use std::path::Path;

pub fn assert_artifacts(name: &str, fixture: &Path, package: &Path) {
    let expectation: Value =
        serde_json::from_slice(&fs::read(fixture.join("project.expect.json")).unwrap()).unwrap();
    let artifacts = expectation["artifacts"]
        .as_array()
        .filter(|items| !items.is_empty())
        .unwrap_or_else(|| panic!("{name}: expected a non-empty artifacts array"));
    for (index, artifact) in artifacts.iter().enumerate() {
        let read = |root: &Path, field: &str| {
            let path = artifact[field].as_str().unwrap_or_else(|| {
                panic!("{name}: expected a string at artifacts[{index}].{field}")
            });
            fs::read_to_string(root.join(path)).unwrap_or_else(|error| {
                panic!("{name}: artifacts[{index}].{field} ({path}): {error}")
            })
        };
        assert_eq!(
            read(package, "output"),
            read(fixture, "snapshot"),
            "{name}: artifacts[{index}]"
        );
    }
}
