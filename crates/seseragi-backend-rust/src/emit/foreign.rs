use super::*;
use seseragi_lowering::{CoreForeignMember, CoreForeignModule, SourceSpan};
use seseragi_syntax::ForeignCallMode;

// A `foreign` member runs on the native target only through a native bridge
// (spec 7.16). Without one, a member that the program uses is refused at its
// declaration, where the bridge has to be supplied; members nobody uses need
// no bridge. A bridge is a Rust function that returns a
// `seseragi_provider_abi::Provider`; each function of the block is one of its
// one-shot operations.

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

/// The top-level functions of a block, which its bridge can register:
/// plain functions, constructors, methods, and properties. A bridge takes
/// a method's or property's receiver as its first argument.
fn functions(block: &CoreForeignModule) -> impl Iterator<Item = &String> {
    block.members.iter().filter_map(|member| match member {
        CoreForeignMember::Function { name, .. } => Some(name),
        _ => None,
    })
}

/// The opaque types of a block without type parameters, whose values a
/// bridge passes as handles.
fn handle_types(block: &CoreForeignModule) -> impl Iterator<Item = &String> {
    fn collect<'m>(members: &'m [CoreForeignMember], found: &mut Vec<&'m String>) {
        for member in members {
            match member {
                CoreForeignMember::OpaqueType {
                    type_parameters,
                    symbol,
                    ..
                } if type_parameters.is_empty() => found.push(symbol),
                CoreForeignMember::Namespace { members, .. } => collect(members, found),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    collect(&block.members, &mut found);
    found.into_iter()
}

/// The program's uses of one bridged `foreign` block.
pub(super) struct ForeignUse {
    bridge: crate::NativeForeignBridge,
    specifier: String,
    /// Every function the bridge may register.
    operations: BTreeSet<String>,
    /// The glue of each function the program uses, by name.
    used: BTreeMap<String, String>,
}

/// How a value of a supported type crosses a bridge, as the glue's `Shape`.
/// `handle` names the opaque type of the bridge that a type denotes, if any.
fn shape(type_ref: &CoreType, handle: &dyn Fn(&CoreType) -> Option<String>) -> Option<String> {
    if let Some(symbol) = handle(type_ref) {
        return Some(format!("Shape::Handle({symbol:?})"));
    }
    let (name, arguments) = match type_ref {
        CoreType::Named { name, arguments } => (name.as_str(), arguments),
        CoreType::ExternalNamed {
            canonical,
            arguments,
            ..
        } => (canonical.strip_prefix("std/prelude::")?, arguments),
        CoreType::Tuple { elements } if elements.is_empty() => return Some("Shape::Unit".into()),
        _ => return None,
    };
    match (name, arguments.as_slice()) {
        ("Unit", []) => Some("Shape::Unit".into()),
        ("Bool", []) => Some("Shape::Bool".into()),
        ("Int", []) => Some("Shape::Int".into()),
        ("Float", []) => Some("Shape::Float".into()),
        ("String", []) => Some("Shape::String".into()),
        ("Bytes", []) => Some("Shape::Bytes".into()),
        ("Array", [element]) => Some(format!("Shape::Array(&{})", shape(element, handle)?)),
        _ => None,
    }
}

fn module_name(owner: &str, specifier: &str) -> String {
    id(&format!("\0foreign\0{owner}\0{specifier}"))
}

impl Backend<'_> {
    /// The functions a bridge may register: those of every block it bridges,
    /// since several blocks, even in several modules, can name one bridge.
    fn bridge_operations(&self, bridge: &crate::NativeForeignBridge) -> BTreeSet<String> {
        self.bridged_blocks(bridge)
            .flat_map(functions)
            .cloned()
            .collect()
    }

    /// The blocks, of every module, that name `bridge`.
    fn bridged_blocks<'b>(
        &'b self,
        bridge: &'b crate::NativeForeignBridge,
    ) -> impl Iterator<Item = &'b CoreForeignModule> + 'b {
        self.module.foreign_modules.iter().filter(move |block| {
            let mut symbols = Vec::new();
            member_symbols(&block.members, &mut symbols);
            let owner = symbols
                .first()
                .and_then(|symbol| self.owners.get(symbol))
                .unwrap_or(&self.module.module);
            let key = (owner.clone(), block.specifier.clone());
            self.options.foreign_bridges.get(&key) == Some(bridge)
        })
    }

    /// The opaque type that `type_ref`, written in `owner`, denotes, when it
    /// is one whose values `bridge` passes as handles. A handle goes back
    /// only to the bridge that made it.
    fn handle_type(
        &self,
        owner: &str,
        bridge: &crate::NativeForeignBridge,
        type_ref: &CoreType,
    ) -> Option<String> {
        let symbol = match type_ref {
            CoreType::Named { name, arguments } if arguments.is_empty() => self
                .type_names
                .get(&(owner.to_owned(), name.clone()))?
                .clone(),
            CoreType::ExternalNamed {
                canonical,
                arguments,
                ..
            } if arguments.is_empty() => canonical.clone(),
            _ => return None,
        };
        self.bridged_blocks(bridge)
            .any(|block| handle_types(block).any(|candidate| *candidate == symbol))
            .then_some(symbol)
    }

    /// A use of a `foreign` member, when `symbol` is one: its bridged value,
    /// or the error at its declaration.
    pub(super) fn foreign_reference(&mut self, symbol: &str) -> Option<Result<String>> {
        let module = self.module;
        let (block, (name, origin)) = module
            .foreign_modules
            .iter()
            .find_map(|block| Some((block, find(&block.members, symbol)?)))?;
        let owner = self
            .owners
            .get(symbol)
            .map(String::as_str)
            .unwrap_or(&module.module)
            .to_owned();
        let refuse = |reason: &str| -> Option<Result<String>> {
            Some(Err(crate::project::at(
                &format!(
                    "Rust backend: foreign member `{name}` from {:?} {reason}",
                    block.specifier
                ),
                origin,
                &owner,
            )))
        };
        let key = (owner.clone(), block.specifier.clone());
        let Some(bridge) = self.options.foreign_bridges.get(&key) else {
            return refuse("has no native bridge");
        };
        let function = block.members.iter().find_map(|member| match member {
            CoreForeignMember::Function {
                type_parameters,
                mode,
                symbol: candidate,
                parameters,
                return_type,
                ..
            } if candidate == symbol => Some((*mode, type_parameters, parameters, return_type)),
            _ => None,
        });
        let Some((mode, type_parameters, parameters, return_type)) = function else {
            return refuse("is not a top-level function; native bridges call only those so far");
        };
        let unsupported_type = "uses a type that does not cross a native bridge yet; bridges take Unit, Bool, Int, Float, String, Bytes, the opaque types of their blocks, and Arrays of them";
        // A type parameter is not one of the types a bridge carries.
        if !type_parameters.is_empty() {
            return refuse(unsupported_type);
        }
        let mut shapes = Vec::new();
        for type_ref in parameters
            .iter()
            .map(|parameter| &parameter.type_ref)
            .chain([return_type])
        {
            match shape(type_ref, &|type_ref| {
                self.handle_type(&owner, bridge, type_ref)
            }) {
                Some(shape) => shapes.push(shape),
                None => return refuse(unsupported_type),
            }
        }
        let result = shapes.pop().expect("the return type has a shape");
        let module_name = module_name(&owner, &block.specifier);
        let function_name = id(name);
        let arity = parameters.len();
        if !self.foreign_uses.contains_key(&key) {
            let operations = self.bridge_operations(bridge);
            self.foreign_uses.insert(
                key.clone(),
                ForeignUse {
                    bridge: bridge.clone(),
                    specifier: block.specifier.clone(),
                    operations,
                    used: BTreeMap::new(),
                },
            );
        }
        let use_ = self.foreign_uses.get_mut(&key).expect("inserted above");
        use_.used
            .entry(name.to_owned())
            .or_insert_with(|| member_glue(name, &function_name, mode, &shapes, &result));
        // The host is called once with every argument (spec 7.4). A function
        // without parameters still takes `()`.
        let names: Vec<_> = (0..arity.max(1))
            .map(|index| format!("\0foreign_argument_{index}"))
            .collect();
        let arguments = names[..arity]
            .iter()
            .map(|name| format!("{}.clone()", id(name)))
            .collect::<Vec<_>>()
            .join(",");
        let mut body = match mode {
            ForeignCallMode::Pure => format!("{module_name}::{function_name}(vec![{arguments}])"),
            ForeignCallMode::Task => {
                self.capabilities.insert("effect-sync".into());
                format!("native_external_effect({module_name}::{function_name}, vec![{arguments}])")
            }
        };
        for index in (0..names.len()).rev() {
            body = Self::closure(
                &names[index],
                &body,
                &names[..index].iter().cloned().collect(),
            );
        }
        Some(Ok(body))
    }

    /// The glue of the bridged blocks the program uses, and the code that
    /// registers their bridges before the program starts.
    pub(super) fn foreign_glue(&self) -> (String, String) {
        if self.foreign_uses.is_empty() {
            return (String::new(), String::new());
        }
        let mut glue = String::from(FOREIGN_CODEC);
        let mut startup = String::new();
        for ((owner, _), use_) in &self.foreign_uses {
            let module_name = module_name(owner, &use_.specifier);
            let contract = use_
                .operations
                .iter()
                .map(|operation| format!("({operation:?}, OperationKind::OneShot)"))
                .collect::<Vec<_>>()
                .join(", ");
            let used = use_
                .used
                .keys()
                .map(|operation| format!("{operation:?}"))
                .collect::<Vec<_>>()
                .join(", ");
            glue.push_str(&format!(
                "\nmod {module_name} {{\n    #[allow(unused_imports)]\n    use super::__ssrg_foreign_codec::{{decode, encode, js_error, Shape}};\n    #[allow(unused_imports)]\n    use super::__ssrg_provider_bridge::{{Blocking, External, Flight}};\n    #[allow(unused_imports)]\n    use seseragi_native_runtime::{{NativeExit, NativeExternalTask, NativeWaker, V}};\n    use seseragi_provider_abi::{{OperationKind, Value}};\n\n    static EXTERNAL: External = External::new({package:?}, {service:?});\n\n    pub fn register() {{\n        EXTERNAL.register({crate_name}::{export}, &[{contract}], &[{used}]);\n    }}\n{members}}}\n",
                package = use_.bridge.package,
                service = format!("foreign {:?}", use_.specifier),
                crate_name = use_.bridge.crate_name,
                export = use_.bridge.export,
                members = use_.used.values().cloned().collect::<String>(),
            ));
            startup.push_str(&format!("{module_name}::register(); "));
        }
        (glue, startup)
    }
}

/// The glue of one bridged function: a pure one is called and awaited in
/// place; a task one starts when its Effect runs.
fn member_glue(
    name: &str,
    function: &str,
    mode: ForeignCallMode,
    parameters: &[String],
    result: &str,
) -> String {
    let source = match mode {
        ForeignCallMode::Pure => "arguments",
        ForeignCallMode::Task => "captures",
    };
    let input = parameters
        .iter()
        .enumerate()
        .map(|(index, shape)| format!("encode(&{shape}, &{source}[{index}])"))
        .collect::<Vec<_>>()
        .join(", ");
    match mode {
        ForeignCallMode::Pure => format!(
            r#"
    pub fn {function}(arguments: Vec<V>) -> V {{
        let input = Value::Array(vec![{input}]);
        let defect = |stage: &str, message: &str| -> ! {{
            panic!("{{}}", EXTERNAL.message({name:?}, stage, message))
        }};
        match EXTERNAL.call_blocking({name:?}, input, &Flight::default(), false) {{
            Blocking::Success(value) => decode(&{result}, value)
                .unwrap_or_else(|message| defect("result", &message)),
            Blocking::Failure(_) => defect("result", "a pure foreign function failed"),
            Blocking::Cancelled(_) => defect("result", "a pure foreign function was cancelled"),
            Blocking::Defect(message) => panic!("{{message}}"),
        }}
    }}
"#
        ),
        ForeignCallMode::Task => format!(
            r#"
    pub fn {function}(captures: &[V], waker: NativeWaker) -> Result<Box<dyn NativeExternalTask>, NativeExit> {{
        let input = Value::Array(vec![{input}]);
        EXTERNAL.start(
            {name:?},
            input,
            Box::new(|result| match result {{
                Ok(value) => decode(&{result}, value)
                    .map_err(|message| EXTERNAL.defect({name:?}, "result", message)),
                Err(Value::String(message)) => Err(NativeExit::failure(js_error(&message))),
                Err(_) => Err(EXTERNAL.defect({name:?}, "result", "expected a failure message")),
            }}),
            waker,
        )
    }}
"#
        ),
    }
}

/// Converts the values of the supported types between the program and a
/// bridge (spec 7.6, 7.7).
const FOREIGN_CODEC: &str = r#"
mod __ssrg_foreign_codec {
    use seseragi_native_runtime::{native_text, Fields, Shared, V};
    use seseragi_provider_abi::{HandleToken, Value};

    #[allow(dead_code)]
    pub enum Shape {
        Unit,
        Bool,
        Int,
        Float,
        String,
        Bytes,
        /// A value of an opaque type, by its symbol.
        Handle(&'static str),
        Array(&'static Shape),
    }

    impl Shape {
        fn name(&self) -> &'static str {
            match self {
                Self::Unit => "a Unit",
                Self::Bool => "a Bool",
                Self::Int => "a safe-integer Int",
                Self::Float => "a Float",
                Self::String => "a String",
                Self::Bytes => "Bytes",
                Self::Handle(_) => "a handle",
                Self::Array(_) => "an Array",
            }
        }
    }

    pub fn encode(shape: &Shape, value: &V) -> Value {
        match (shape, value) {
            (Shape::Unit, _) => Value::Unit,
            (Shape::Bool, V::Bool(value)) => Value::Bool(*value),
            (Shape::Int, V::Int(value)) => Value::Int(*value),
            (Shape::Float, V::Float(value)) => Value::Float(*value),
            (Shape::String, V::Text(_)) => Value::String(native_text(value).to_owned()),
            (Shape::Bytes, V::Bytes(bytes)) => Value::Bytes(bytes.get().clone()),
            (Shape::Handle(name), V::HostObject(object)) if object.get().type_name == *name => {
                match object.get().value.downcast_ref::<HandleToken>() {
                    // The same handle, not a copy (spec 15.59).
                    Some(token) => Value::Handle(seseragi_provider_abi::bridge::lend(token)),
                    None => panic!("native bridge: a host object has no handle"),
                }
            }
            (Shape::Array(element), V::Array(values)) => {
                Value::Array(values.get().iter().map(|value| encode(element, value)).collect())
            }
            _ => panic!("native bridge: an argument does not match its declared type"),
        }
    }

    pub fn decode(shape: &Shape, value: Value) -> Result<V, String> {
        match (shape, value) {
            (Shape::Unit, Value::Unit) => Ok(V::Unit),
            (Shape::Bool, Value::Bool(value)) => Ok(V::Bool(value)),
            (Shape::Int, value @ Value::Int(_)) => value
                .as_int()
                .map(V::Int)
                .ok_or_else(|| format!("expected {}", Shape::Int.name())),
            (Shape::Float, Value::Float(value)) => Ok(V::Float(value)),
            (Shape::String, Value::String(text)) => Ok(V::text(&text)),
            (Shape::Bytes, Value::Bytes(bytes)) => Ok(V::Bytes(Shared::new(bytes))),
            (Shape::Handle(name), Value::Handle(token)) => Ok(V::host_object(name, Box::new(token))),
            (Shape::Array(element), Value::Array(values)) => values
                .into_iter()
                .map(|value| decode(element, value))
                .collect::<Result<Vec<_>, _>>()
                .map(|values| V::Array(Shared::new(values))),
            (shape, _) => Err(format!("expected {}", shape.name())),
        }
    }

    /// The failure of a task function: the bridge's message as a
    /// `Js.Error` thrown by the host (spec 7.3).
    #[allow(dead_code)]
    pub fn js_error(message: &str) -> V {
        V::Record(Shared::new(Fields::from([
            ("message".into(), V::text(message)),
            ("phase".into(), V::text("SynchronousThrow")),
        ])))
    }
}
"#;
