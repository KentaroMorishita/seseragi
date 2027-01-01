use crate::{
    resolve_module_import, source_import::resolve_public_self_import, ImportSpecifier,
    LocalPackageGraph, ModuleIdentity, ModuleImportResolution, ModuleRoot, SourceImportError,
};

pub(super) fn resolve_import(
    packages: &LocalPackageGraph,
    current: &ModuleIdentity,
    specifier: &str,
) -> Result<ResolvedImport, ImportFailure> {
    let resolved = resolve_module_import(current.root(), current.path(), specifier);
    let (package, root, path) = match resolved {
        Ok(ModuleImportResolution::Local { root, path }) => (current.package().clone(), root, path),
        Ok(ModuleImportResolution::Standard) => return Ok(ResolvedImport::Standard),
        Err(SourceImportError::Unsupported(ImportSpecifier::Package(_))) => {
            let package = packages
                .package(current.package())
                .expect("current package belongs to graph");
            if let Some(path) =
                resolve_public_self_import(package.manifest(), current.root(), specifier)
            {
                let path = path.map_err(|reason| ImportFailure::new("SES-N0104", reason))?;
                return Ok(ResolvedImport::Module(ModuleIdentity::new(
                    current.package().clone(),
                    ModuleRoot::Source,
                    path,
                )));
            }
            let resolved = packages
                .resolve_package_import(current.package(), specifier)
                .map_err(|error| ImportFailure::new(error.code(), error.to_string()))?;
            (
                resolved.package().clone(),
                ModuleRoot::Source,
                resolved.module().clone(),
            )
        }
        Err(SourceImportError::Unsupported(ImportSpecifier::Standard(_)))
        | Err(SourceImportError::Unsupported(ImportSpecifier::Generated(_))) => unreachable!(),
        Err(SourceImportError::Unsupported(ImportSpecifier::Relative(_)))
        | Err(SourceImportError::Unsupported(ImportSpecifier::SelfPackage(_))) => unreachable!(),
        Err(SourceImportError::Invalid(reason)) => {
            return Err(ImportFailure::new("SES-N0104", reason));
        }
    };
    Ok(ResolvedImport::Module(ModuleIdentity::new(
        package, root, path,
    )))
}

pub(super) enum ResolvedImport {
    Standard,
    Module(ModuleIdentity),
}

pub(super) struct ImportFailure {
    pub(super) code: &'static str,
    pub(super) reason: String,
}

impl ImportFailure {
    fn new(code: &'static str, reason: impl Into<String>) -> Self {
        Self {
            code,
            reason: reason.into(),
        }
    }
}
