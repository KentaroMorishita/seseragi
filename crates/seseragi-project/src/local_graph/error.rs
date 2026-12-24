use crate::{ManifestError, ModuleGraphError, PackageIdentity, PackageName, SourceDiagnostics};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum LocalPackageGraphError {
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    NotDirectory(PathBuf),
    Manifest {
        path: PathBuf,
        error: ManifestError,
        /// Points into the manifest when the error has a position.
        diagnostics: Option<Box<SourceDiagnostics>>,
    },
    UnsupportedLanguageVersion {
        package: PackageName,
        requirement: String,
        implemented: String,
    },
    StaleGeneratedBindings {
        package: PackageName,
        errors: Vec<String>,
    },
    RegistryDependencyUnsupported {
        package: Box<PackageIdentity>,
        key: String,
    },
    DependencyNameMismatch {
        package: Box<PackageIdentity>,
        key: String,
        expected: PackageName,
        actual: PackageName,
        dependency_root: PathBuf,
    },
    DependencyConfusion {
        first: Box<PackageIdentity>,
        second: Box<PackageIdentity>,
    },
    Graph(Box<ModuleGraphError<PackageIdentity>>),
}

impl LocalPackageGraphError {
    pub(super) fn io(action: &'static str, path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            action,
            path: path.into(),
            source,
        }
    }

    pub(crate) fn manifest(path: &Path, source: &str, error: ManifestError) -> Self {
        Self::Manifest {
            path: path.to_owned(),
            diagnostics: error.diagnostics(path, source).map(Box::new),
            error,
        }
    }

    /// The diagnostics of an error that points into a manifest.
    pub fn diagnostics(&self) -> Option<&SourceDiagnostics> {
        match self {
            Self::Manifest { diagnostics, .. } => diagnostics.as_deref(),
            _ => None,
        }
    }

    pub const fn code(&self) -> &'static str {
        match self {
            Self::Manifest { .. } | Self::UnsupportedLanguageVersion { .. } => "SES-K0101",
            Self::StaleGeneratedBindings { .. } => "SES-F0103",
            Self::RegistryDependencyUnsupported { .. } => "SES-K0102",
            Self::DependencyNameMismatch { .. } | Self::DependencyConfusion { .. } => "SES-K0104",
            _ => "SES-K0001",
        }
    }
}

impl fmt::Display for LocalPackageGraphError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { action, path, source } => {
                write!(formatter, "failed to {action} `{}`: {source}", path.display())
            }
            Self::NotDirectory(path) => {
                write!(formatter, "package root `{}` is not a directory", path.display())
            }
            Self::Manifest { path, error, .. } => {
                write!(formatter, "invalid manifest `{}`: {error}", path.display())
            }
            Self::UnsupportedLanguageVersion {
                package,
                requirement,
                implemented,
            } => write!(
                formatter,
                "package `{}` requires Seseragi `{requirement}`, but this compiler implements `{implemented}`",
                package.as_str()
            ),
            Self::StaleGeneratedBindings { package, errors } => write!(
                formatter,
                "package `{}` has stale generated TypeScript bindings: {}",
                package.as_str(),
                errors.join("; ")
            ),
            Self::RegistryDependencyUnsupported { package, key } => write!(
                formatter,
                "local package `{}` dependency `{key}` requires registry resolution",
                package.name().as_str()
            ),
            Self::DependencyNameMismatch {
                package,
                key,
                expected,
                actual,
                dependency_root,
            } => write!(
                formatter,
                "package `{}` dependency `{key}` expects `{}`, but `{}` declares `{}`",
                package.name().as_str(),
                expected.as_str(),
                dependency_root.display(),
                actual.as_str()
            ),
            Self::DependencyConfusion { first, second } => write!(
                formatter,
                "package `{}` version `{}` resolves from both `{}` and `{}`",
                first.name().as_str(),
                first.version(),
                first.source(),
                second.source()
            ),
            Self::Graph(error) => match error.as_ref() {
                ModuleGraphError::Cycle { modules } => {
                    formatter.write_str("packages depend on each other in a cycle: ")?;
                    for package in modules {
                        write!(formatter, "`{}` -> ", package.name().as_str())?;
                    }
                    let first = modules.first().expect("a cycle has at least one package");
                    write!(formatter, "`{}`", first.name().as_str())
                }
                error => write!(formatter, "invalid package graph: {error:?}"),
            },
        }
    }
}

impl std::error::Error for LocalPackageGraphError {}
