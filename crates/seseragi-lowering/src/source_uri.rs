/// The URI that source maps and diagnostics give for a module. It has the form
/// `seseragi://<package>/<module>`, without the package version that the
/// module name `<package>@<version>::<module>` has.
pub fn source_uri(module: &str) -> String {
    match module.split_once("::") {
        Some((package, path)) => {
            let package = package.split_once('@').map_or(package, |(name, _)| name);
            format!("seseragi://{package}/{path}")
        }
        None => format!("seseragi://{module}"),
    }
}

#[cfg(test)]
mod tests {
    use super::source_uri;

    #[test]
    fn names_the_package_and_the_module_without_the_version() {
        for (module, uri) in [
            ("fixture/diag@0.0.0::main", "seseragi://fixture/diag/main"),
            ("fixture/diag@0.0.0::a/b", "seseragi://fixture/diag/a/b"),
            ("fixture/diag::main", "seseragi://fixture/diag/main"),
            ("single-file/main", "seseragi://single-file/main"),
        ] {
            assert_eq!(source_uri(module), uri);
        }
    }
}
