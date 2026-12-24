//! The Rust types of the values that cross to a Rust host (spec 11.14), and
//! their conversions.

use super::native::rust_name;
use super::*;

/// The declared types that the signatures of the exported functions name.
pub(super) struct NativeTypes<'a> {
    definitions: BTreeMap<&'a str, &'a HostTypeDefinition>,
    /// The Rust name of each type, by its Seseragi identity.
    names: BTreeMap<&'a str, String>,
}

/// Where a type is written.
#[derive(Clone, Copy)]
enum Place<'a> {
    /// A signature in the root module of the crate.
    Signature,
    /// The definition of this type, in the module `types`.
    Definition(&'a str),
}

const BOUNDARY: &str = "only Unit, Bool, Int, Float, Char, String, Bytes, structs and ADTs, and the Arrays, Maybes, Eithers and tuples of them can";

impl<'a> NativeTypes<'a> {
    pub(super) fn new(interface: &'a HostInterface) -> Self {
        let definitions: BTreeMap<_, _> = interface
            .types
            .iter()
            .map(|definition| (definition.name.as_str(), definition))
            .collect();
        let mut reached = BTreeSet::new();
        let mut waiting = Vec::new();
        for function in &interface.functions {
            for ty in function
                .parameters
                .iter()
                .map(|parameter| &parameter.ty)
                .chain([&function.success, &function.failure])
            {
                named(ty, true, &mut waiting);
            }
        }
        while let Some(name) = waiting.pop() {
            if let Some(definition) = definitions.get(name) {
                if reached.insert(name) {
                    shape_names(&definition.shape, true, &mut waiting);
                }
            }
        }
        let mut used = BTreeSet::new();
        let names = reached
            .into_iter()
            .map(|name| {
                let short = name.rsplit("::").next().unwrap_or(name);
                (name, rust_name(short, &mut used))
            })
            .collect();
        Self { definitions, names }
    }

    /// The Rust type of a parameter or result.
    pub(super) fn signature(&self, ty: &HostType) -> Result<String, String> {
        self.rust_type(ty, Place::Signature, true)
    }

    /// The module `types`, or nothing when no function names a declared type.
    pub(super) fn module(&self) -> Result<String, String> {
        if self.names.is_empty() {
            return Ok(String::new());
        }
        let mut output = String::from(
            "\n/// The types of the program that its functions take and give.\n#[allow(non_snake_case, clippy::all)]\npub mod types {\n",
        );
        for (symbol, name) in &self.names {
            let definition = self.definitions[symbol];
            output.push_str(
                &self
                    .definition(symbol, name, definition)
                    .map_err(|reason| format!("in the type `{symbol}`, {reason}"))?,
            );
        }
        output.push_str("}\n");
        Ok(output)
    }

    /// Whether `from` leads back to `to`. Arrays are on the heap, so they end
    /// the search unless `arrays`.
    fn reaches(&self, from: &str, to: &str, arrays: bool) -> bool {
        let mut seen = BTreeSet::new();
        let mut waiting = vec![from];
        while let Some(name) = waiting.pop() {
            if name == to {
                return true;
            }
            if let (true, Some(definition)) = (seen.insert(name), self.definitions.get(name)) {
                shape_names(&definition.shape, arrays, &mut waiting);
            }
        }
        false
    }

    /// `direct` is false below an Array, where a type may contain itself.
    fn rust_type(&self, ty: &HostType, place: Place, direct: bool) -> Result<String, String> {
        // A definition stands among the program's names, such as `Result`.
        let std = |path: &str, name: &str| match place {
            Place::Signature => name.to_owned(),
            Place::Definition(_) => format!("::std::{path}::{name}"),
        };
        let (name, arguments) = match ty {
            HostType::Named { name, arguments } => (name.as_str(), arguments.as_slice()),
            HostType::Parameter { name, arguments } if arguments.is_empty() => {
                return Ok(name.clone())
            }
            HostType::Tuple { elements } => {
                let elements = elements
                    .iter()
                    .map(|element| self.rust_type(element, place, direct))
                    .collect::<Result<Vec<_>, _>>()?;
                if elements.len() > 12 {
                    return Err("a tuple of more than 12 values cannot cross the boundary".into());
                }
                return Ok(format!("({})", elements.join(", ")));
            }
            HostType::Record { .. } => {
                return Err(
                    "a record cannot cross the boundary, because Rust has no type for it; declare it as a struct"
                        .into(),
                )
            }
            HostType::Function { .. } => {
                return Err(format!("a function cannot cross the boundary; {BOUNDARY}"))
            }
            _ => return Err(format!("the type cannot cross the boundary; {BOUNDARY}")),
        };
        let argument = |index: usize, direct| self.rust_type(&arguments[index], place, direct);
        Ok(match (name, arguments.len()) {
            ("std/prelude::Unit", 0) => "()".into(),
            ("std/prelude::Bool", 0) => "bool".into(),
            ("std/prelude::Int", 0) => "i64".into(),
            ("std/prelude::Float", 0) => "f64".into(),
            ("std/prelude::Char", 0) => "char".into(),
            ("std/prelude::String", 0) => std("string", "String"),
            ("std/bytes::Bytes", 0) => format!("{}<u8>", std("vec", "Vec")),
            ("std/prelude::Array", 1) => format!("{}<{}>", std("vec", "Vec"), argument(0, false)?),
            ("std/prelude::Maybe", 1) => {
                format!("{}<{}>", std("option", "Option"), argument(0, direct)?)
            }
            // `Right` is the success, as in the functions of `std/either`.
            ("std/prelude::Either", 2) => format!(
                "{}<{}, {}>",
                std("result", "Result"),
                argument(1, direct)?,
                argument(0, direct)?
            ),
            _ => {
                let Some(rust) = self.names.get(name) else {
                    return Err(format!(
                        "the type `{name}` cannot cross the boundary; {BOUNDARY}"
                    ));
                };
                if matches!(self.definitions[name].shape, HostShape::Opaque) {
                    return Err(format!(
                        "the type `{name}` cannot cross the boundary, because it is opaque"
                    ));
                }
                let written = arguments
                    .iter()
                    .map(|argument| self.rust_type(argument, place, direct))
                    .collect::<Result<Vec<_>, _>>()?;
                let written = if written.is_empty() {
                    String::new()
                } else {
                    format!("<{}>", written.join(", "))
                };
                match place {
                    Place::Signature => format!("types::{rust}{written}"),
                    Place::Definition(owner) => {
                        if arguments.iter().any(grows) && self.reaches(name, owner, true) {
                            return Err(format!(
                                "`{name}` contains itself with other type arguments, which Rust cannot express"
                            ));
                        }
                        let path = format!("crate::types::{rust}{written}");
                        if direct && self.reaches(name, owner, false) {
                            format!("::std::boxed::Box<{path}>")
                        } else {
                            path
                        }
                    }
                }
            }
        })
    }

    fn definition(
        &self,
        symbol: &str,
        name: &str,
        definition: &HostTypeDefinition,
    ) -> Result<String, String> {
        let place = Place::Definition(symbol);
        for parameter in &definition.type_parameters {
            if parameter.arity > 0 {
                return Err(format!(
                    "the type parameter `{}` takes type arguments, which Rust cannot express",
                    parameter.name
                ));
            }
            if !self.uses(symbol, &definition.shape, &parameter.name) {
                return Err(format!(
                    "no value has the type parameter `{}`, which Rust refuses",
                    parameter.name
                ));
            }
        }
        let list = |bound: &str| {
            let parameters = definition
                .type_parameters
                .iter()
                .map(|parameter| format!("{}{bound}", parameter.name))
                .collect::<Vec<_>>();
            if parameters.is_empty() {
                String::new()
            } else {
                format!("<{}>", parameters.join(", "))
            }
        };
        let (plain, bounded) = (list(""), list(": crate::runtime::HostValue"));
        let mut check = String::new();
        let (declaration, into, from) = match &definition.shape {
            HostShape::Opaque => return Err("it is opaque".into()),
            HostShape::Struct { fields } => {
                let fields = self.fields(fields, place)?;
                for field in &fields {
                    check.push_str(&field.check(&format!("&self.{}", field.rust)));
                }
                (
                    format!(
                        "pub struct {name}{plain} {{\n{}    }}",
                        fields
                            .iter()
                            .map(|field| format!("        pub {}: {},\n", field.rust, field.ty))
                            .collect::<String>()
                    ),
                    format!(
                        "let Self {{ {} }} = self;\n            {}",
                        patterns(&fields),
                        into_record(&fields)
                    ),
                    format!(
                        "let fields = crate::runtime::host_fields(&value);\n            Self {{ {} }}",
                        from_record(&fields)
                    ),
                )
            }
            HostShape::Newtype { variants } => {
                let [HostVariant {
                    symbol,
                    payload: Some(payload),
                    ..
                }] = variants.as_slice()
                else {
                    return Err("its value is unavailable".into());
                };
                let payload = self.rust_type(payload, place, true)?;
                let tag = quoted(symbol);
                check.push_str("            crate::runtime::HostValue::check(&self.0, path)?;\n");
                (
                    format!("pub struct {name}{plain}(pub {payload});"),
                    format!("crate::runtime::V::adt({tag}, crate::runtime::HostValue::into_value(self.0))"),
                    format!(
                        "match crate::runtime::host_variant(&value) {{\n                ({tag}, value) => Self(crate::runtime::HostValue::from_value(value.clone())),\n                _ => crate::runtime::host_type_mismatch({}),\n            }}",
                        quoted(symbol)
                    ),
                )
            }
            HostShape::Adt { variants } => {
                let mut used = BTreeSet::new();
                let mut declared = String::new();
                let (mut into, mut from) = (String::new(), String::new());
                check.push_str("            match self {\n");
                for variant in variants {
                    let rust = rust_name(&variant.name, &mut used);
                    let tag = quoted(&variant.symbol);
                    match &variant.payload {
                        None => {
                            declared.push_str(&format!("        {rust},\n"));
                            check.push_str(&format!("                Self::{rust} => {{}}\n"));
                            into.push_str(&format!(
                                "                Self::{rust} => crate::runtime::V::adt({tag}, crate::runtime::V::Unit),\n"
                            ));
                            from.push_str(&format!(
                                "                ({tag}, _) => Self::{rust},\n"
                            ));
                        }
                        Some(HostType::Record {
                            closed: true,
                            fields,
                        }) => {
                            let fields = self.fields(fields, place)?;
                            declared.push_str(&format!(
                                "        {rust} {{\n{}        }},\n",
                                fields
                                    .iter()
                                    .map(|field| format!(
                                        "            {}: {},\n",
                                        field.rust, field.ty
                                    ))
                                    .collect::<String>()
                            ));
                            let names = patterns(&fields);
                            check.push_str(&format!(
                                "                Self::{rust} {{ {names} }} => {{\n{}                }}\n",
                                fields
                                    .iter()
                                    .map(|field| field.check(&field.local))
                                    .collect::<String>()
                            ));
                            into.push_str(&format!(
                                "                Self::{rust} {{ {names} }} => crate::runtime::V::adt({tag}, {}),\n",
                                into_record(&fields)
                            ));
                            from.push_str(&format!(
                                "                ({tag}, value) => {{\n                    let fields = crate::runtime::host_fields(value);\n                    Self::{rust} {{ {} }}\n                }}\n",
                                from_record(&fields)
                            ));
                        }
                        Some(payload) => {
                            let ty = self.rust_type(payload, place, true)?;
                            declared.push_str(&format!("        {rust}({ty}),\n"));
                            check.push_str(&format!(
                                "                Self::{rust}(value) => crate::runtime::HostValue::check(value, path)?,\n"
                            ));
                            into.push_str(&format!(
                                "                Self::{rust}(value) => crate::runtime::V::adt({tag}, crate::runtime::HostValue::into_value(value)),\n"
                            ));
                            from.push_str(&format!(
                                "                ({tag}, value) => Self::{rust}(crate::runtime::HostValue::from_value(value.clone())),\n"
                            ));
                        }
                    }
                }
                check.push_str("            }\n");
                (
                    format!("pub enum {name}{plain} {{\n{declared}    }}"),
                    format!("match self {{\n{into}            }}"),
                    format!(
                        "match crate::runtime::host_variant(&value) {{\n{from}                _ => crate::runtime::host_type_mismatch({}),\n            }}",
                        quoted(symbol)
                    ),
                )
            }
        };
        Ok(format!(
            "\n    /// `{symbol}`\n    #[derive(Clone, Debug, PartialEq)]\n    {declaration}\n\n    impl{bounded} crate::runtime::HostValue for {name}{plain} {{\n        #[allow(unused_variables)]\n        fn check(&self, path: &crate::runtime::HostPath) -> ::std::result::Result<(), crate::runtime::HostInvokeError> {{\n{check}            ::std::result::Result::Ok(())\n        }}\n        fn into_value(self) -> crate::runtime::V {{\n            {into}\n        }}\n        fn from_value(value: crate::runtime::V) -> Self {{\n            {from}\n        }}\n    }}\n"
        ))
    }

    fn fields(&self, fields: &[HostField], place: Place) -> Result<Vec<Field>, String> {
        let mut used = BTreeSet::new();
        fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let ty = self
                    .rust_type(&field.ty, place, true)
                    .map_err(|reason| format!("the field `{}`: {reason}", field.name))?;
                Ok(Field {
                    rust: rust_name(&field.name, &mut used),
                    local: format!("field_{index}"),
                    ty: if field.optional {
                        format!("::std::option::Option<{ty}>")
                    } else {
                        ty
                    },
                    name: field.name.clone(),
                    optional: field.optional,
                })
            })
            .collect()
    }

    /// Whether a value of `shape` can hold one of the type `parameter`. A
    /// type that only passes it on to itself never does.
    fn uses(&self, owner: &str, shape: &HostShape, parameter: &str) -> bool {
        fn uses(types: &NativeTypes, owner: &str, ty: &HostType, parameter: &str) -> bool {
            match ty {
                HostType::Parameter { name, .. } => name == parameter,
                HostType::Named { name, arguments } => {
                    !(types.names.contains_key(name.as_str()) && types.reaches(name, owner, true))
                        && arguments.iter().any(|ty| uses(types, owner, ty, parameter))
                }
                HostType::Tuple { elements } => {
                    elements.iter().any(|ty| uses(types, owner, ty, parameter))
                }
                HostType::Record { fields, .. } => fields
                    .iter()
                    .any(|field| uses(types, owner, &field.ty, parameter)),
                // Refused with its own reason.
                _ => true,
            }
        }
        shape_types(shape)
            .into_iter()
            .any(|ty| uses(self, owner, ty, parameter))
    }
}

struct Field {
    name: String,
    rust: String,
    /// The name a pattern binds the field to.
    local: String,
    ty: String,
    optional: bool,
}

impl Field {
    fn check(&self, value: &str) -> String {
        format!(
            "            crate::runtime::HostValue::check({value}, &path.field({}))?;\n",
            quoted(&self.name)
        )
    }
}

fn patterns(fields: &[Field]) -> String {
    fields
        .iter()
        .map(|field| format!("{}: {}", field.rust, field.local))
        .collect::<Vec<_>>()
        .join(", ")
}

fn into_record(fields: &[Field]) -> String {
    let values = fields
        .iter()
        .map(|field| {
            let (name, local) = (quoted(&field.name), &field.local);
            if field.optional {
                format!("{local}.map(|value| ({name}, crate::runtime::HostValue::into_value(value)))")
            } else {
                format!("::std::option::Option::Some(({name}, crate::runtime::HostValue::into_value({local})))")
            }
        })
        .collect::<Vec<_>>();
    format!("crate::runtime::host_record([{}])", values.join(", "))
}

fn from_record(fields: &[Field]) -> String {
    fields
        .iter()
        .map(|field| {
            let read = if field.optional {
                "host_optional_field"
            } else {
                "host_field"
            };
            format!(
                "{}: crate::runtime::{read}(fields, {})",
                field.rust,
                quoted(&field.name)
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn shape_types(shape: &HostShape) -> Vec<&HostType> {
    match shape {
        HostShape::Struct { fields } => fields.iter().map(|field| &field.ty).collect(),
        HostShape::Adt { variants } | HostShape::Newtype { variants } => variants
            .iter()
            .filter_map(|variant| variant.payload.as_ref())
            .collect(),
        HostShape::Opaque => Vec::new(),
    }
}

fn shape_names<'a>(shape: &'a HostShape, arrays: bool, names: &mut Vec<&'a str>) {
    for ty in shape_types(shape) {
        named(ty, arrays, names);
    }
}

/// Adds the types that `ty` names, those in an Array only if `arrays`.
fn named<'a>(ty: &'a HostType, arrays: bool, names: &mut Vec<&'a str>) {
    match ty {
        HostType::Named { name, arguments } => {
            names.push(name);
            if arrays || name != "std/prelude::Array" {
                for argument in arguments {
                    named(argument, arrays, names);
                }
            }
        }
        HostType::Tuple { elements } => {
            for element in elements {
                named(element, arrays, names);
            }
        }
        HostType::Record { fields, .. } => {
            for field in fields {
                named(&field.ty, arrays, names);
            }
        }
        _ => {}
    }
}

/// Whether a type argument wraps a type parameter, so that each level of a
/// type that contains itself would need a new Rust type.
fn grows(argument: &HostType) -> bool {
    fn holds(ty: &HostType) -> bool {
        match ty {
            HostType::Parameter { .. } => true,
            HostType::Named { arguments, .. } => arguments.iter().any(holds),
            HostType::Tuple { elements } => elements.iter().any(holds),
            _ => false,
        }
    }
    !matches!(argument, HostType::Parameter { .. }) && holds(argument)
}
