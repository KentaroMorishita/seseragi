use super::*;
use seseragi_lowering::{CoreForeignMember, SourceSpan};

// A `foreign` member runs on the native target only through a native bridge.
// Without one, a member that the program uses is refused at its declaration,
// where the bridge has to be supplied; members nobody uses need no bridge.

fn find<'m>(members: &'m [CoreForeignMember], symbol: &str) -> Option<(&'m str, &'m SourceSpan)> {
    members.iter().find_map(|member| match member {
        CoreForeignMember::Function {
            symbol: candidate,
            name,
            origin,
            ..
        }
        | CoreForeignMember::Value {
            symbol: candidate,
            name,
            origin,
            ..
        }
        | CoreForeignMember::OpaqueType {
            symbol: candidate,
            name,
            origin,
            ..
        } if candidate == symbol => Some((name.as_str(), origin)),
        CoreForeignMember::Namespace {
            symbol: candidate,
            name,
            origin,
            members,
            ..
        } => {
            if candidate == symbol {
                Some((name.as_str(), origin))
            } else {
                find(members, symbol)
            }
        }
        _ => None,
    })
}

/// The symbols of every member of `members`, namespaces included.
pub(crate) fn member_symbols(members: &[CoreForeignMember], symbols: &mut Vec<String>) {
    for member in members {
        match member {
            CoreForeignMember::Function { symbol, .. }
            | CoreForeignMember::Value { symbol, .. }
            | CoreForeignMember::OpaqueType { symbol, .. } => symbols.push(symbol.clone()),
            CoreForeignMember::Namespace {
                symbol, members, ..
            } => {
                symbols.push(symbol.clone());
                member_symbols(members, symbols);
            }
        }
    }
}

impl Backend<'_> {
    /// The error for a use of a `foreign` member, when `symbol` is one.
    pub(super) fn foreign_member_error(&self, symbol: &str) -> Option<RustBackendError> {
        self.module.foreign_modules.iter().find_map(|block| {
            let (name, origin) = find(&block.members, symbol)?;
            let owner = self
                .owners
                .get(symbol)
                .map(String::as_str)
                .unwrap_or(&self.module.module);
            Some(crate::project::at(
                &format!(
                    "Rust backend: foreign member `{name}` from {:?} has no native bridge",
                    block.specifier
                ),
                origin,
                owner,
            ))
        })
    }
}
