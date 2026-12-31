use serde_json::Value;
use std::{fs, path::Path, process::Output};

pub fn expected(fixture: &Path) -> Value {
    serde_json::from_slice(&fs::read(fixture.join("project.expect.json")).unwrap()).unwrap()
}

pub fn assert_matches(package: &Path, expected: &Value, output: Output) {
    let name = package.display();
    let text =
        String::from_utf8(output.stderr).unwrap() + &String::from_utf8(output.stdout).unwrap();
    let actual: Value =
        serde_json::from_str(text.trim()).unwrap_or_else(|error| panic!("{name}: {error}\n{text}"));
    let found = actual["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|document| {
            let source = document["path"].as_str().unwrap();
            document["diagnostics"]["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .map(move |diagnostic| (source, diagnostic))
        })
        .collect::<Vec<_>>();
    let wanted = expected["diagnostics"].as_array().unwrap();
    assert_eq!(found.len(), wanted.len(), "{name}: {text}");
    for ((source, found), wanted) in found.iter().zip(wanted) {
        let file = wanted["file"].as_str().unwrap();
        assert_eq!(
            Path::new(source).canonicalize().unwrap(),
            package.join(file).canonicalize().unwrap(),
            "{name}: {source}"
        );
        assert_eq!(found["code"], wanted["code"], "{name}");
        assert_eq!(found["severity"], wanted["severity"], "{name}");
        let (start, end) = (
            wanted["primary"]["start"].as_u64().unwrap(),
            wanted["primary"]["end"].as_u64().unwrap(),
        );
        assert_eq!(found["primary"]["start"], start, "{name}");
        assert_eq!(found["primary"]["end"], end, "{name}");
        let written = fs::read_to_string(package.join(file)).unwrap();
        assert_eq!(
            &written[start as usize..end as usize],
            wanted["primary"]["text"].as_str().unwrap(),
            "{name}"
        );
    }
}
