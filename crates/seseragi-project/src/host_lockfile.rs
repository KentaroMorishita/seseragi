//! Checks that the declared host lockfile describes the host package a
//! `foreign` block uses (11.9).
//!
//! `bun.lock` and `package-lock.json` are read. Of other lockfiles only the
//! presence is required.

use semver::Version;
use serde_json::{Map, Value};
use std::path::Path;

const DEPENDENCY_TABLES: [&str; 4] = [
    "dependencies",
    "devDependencies",
    "optionalDependencies",
    "peerDependencies",
];

/// What the host resolver found in `node_modules`.
pub(crate) struct InstalledPackage<'a> {
    /// The name in the import, which an alias can make differ from `name`.
    pub import: &'a str,
    pub name: &'a str,
    pub version: &'a str,
}

/// What a lockfile says about one import name.
struct LockedPackage {
    /// The requirement copied from `package.json`, when the format has one.
    requirement: Option<Option<String>>,
    /// The name and version, or `None` for a source without a version, such
    /// as a directory or a git repository.
    resolved: Option<(String, Version)>,
}

/// `member` is the directory of `package.json` relative to the lockfile, and
/// empty when both are in the same directory.
pub(crate) fn validate_host_lockfile(
    lockfile: &Path,
    lockfile_source: &str,
    manifest_source: &str,
    member: &str,
    installed: &InstalledPackage<'_>,
) -> Result<(), String> {
    let read: fn(&Value, &str, &str) -> Option<LockedPackage> =
        match lockfile.file_name().and_then(|name| name.to_str()) {
            Some("bun.lock") => bun_package,
            Some("package-lock.json" | "npm-shrinkwrap.json") => npm_package,
            _ => return Ok(()),
        };
    let shown = lockfile.display();
    let import = installed.import;
    let lock = serde_json::from_str::<Value>(&strict_json(lockfile_source))
        .map_err(|error| format!("host lockfile `{shown}` is not valid: {error}; {REINSTALL}"))?;
    let manifest = serde_json::from_str::<Value>(manifest_source)
        .map_err(|error| format!("host manifest is not valid JSON: {error}"))?;
    let required = requirement(&manifest, import).ok_or_else(|| {
        format!("host package `{import}` is not a dependency of the declared package.json; add it with the package manager")
    })?;
    let locked = read(&lock, member, import).ok_or_else(|| {
        format!("host lockfile `{shown}` does not contain `{import}`; {REINSTALL}")
    })?;
    if let Some(copied) = &locked.requirement {
        if copied.as_deref() != Some(required) {
            return Err(format!(
                "package.json requires `{import}` as `{required}`, but host lockfile `{shown}` has {}; {REINSTALL}",
                copied
                    .as_ref()
                    .map_or("no such dependency".to_owned(), |copied| format!("`{copied}`"))
            ));
        }
    }
    let Some((name, version)) = locked.resolved else {
        return Ok(());
    };
    if name != installed.name || version.to_string() != installed.version {
        return Err(format!(
            "host lockfile `{shown}` has `{name}@{version}` for `{import}`, but `{}@{}` is installed; {REINSTALL}",
            installed.name, installed.version
        ));
    }
    Ok(())
}

const REINSTALL: &str = "run the install command of the package manager again";

fn requirement<'a>(manifest: &'a Value, import: &str) -> Option<&'a str> {
    DEPENDENCY_TABLES
        .iter()
        .find_map(|table| manifest.get(table)?.get(import)?.as_str())
}

fn bun_package(lock: &Value, member: &str, import: &str) -> Option<LockedPackage> {
    let packages = lock.get("packages")?.as_object()?;
    let workspace = lock.get("workspaces")?.get(member)?;
    // The name of a member starts the key of its nested packages. The root has
    // none, and a dependency can have the same name as the root.
    let nested = workspace
        .get("name")
        .filter(|_| !member.is_empty())
        .and_then(Value::as_str)
        .and_then(|name| packages.get(&format!("{name}/{import}")));
    let resolved = nested.or_else(|| packages.get(import))?.get(0)?.as_str()?;
    // A scoped name starts with `@`; the next one ends the name.
    let separator = resolved.get(1..)?.find('@')? + 1;
    Some(LockedPackage {
        requirement: Some(requirement(workspace, import).map(str::to_owned)),
        resolved: Version::parse(&resolved[separator + 1..])
            .ok()
            .map(|version| (resolved[..separator].to_owned(), version)),
    })
}

fn npm_package(lock: &Value, member: &str, import: &str) -> Option<LockedPackage> {
    let Some(packages) = lock.get("packages").and_then(Value::as_object) else {
        // Lockfile version 1 has no copy of the requirements.
        let entry = lock.get("dependencies")?.get(import)?.as_object()?;
        return Some(LockedPackage {
            requirement: None,
            resolved: npm_resolved(entry, import),
        });
    };
    let nested = (!member.is_empty())
        .then(|| packages.get(&format!("{member}/node_modules/{import}")))
        .flatten();
    let entry = nested
        .or_else(|| packages.get(&format!("node_modules/{import}")))?
        .as_object()?;
    Some(LockedPackage {
        requirement: Some(requirement(packages.get(member)?, import).map(str::to_owned)),
        resolved: npm_resolved(entry, import),
    })
}

fn npm_resolved(entry: &Map<String, Value>, import: &str) -> Option<(String, Version)> {
    let text = |key: &str| entry.get(key).and_then(Value::as_str);
    let from_elsewhere = text("resolved")
        .is_some_and(|source| source.starts_with("file:") || source.starts_with("git"));
    if from_elsewhere || entry.get("link").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let version = text("version")?;
    // Version 1 writes an alias as `npm:name@version`.
    let (name, version) = match version.strip_prefix("npm:") {
        Some(alias) => alias.rsplit_once('@')?,
        None => (text("name").unwrap_or(import), version),
    };
    Some((name.to_owned(), Version::parse(version).ok()?))
}

/// `bun.lock` allows comments and trailing commas.
fn strict_json(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut characters = source.chars().peekable();
    let mut comma = None;
    while let Some(character) = characters.next() {
        match character {
            '"' => {
                comma = None;
                output.push('"');
                while let Some(character) = characters.next() {
                    output.push(character);
                    match character {
                        '\\' => output.extend(characters.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '/' if characters.peek() == Some(&'/') => {
                while characters.next_if(|next| *next != '\n').is_some() {}
            }
            '/' if characters.peek() == Some(&'*') => {
                characters.next();
                let mut previous = ' ';
                for next in characters.by_ref() {
                    if previous == '*' && next == '/' {
                        break;
                    }
                    previous = next;
                }
            }
            _ => {
                if matches!(character, '}' | ']') {
                    if let Some(position) = comma.take() {
                        output.replace_range(position..=position, " ");
                    }
                }
                if character == ',' {
                    comma = Some(output.len());
                } else if !character.is_whitespace() {
                    comma = None;
                }
                output.push(character);
            }
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANIFEST: &str = r#"{"dependencies":{"a":"^1.0.0"}}"#;

    fn check(lockfile: &str, source: &str, manifest: &str, name: &str) -> Result<(), String> {
        validate_host_lockfile(
            Path::new(lockfile),
            source,
            manifest,
            "",
            &InstalledPackage {
                import: "a",
                name,
                version: "1.2.0",
            },
        )
    }

    fn bun(requirement: &str, resolved: &str) -> String {
        format!(
            "{{\n  // comment\n  \"workspaces\": {{ \"\": {{ \"dependencies\": {{ \"a\": \"{requirement}\", }}, }}, }},\n  \"packages\": {{ \"a\": [\"{resolved}\", \"\", {{}}, \"sha512-x,]\"], }},\n}}"
        )
    }

    fn npm(requirement: &str, entry: &str) -> String {
        format!(
            r#"{{"packages":{{"":{{"dependencies":{{"a":"{requirement}"}}}},"node_modules/a":{entry}}}}}"#
        )
    }

    #[test]
    fn accepts_lockfiles_that_match() {
        check("bun.lock", &bun("^1.0.0", "a@1.2.0"), MANIFEST, "a").unwrap();
        check(
            "package-lock.json",
            &npm("^1.0.0", r#"{"version":"1.2.0"}"#),
            MANIFEST,
            "a",
        )
        .unwrap();
        check(
            "package-lock.json",
            r#"{"dependencies":{"a":{"version":"1.2.0"}}}"#,
            MANIFEST,
            "a",
        )
        .unwrap();
        check("yarn.lock", "not json", MANIFEST, "a").unwrap();
    }

    #[test]
    fn accepts_aliases_and_sources_without_a_version() {
        let alias = r#"{"dependencies":{"a":"npm:@s/b@^1"}}"#;
        check("bun.lock", &bun("npm:@s/b@^1", "@s/b@1.2.0"), alias, "@s/b").unwrap();
        check(
            "package-lock.json",
            &npm("npm:@s/b@^1", r#"{"name":"@s/b","version":"1.2.0"}"#),
            alias,
            "@s/b",
        )
        .unwrap();
        let file = r#"{"dependencies":{"a":"file:../a"}}"#;
        check("bun.lock", &bun("file:../a", "a@file:../a"), file, "a").unwrap();
        check(
            "package-lock.json",
            &npm("file:../a", r#"{"resolved":"../a","link":true}"#),
            file,
            "a",
        )
        .unwrap();
    }

    #[test]
    fn rejects_lockfiles_that_do_not_match() {
        for (lockfile, source, manifest, reason) in [
            ("bun.lock", "garbage{{".to_owned(), MANIFEST, "is not valid"),
            (
                "bun.lock",
                bun("^1.0.0", "a@1.2.0"),
                "{}",
                "is not a dependency",
            ),
            (
                "bun.lock",
                r#"{"workspaces":{"":{}},"packages":{}}"#.to_owned(),
                MANIFEST,
                "does not contain `a`",
            ),
            (
                "bun.lock",
                bun("^2.0.0", "a@1.2.0"),
                MANIFEST,
                "requires `a` as `^1.0.0`",
            ),
            (
                "bun.lock",
                bun("^1.0.0", "a@1.3.0"),
                MANIFEST,
                "has `a@1.3.0`",
            ),
            (
                "package-lock.json",
                npm("^1.0.0", r#"{"version":"1.3.0"}"#),
                MANIFEST,
                "has `a@1.3.0`",
            ),
        ] {
            let error = check(lockfile, &source, manifest, "a").unwrap_err();
            assert!(error.contains(reason), "{error}");
        }
    }

    #[test]
    fn reads_the_root_when_a_dependency_has_the_same_name() {
        let source = r#"{"workspaces":{"":{"name":"b","dependencies":{"a":"^1.0.0","b":"3.0.0"}}},"packages":{"a":["a@1.2.0"],"b":["b@3.0.0"],"b/a":["a@0.9.0"]}}"#;
        check("bun.lock", source, MANIFEST, "a").unwrap();
    }

    #[test]
    fn reads_the_member_of_a_workspace() {
        let source = r#"{"packages":{"":{},"web":{"dependencies":{"a":"^1.0.0"}},"node_modules/a":{"version":"9.0.0"},"web/node_modules/a":{"version":"1.2.0"}}}"#;
        let installed = InstalledPackage {
            import: "a",
            name: "a",
            version: "1.2.0",
        };
        let path = Path::new("package-lock.json");
        validate_host_lockfile(path, source, MANIFEST, "web", &installed).unwrap();
        let source = r#"{"workspaces":{"":{"name":"root"},"web":{"name":"web","dependencies":{"a":"^1.0.0"}}},"packages":{"a":["a@9.0.0"],"web/a":["a@1.2.0"]}}"#;
        let path = Path::new("bun.lock");
        validate_host_lockfile(path, source, MANIFEST, "web", &installed).unwrap();
    }
}
