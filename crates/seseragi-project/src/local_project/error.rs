use crate::{
    LocalPackageGraphError, ModuleGraphError, ModuleIdentity, PackageIdentity, PackageLoadError,
};
use seseragi_syntax::{
    ByteRange, ByteSpan, Diagnostic, DiagnosticArtifact, DiagnosticSeverity, RelatedDiagnostic,
};
use std::fmt;
use std::path::{Path, PathBuf};

/// Diagnostics of one source module, with the text their ranges refer to.
#[derive(Debug)]
pub struct SourceDiagnostics {
    pub source: String,
    pub artifact: DiagnosticArtifact,
}

impl SourceDiagnostics {
    /// One error at `primary`, with `label` under the marked text.
    pub(crate) fn error(
        path: &Path,
        source: &str,
        primary: ByteRange,
        code: &str,
        message_key: &str,
        label: String,
    ) -> Self {
        let severity = DiagnosticSeverity::Error;
        Self::one(path, source, severity, primary, code, message_key, label)
    }

    /// The Warning for a release build whose manifest fixes `run.hash_seed`.
    pub fn fixed_hash_seed(manifest: &Path, source: &str) -> Option<Self> {
        let range = crate::manifest::hash_seed_range(source)?;
        Some(Self::one(
            manifest,
            source,
            DiagnosticSeverity::Warning,
            ByteRange {
                start: range.start,
                end: range.end,
            },
            "SES-K0105",
            "package.fixed-hash-seed",
            "anyone who knows this seed can choose keys that slow down `Map` and `Set`".to_owned(),
        ))
    }

    fn one(
        path: &Path,
        source: &str,
        severity: DiagnosticSeverity,
        primary: ByteRange,
        code: &str,
        message_key: &str,
        label: String,
    ) -> Self {
        Self {
            source: source.to_owned(),
            artifact: DiagnosticArtifact {
                schema: 1,
                source: path.to_string_lossy().into_owned(),
                position_encoding: "utf-8".to_owned(),
                diagnostics: vec![Diagnostic {
                    id: "d1".to_owned(),
                    code: code.to_owned(),
                    severity,
                    message_key: message_key.to_owned(),
                    primary,
                    related: vec![RelatedDiagnostic {
                        source: None,
                        message: label,
                        primary,
                    }],
                    fixes: Vec::new(),
                    type_difference: None,
                    inference_conflict: None,
                }],
            },
        }
    }
}

#[derive(Debug)]
pub enum LocalProjectLoadError {
    Packages(LocalPackageGraphError),
    MissingRunEntry {
        package: Box<PackageIdentity>,
    },
    /// `[exports]` names a module that the source root does not have.
    Export {
        package: Box<PackageIdentity>,
        key: String,
        error: Box<PackageLoadError>,
        diagnostics: Option<Box<SourceDiagnostics>>,
    },
    Overlay {
        path: PathBuf,
        source: std::io::Error,
    },
    Filesystem {
        package: Box<PackageIdentity>,
        error: Box<PackageLoadError>,
    },
    Import {
        module: Box<ModuleIdentity>,
        specifier: String,
        origin: ByteSpan,
        code: &'static str,
        reason: String,
        /// Points at the specifier when the import itself is wrong.
        diagnostics: Option<Box<SourceDiagnostics>>,
    },
    DuplicatePhysicalModule {
        first: Box<ModuleIdentity>,
        second: Box<ModuleIdentity>,
        canonical_path: PathBuf,
    },
    DuplicateLogicalModule {
        first: Box<ModuleIdentity>,
        second: Box<ModuleIdentity>,
        first_path: PathBuf,
        second_path: PathBuf,
    },
    /// Source modules that import each other, in import order. The last one
    /// imports the first.
    ImportCycle {
        modules: Vec<ModuleIdentity>,
        diagnostics: Box<SourceDiagnostics>,
    },
    Graph(Box<ModuleGraphError<ModuleIdentity>>),
}

impl LocalProjectLoadError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Packages(error) => error.code(),
            Self::Export { .. } => "SES-K0101",
            Self::Overlay { .. } => "SES-K0001",
            Self::Filesystem { error, .. } => error.code(),
            Self::Import { code, .. } => code,
            Self::ImportCycle { .. } => "SES-N0103",
            _ => "SES-K0001",
        }
    }

    /// The diagnostics of an error that points into a source module or a
    /// manifest.
    pub fn diagnostics(&self) -> Option<&SourceDiagnostics> {
        match self {
            Self::ImportCycle { diagnostics, .. } => Some(diagnostics),
            Self::Import { diagnostics, .. } | Self::Export { diagnostics, .. } => {
                diagnostics.as_deref()
            }
            Self::Packages(error) => error.diagnostics(),
            _ => None,
        }
    }
}

impl fmt::Display for LocalProjectLoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Packages(error) => error.fmt(formatter),
            Self::MissingRunEntry { package } => write!(
                formatter,
                "root package `{}` has no [run] entry",
                package.name().as_str()
            ),
            Self::Export {
                package,
                key,
                error,
                ..
            } => write!(
                formatter,
                "package `{}` export `{key}`: {error}",
                package.name().as_str()
            ),
            Self::Overlay { path, source } => write!(
                formatter,
                "failed to read in-memory overlay `{}`: {source}",
                path.display()
            ),
            Self::Filesystem { package, error } => {
                write!(formatter, "package `{}`: {error}", package.name().as_str())
            }
            Self::Import {
                module,
                specifier,
                reason,
                ..
            } => write!(
                formatter,
                "module `{}::{}` cannot resolve import `{specifier}`: {reason}",
                module.package().name().as_str(),
                module.path().as_str()
            ),
            Self::DuplicatePhysicalModule {
                first,
                second,
                canonical_path,
            } => write!(
                formatter,
                "modules `{}::{}` and `{}::{}` resolve to the same file `{}`",
                first.package().name().as_str(),
                first.path().as_str(),
                second.package().name().as_str(),
                second.path().as_str(),
                canonical_path.display()
            ),
            Self::ImportCycle { modules, .. } => write!(
                formatter,
                "modules import each other in a cycle: {}",
                super::cycle::cycle_path(modules)
            ),
            Self::Graph(error) => write!(formatter, "invalid source module graph: {error:?}"),
            Self::DuplicateLogicalModule {
                first,
                second,
                first_path,
                second_path,
            } => {
                write!(
                formatter,
                "modules from {:?} root `{}` and {:?} root `{}` share logical module identity `{}`",
                first.root(), first_path.display(), second.root(), second_path.display(),
                crate::logical_module_id(first)
            )
            }
        }
    }
}

impl std::error::Error for LocalProjectLoadError {}
