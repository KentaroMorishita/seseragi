use crate::{
    LocalPackageGraphError, ModuleGraphError, ModuleIdentity, PackageIdentity, PackageLoadError,
};
use seseragi_syntax::{ByteSpan, DiagnosticArtifact};
use std::fmt;
use std::path::PathBuf;

/// Diagnostics of one source module, with the text their ranges refer to.
#[derive(Debug)]
pub struct SourceDiagnostics {
    pub source: String,
    pub artifact: DiagnosticArtifact,
}

#[derive(Debug)]
pub enum LocalProjectLoadError {
    Packages(LocalPackageGraphError),
    MissingRunEntry {
        package: Box<PackageIdentity>,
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
            Self::Overlay { .. } => "SES-K0001",
            Self::Filesystem { error, .. } => error.code(),
            Self::Import { code, .. } => code,
            Self::ImportCycle { .. } => "SES-N0103",
            _ => "SES-K0001",
        }
    }

    /// The diagnostics of an error that points into a source module.
    pub fn diagnostics(&self) -> Option<&SourceDiagnostics> {
        match self {
            Self::ImportCycle { diagnostics, .. } => Some(diagnostics),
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
