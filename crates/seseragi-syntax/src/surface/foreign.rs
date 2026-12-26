use super::{
    signatures::Signature, ByteSpan, ForeignCallKind, ForeignCallMode, ForeignRelease,
    ForeignReleaseHost, SurfaceDecl, SurfaceForeignMember, SurfaceForeignModule, SurfaceParser,
    TypeRef, Visibility,
};
use crate::token::TokenKind;

impl SurfaceParser<'_> {
    pub(super) fn parse_foreign_modules(&self) -> Vec<SurfaceForeignModule> {
        let starts = self.top_level_declaration_starts();
        starts
            .iter()
            .enumerate()
            .filter_map(|(position, start)| {
                let end = starts
                    .get(position + 1)
                    .copied()
                    .unwrap_or(self.non_eof_token_count);
                self.parse_foreign_module(*start, end)
            })
            .collect()
    }

    fn parse_foreign_module(&self, start: usize, end: usize) -> Option<SurfaceForeignModule> {
        let first = self.next_significant_token(start, end)?;
        let (visibility, foreign) = if self.kind_at(first) == Some(TokenKind::KeywordPub) {
            (
                Visibility::Public,
                self.next_significant_token(first + 1, end)?,
            )
        } else {
            (Visibility::Private, first)
        };
        if self.raw_at(foreign) != Some("foreign") {
            return None;
        }
        let language = self.next_significant_token(foreign + 1, end)?;
        if self.kind_at(language) != Some(TokenKind::LiteralString) {
            return None;
        }
        let from = self.next_significant_token(language + 1, end)?;
        if self.raw_at(from) != Some("from") {
            return None;
        }
        let specifier = self.next_significant_token(from + 1, end)?;
        if self.kind_at(specifier) != Some(TokenKind::LiteralString) {
            return None;
        }
        let open = self.next_significant_token(specifier + 1, end)?;
        if self.kind_at(open) != Some(TokenKind::PunctuationBraceLeft) {
            return None;
        }
        let close = self.find_matching_brace(open, end)?;
        Some(SurfaceForeignModule {
            visibility,
            language: super::unquote(self.raw_at(language)?),
            specifier: super::unquote(self.raw_at(specifier)?),
            members: self.parse_foreign_members(open + 1, close),
            span: ByteSpan {
                start: self.tokens.get(start)?.start,
                end: self.tokens.get(close)?.end,
            },
        })
    }

    fn parse_foreign_members(&self, start: usize, end: usize) -> Vec<SurfaceForeignMember> {
        let at = self
            .byte_span(start)
            .unwrap_or(ByteSpan { start: 0, end: 0 });
        let Some(_frame) = crate::resource::enter(at) else {
            return vec![];
        };
        let starts = self.foreign_member_starts(start, end);
        starts
            .iter()
            .enumerate()
            .filter_map(|(position, member_start)| {
                let member_end = starts.get(position + 1).copied().unwrap_or(end);
                self.parse_foreign_member(*member_start, member_end)
            })
            .collect()
    }

    fn foreign_member_starts(&self, start: usize, end: usize) -> Vec<usize> {
        self.declaration_member_starts(start, end, crate::declaration::DeclarationContext::Foreign)
    }

    pub(super) fn parse_foreign_member(
        &self,
        start: usize,
        end: usize,
    ) -> Option<SurfaceForeignMember> {
        let end = self.trim_trailing_semicolons(start, end);
        let prefix = crate::declaration::declaration_prefix_in(
            self.tokens,
            start,
            end,
            crate::declaration::DeclarationContext::Foreign,
        )
        .ok()?;
        let keyword = prefix.keyword;
        if self.raw_at(keyword) == Some("namespace") {
            let name_index = self.next_significant_token(keyword + 1, end)?;
            let name = self.identifier_name_at(name_index)?;
            let next = self.next_significant_token(name_index + 1, end)?;
            let (host_name, open) = if self.kind_at(next) == Some(TokenKind::OperatorEquals) {
                let host = self.next_significant_token(next + 1, end)?;
                if self.kind_at(host) != Some(TokenKind::LiteralString) {
                    return None;
                }
                (
                    super::unquote(self.raw_at(host)?),
                    self.next_significant_token(host + 1, end)?,
                )
            } else {
                (name.clone(), next)
            };
            if self.kind_at(open) != Some(TokenKind::PunctuationBraceLeft) {
                return None;
            }
            let close = self.find_matching_brace(open, end)?;
            self.ends_foreign_member(close + 1, end)?;
            return Some(SurfaceForeignMember::Namespace {
                name,
                name_span: self.byte_span(name_index)?,
                host_name,
                members: self.parse_foreign_members(open + 1, close),
                span: self.declaration_span(start, close + 1)?,
            });
        }
        if self.raw_at(keyword) == Some("opaque") {
            let type_keyword = self.next_significant_token(keyword + 1, end)?;
            if self.raw_at(type_keyword) != Some("type") {
                return None;
            }
            let name_index = self.next_significant_token(type_keyword + 1, end)?;
            let name = self.identifier_name_at(name_index)?;
            let (type_parameters, after_parameters) =
                self.parse_optional_type_parameters(name_index + 1, end);
            self.ends_foreign_member(after_parameters, end)?;
            return Some(SurfaceForeignMember::OpaqueType {
                type_parameters,
                name,
                name_span: self.byte_span(name_index)?,
                span: self.declaration_span(start, end)?,
            });
        }

        let mode = match self.raw_at(keyword) {
            Some("pure") => ForeignCallMode::Pure,
            Some("task") => ForeignCallMode::Task,
            _ => return None,
        };
        let after_mode = self.next_significant_token(keyword + 1, end)?;
        let (call_kind, fn_keyword) = match self.raw_at(after_mode) {
            Some("constructor") => (
                ForeignCallKind::Constructor,
                self.next_significant_token(after_mode + 1, end)?,
            ),
            Some("method") => (
                ForeignCallKind::Method,
                self.next_significant_token(after_mode + 1, end)?,
            ),
            Some("property") => (
                ForeignCallKind::Property,
                self.next_significant_token(after_mode + 1, end)?,
            ),
            _ => (ForeignCallKind::Function, after_mode),
        };
        if mode == ForeignCallMode::Pure
            && call_kind == ForeignCallKind::Function
            && self.raw_at(fn_keyword) == Some("value")
        {
            let name_index = self.next_significant_token(fn_keyword + 1, end)?;
            let name = self.identifier_name_at(name_index)?;
            let colon = self.next_significant_token(name_index + 1, end)?;
            if self.kind_at(colon) != Some(TokenKind::PunctuationColon) {
                return None;
            }
            let equals = self
                .find_significant_token(colon + 1, end, |kind| kind == TokenKind::OperatorEquals);
            let type_end = equals.unwrap_or(end);
            let (type_ref, after_type) = self.parse_type_ref(colon + 1, type_end)?;
            self.ends_foreign_member(after_type, type_end)?;
            let host_name = self.foreign_host_name(equals, end, &name)?;
            return Some(SurfaceForeignMember::Value {
                name,
                name_span: self.byte_span(name_index)?,
                host_name,
                type_ref,
                span: self.declaration_span(start, end)?,
            });
        }
        if self.kind_at(fn_keyword) != Some(TokenKind::KeywordFn) {
            return None;
        }
        let name_index = self.next_significant_token(fn_keyword + 1, end)?;
        let name = self.identifier_name_at(name_index)?;
        let (type_parameters, after_parameters) =
            self.parse_optional_type_parameters(name_index + 1, end);
        let equals = self.find_significant_token(after_parameters, end, |kind| {
            kind == TokenKind::OperatorEquals
        });
        let signature_end = equals.unwrap_or(end);
        let Signature {
            parameters,
            return_type,
            rest_parameter,
            callback_lifetimes,
        } = self.parse_foreign_signature(after_parameters, signature_end)?;
        // A property reads one field of its receiver and takes nothing else.
        // A method has a receiver, which comes before its rest parameter.
        let takes_receiver = match call_kind {
            ForeignCallKind::Property => parameters.len() == 1 && !rest_parameter,
            ForeignCallKind::Method => parameters.len() > usize::from(rest_parameter),
            ForeignCallKind::Function | ForeignCallKind::Constructor => true,
        };
        if !takes_receiver {
            return None;
        }
        let release = equals.and_then(|equals| self.foreign_release(equals, end));
        if release.is_some()
            && (mode != ForeignCallMode::Task || call_kind != ForeignCallKind::Function)
        {
            return None;
        }
        let host_name = match release {
            Some(_) => name.clone(),
            None => self.foreign_host_name(equals, end, &name)?,
        };
        Some(SurfaceForeignMember::Function {
            type_parameters,
            mode,
            call_kind,
            name,
            name_span: self.byte_span(name_index)?,
            host_name,
            parameters,
            rest_parameter,
            callback_lifetimes,
            release,
            return_type,
            span: self.declaration_span(start, end)?,
        })
    }

    /// `release name`, `release name method "host"` or
    /// `release name function "host"` after `=`.
    fn foreign_release(&self, equals: usize, end: usize) -> Option<ForeignRelease> {
        let keyword = self.next_significant_token(equals + 1, end)?;
        if self.raw_at(keyword) != Some("release") {
            return None;
        }
        let target = self.next_significant_token(keyword + 1, end)?;
        let registration = self.identifier_name_at(target)?;
        let host = match self.next_significant_token(target + 1, end) {
            None => ForeignReleaseHost::ReturnedDisposer,
            Some(kind) => {
                let name = self.next_significant_token(kind + 1, end)?;
                if self.kind_at(name) != Some(TokenKind::LiteralString) {
                    return None;
                }
                self.ends_foreign_member(name + 1, end)?;
                let name = super::unquote(self.raw_at(name)?);
                match self.raw_at(kind)? {
                    "method" => ForeignReleaseHost::Method(name),
                    "function" => ForeignReleaseHost::Function(name),
                    _ => return None,
                }
            }
        };
        Some(ForeignRelease {
            registration,
            registration_span: self.byte_span(target)?,
            host,
        })
    }

    /// The host name after `=`, or the member's own name without one. `None`
    /// when what follows `=` is not exactly one string.
    fn foreign_host_name(&self, equals: Option<usize>, end: usize, name: &str) -> Option<String> {
        let Some(equals) = equals else {
            return Some(name.to_owned());
        };
        let host = self.next_significant_token(equals + 1, end)?;
        if self.kind_at(host) != Some(TokenKind::LiteralString) {
            return None;
        }
        self.ends_foreign_member(host + 1, end)?;
        self.raw_at(host).map(super::unquote)
    }

    fn ends_foreign_member(&self, after: usize, end: usize) -> Option<()> {
        self.next_significant_token(after, end)
            .is_none()
            .then_some(())
    }
}

impl SurfaceForeignModule {
    pub(super) fn declarations(&self) -> Vec<SurfaceDecl> {
        self.members
            .iter()
            .flat_map(|member| foreign_member_declarations(member, None, self.visibility))
            .collect()
    }
}

fn foreign_member_declarations(
    member: &SurfaceForeignMember,
    namespace: Option<&str>,
    visibility: Visibility,
) -> Vec<SurfaceDecl> {
    let qualify = |name: &str| match namespace {
        Some(namespace) => format!("{namespace}.{name}"),
        None => name.to_owned(),
    };
    match member {
        SurfaceForeignMember::Function {
            type_parameters,
            mode,
            name,
            name_span,
            parameters,
            return_type,
            span,
            ..
        } => vec![SurfaceDecl::Fn {
            visibility,
            name: qualify(name),
            name_span: *name_span,
            type_parameters: type_parameters.clone(),
            parameters: parameters.clone(),
            return_type: match mode {
                ForeignCallMode::Pure => return_type.clone(),
                ForeignCallMode::Task => task_type(return_type.clone(), *span),
            },
            constraints: Vec::new(),
            body: None,
            span: *span,
        }],
        SurfaceForeignMember::OpaqueType {
            type_parameters,
            name,
            name_span,
            span,
        } => vec![SurfaceDecl::Struct {
            visibility,
            opaque: true,
            name: qualify(name),
            name_span: *name_span,
            type_parameters: type_parameters.clone(),
            deriving: Vec::new(),
            fields: Vec::new(),
            span: *span,
        }],
        SurfaceForeignMember::Value {
            name,
            name_span,
            type_ref,
            span,
            ..
        } => vec![SurfaceDecl::Let {
            visibility,
            pattern: crate::SurfacePattern::Name {
                name: qualify(name),
                name_span: *name_span,
                span: *name_span,
            },
            type_ref: Some(type_ref.clone()),
            body: None,
            span: *span,
        }],
        SurfaceForeignMember::Namespace { name, members, .. } => {
            let qualified = qualify(name);
            members
                .iter()
                .flat_map(|member| {
                    foreign_member_declarations(member, Some(&qualified), visibility)
                })
                .collect()
        }
    }
}

fn task_type(success: TypeRef, span: ByteSpan) -> TypeRef {
    TypeRef::Named {
        name: "Effect".to_owned(),
        arguments: vec![
            TypeRef::Record {
                closed: true,
                fields: Vec::new(),
                span,
            },
            TypeRef::Named {
                name: "Js.Error".to_owned(),
                arguments: Vec::new(),
                span,
            },
            success,
        ],
        span,
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        parse_module_interface, parse_surface_ast, ForeignCallKind, ForeignCallMode, SurfaceDecl,
        SurfaceForeignMember,
    };
    use crate::{CallbackLifetime, ForeignReleaseHost};

    #[test]
    fn parses_typescript_foreign_functions_into_callable_declarations() {
        let module = parse_surface_ast(
            "fixture/main.ssrg",
            concat!(
                "pub foreign \"typescript\" from \"../host/api.mjs\" {\n",
                "  opaque type Handle\n",
                "  pure fn label value: Int -> String\n",
                "  task fn loadCount -> Int = \"load_count\"\n",
                "}\n",
            ),
        );
        assert_eq!(module.foreign_modules.len(), 1);
        assert_eq!(module.foreign_modules[0].specifier, "../host/api.mjs");
        assert!(matches!(
            module.foreign_modules[0].members[2],
            SurfaceForeignMember::Function {
                mode: ForeignCallMode::Task,
                ref host_name,
                ..
            } if host_name == "load_count"
        ));
        assert_eq!(module.declarations.len(), 3);
        let SurfaceDecl::Fn { return_type, .. } = &module.declarations[2] else {
            panic!("expected task function declaration");
        };
        assert!(
            matches!(return_type, crate::TypeRef::Named { name, arguments, .. }
            if name == "Effect" && arguments.len() == 3)
        );
    }

    #[test]
    fn reads_callback_lifetimes_and_release_tasks() {
        let source = concat!(
            "foreign \"typescript\" from \"./host.mjs\" {\n",
            "  opaque type OnRegistration\n",
            "  task fn on name: String -> listener: retained (String -> Unit) -> OnRegistration\n",
            "  task fn off registration: OnRegistration -> Unit = release on\n",
            "  task fn offMethod registration: OnRegistration -> Unit = release on method \"off\"\n",
            "  task fn offExport registration: OnRegistration -> Unit = release on function \"off\"\n",
            "  task fn each visit: until-settled (String -> Unit) -> Unit\n",
            "  pure fn once visit: during-call (String -> Unit) -> Unit\n",
            "  pure fn plain visit: (String -> Unit) -> Unit\n",
            "}\n",
        );
        let module = parse_surface_ast("fixture/main.ssrg", source);
        let functions = module.foreign_modules[0]
            .members
            .iter()
            .filter_map(|member| match member {
                SurfaceForeignMember::Function {
                    callback_lifetimes,
                    release,
                    ..
                } => Some((callback_lifetimes, release)),
                _ => None,
            })
            .collect::<Vec<_>>();
        let lifetimes = functions
            .iter()
            .map(|(lifetimes, _)| {
                lifetimes
                    .iter()
                    .map(|written| {
                        assert_eq!(
                            &source[written.span.start..written.span.end],
                            written.lifetime.keyword()
                        );
                        (written.parameter, written.lifetime)
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            lifetimes,
            [
                vec![(1, CallbackLifetime::Retained)],
                vec![],
                vec![],
                vec![],
                vec![(0, CallbackLifetime::UntilSettled)],
                vec![(0, CallbackLifetime::DuringCall)],
                vec![],
            ]
        );
        let releases = functions
            .iter()
            .filter_map(|(_, release)| release.as_ref())
            .map(|release| {
                assert_eq!(release.registration, "on");
                release.host.clone()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            releases,
            [
                ForeignReleaseHost::ReturnedDisposer,
                ForeignReleaseHost::Method("off".to_owned()),
                ForeignReleaseHost::Function("off".to_owned()),
            ]
        );
    }

    #[test]
    fn rejects_malformed_lifetimes_and_releases() {
        for member in [
            "task fn on listener: until - settled (String -> Unit) -> Unit",
            "task fn on listener: forever (String -> Unit) -> Unit",
            "pure fn off registration: R -> Unit = release on",
            "task method fn off registration: R -> Unit = release on",
            "task fn off registration: R -> Unit = release",
            "task fn off registration: R -> Unit = release on method",
            "task fn off registration: R -> Unit = release on member \"off\"",
        ] {
            let source = format!("foreign \"typescript\" from \"./host.mjs\" {{\n  {member}\n}}\n");
            let diagnostics = crate::parse_diagnostics("fixture/main.ssrg", &source).diagnostics;
            assert!(!diagnostics.is_empty(), "{member}");
        }
    }

    #[test]
    fn preserves_call_kinds_and_nested_namespace_exports() {
        let source = concat!(
            "pub foreign \"typescript\" from \"client\" {\n",
            "  opaque type Client\n",
            "  task constructor fn open url: String -> Client = \"Client\"\n",
            "  task method fn query self: Client -> sql: String -> String\n",
            "  pure property fn name self: Client -> String\n",
            "  namespace metrics = \"Metrics\" {\n",
            "    task fn count values: Array<Float> -> Float\n",
            "    namespace format = \"Format\" {\n",
            "      task fn label value: Float -> String\n",
            "    }\n",
            "  }\n",
            "}\n",
        );
        let module = parse_surface_ast("fixture/main.ssrg", source);
        assert!(matches!(
            module.foreign_modules[0].members[1],
            SurfaceForeignMember::Function {
                call_kind: ForeignCallKind::Constructor,
                ..
            }
        ));
        assert!(matches!(
            module.foreign_modules[0].members[2],
            SurfaceForeignMember::Function {
                call_kind: ForeignCallKind::Method,
                ..
            }
        ));
        assert!(matches!(
            module.foreign_modules[0].members[3],
            SurfaceForeignMember::Function {
                call_kind: ForeignCallKind::Property,
                ..
            }
        ));
        assert!(module.declarations.iter().any(
            |declaration| matches!(declaration, SurfaceDecl::Fn { name, .. } if name == "metrics.format.label")
        ));

        let interface = parse_module_interface("fixture/main.ssrg", source);
        assert!(interface
            .exports
            .iter()
            .any(|export| export.name == "metrics.count"));
        assert!(interface
            .exports
            .iter()
            .any(|export| export.name == "metrics.format.label"));
    }

    fn rest_parameters(member: &str) -> Option<(Vec<String>, bool)> {
        let source = format!(
            "foreign \"typescript\" from \"./lib.js\" {{\n  opaque type Box\n  {member}\n}}\n"
        );
        let module = parse_surface_ast("fixture/main.ssrg", &source);
        module.foreign_modules[0]
            .members
            .iter()
            .find_map(|member| match member {
                SurfaceForeignMember::Function {
                    parameters,
                    rest_parameter,
                    ..
                } => Some((
                    parameters
                        .iter()
                        .map(|parameter| parameter.name.clone())
                        .collect(),
                    *rest_parameter,
                )),
                _ => None,
            })
    }

    #[test]
    fn a_foreign_call_ends_with_at_most_one_rest_parameter() {
        let names = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        assert_eq!(
            rest_parameters("pure fn join separator: String -> ...parts: Array<String> -> String"),
            Some((names(&["separator", "parts"]), true))
        );
        assert_eq!(
            rest_parameters("pure fn max ...values: Array<Float> -> Float"),
            Some((names(&["values"]), true))
        );
        assert_eq!(
            rest_parameters("task method fn push self: Box -> ...items: Array<Int> -> Int"),
            Some((names(&["self", "items"]), true))
        );
        assert_eq!(
            rest_parameters("pure constructor fn make ...items: Array<Int> -> Box = \"Box\""),
            Some((names(&["items"]), true))
        );
        assert_eq!(
            rest_parameters("pure fn label value: Int -> String"),
            Some((names(&["value"]), false))
        );
        for member in [
            "pure fn a ...xs: Array<Int> -> y: Int -> Int",
            "pure fn b x: Int -> ...xs: Array<Int> -> ...ys: Array<Int> -> Int",
            "pure property fn c self: Box -> ...xs: Array<Int> -> Int",
            "pure method fn d ...xs: Array<Int> -> Int",
        ] {
            assert_eq!(rest_parameters(member), None, "{member}");
        }
    }
}
