use super::PackageLoadError;
use crate::{LayoutPath, ModulePath};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use unicode_normalization::UnicodeNormalization;

/// The names in the directories that one load has looked into. A load looks up
/// every import, so it reads each directory once and not for each of them.
#[derive(Default)]
pub(crate) struct DirectoryNames(RefCell<BTreeMap<PathBuf, Rc<BTreeSet<String>>>>);

impl DirectoryNames {
    fn of(&self, directory: &Path) -> Result<Rc<BTreeSet<String>>, PackageLoadError> {
        if let Some(names) = self.0.borrow().get(directory) {
            return Ok(names.clone());
        }
        let names = fs::read_dir(directory)
            .map_err(|source| PackageLoadError::io("read directory", directory.to_owned(), source))?
            .filter_map(Result::ok)
            .filter_map(|entry| entry.file_name().into_string().ok())
            .collect::<BTreeSet<_>>();
        let names = Rc::new(names);
        self.0
            .borrow_mut()
            .insert(directory.to_owned(), names.clone());
        Ok(names)
    }
}

pub(crate) fn canonical_directory(
    path: &Path,
    label: &'static str,
) -> Result<PathBuf, PackageLoadError> {
    let canonical = fs::canonicalize(path).map_err(|source| {
        PackageLoadError::io("canonicalize directory", path.to_owned(), source)
    })?;
    if !canonical.is_dir() {
        return Err(PackageLoadError::io(
            label,
            canonical,
            std::io::Error::new(std::io::ErrorKind::NotADirectory, "not a directory"),
        ));
    }
    Ok(canonical)
}

pub(crate) fn resolve_source_root(
    package_root: &Path,
    layout: &LayoutPath,
) -> Result<PathBuf, PackageLoadError> {
    let directories = DirectoryNames::default();
    let mut current = package_root.to_owned();
    for segment in layout.as_str().split('/') {
        current = exact_child(&directories, &current, segment)?;
    }
    let canonical = canonical_directory(&current, "source root")?;
    if !canonical.starts_with(package_root) {
        return Err(PackageLoadError::RootEscape {
            path: current,
            canonical_path: canonical,
        });
    }
    Ok(canonical)
}

pub(crate) fn resolve_module_file(
    directories: &DirectoryNames,
    source_root: &Path,
    module: &ModulePath,
) -> Result<PathBuf, PackageLoadError> {
    let mut current = source_root.to_owned();
    let segments = module.as_str().split('/').collect::<Vec<_>>();
    for segment in &segments[..segments.len() - 1] {
        current = exact_child(directories, &current, segment)?;
    }
    exact_child(
        directories,
        &current,
        &format!(
            "{}.ssrg",
            segments.last().expect("module path is non-empty")
        ),
    )
}

fn exact_child(
    directories: &DirectoryNames,
    directory: &Path,
    expected: &str,
) -> Result<PathBuf, PackageLoadError> {
    let names = directories.of(directory)?;
    if names.contains(expected) {
        return Ok(directory.join(expected));
    }

    let normalized = names
        .iter()
        .filter(|name| name.nfc().eq(expected.nfc()))
        .cloned()
        .collect::<Vec<_>>();
    match normalized.as_slice() {
        [actual] => {
            return Err(PackageLoadError::NonCanonicalSpelling {
                expected: expected.to_owned(),
                actual: actual.clone(),
                directory: directory.to_owned(),
            });
        }
        [_, _, ..] => {
            return Err(PackageLoadError::NormalizationCollision {
                expected: expected.to_owned(),
                candidates: normalized,
                directory: directory.to_owned(),
            });
        }
        [] => {}
    }

    let expected_lower = seseragi_syntax::unicode::lowercase(expected);
    if let Some(actual) = names
        .iter()
        .find(|name| seseragi_syntax::unicode::lowercase(name) == expected_lower)
    {
        return Err(PackageLoadError::CaseMismatch {
            expected: expected.to_owned(),
            actual: actual.clone(),
            directory: directory.to_owned(),
        });
    }
    Err(PackageLoadError::io(
        "resolve module path",
        directory.join(expected),
        std::io::Error::new(std::io::ErrorKind::NotFound, "entry does not exist"),
    ))
}
