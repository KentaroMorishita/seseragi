use super::*;
use seseragi_lowering::{CoreForeignMember, CoreForeignModule, SourceSpan};
use seseragi_syntax::{CallbackLifetime, ForeignCallMode};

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

/// Whether `symbol` is an opaque type of a `foreign` block whose values
/// cross a bridge.
pub(super) fn is_handle_type(module: &CoreModule, symbol: &str) -> bool {
    module
        .foreign_modules
        .iter()
        .any(|block| handle_types(block).any(|candidate| candidate == symbol))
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
                callback_lifetimes,
                release,
                ..
            } if candidate == symbol => Some((
                *mode,
                type_parameters,
                parameters,
                return_type,
                callback_lifetimes,
                release,
            )),
            _ => None,
        });
        let Some((mode, type_parameters, parameters, return_type, callback_lifetimes, release)) =
            function
        else {
            return refuse("is not a top-level function; native bridges call only those so far");
        };
        let unsupported_type = "uses a type that does not cross a native bridge yet; bridges take Unit, Bool, Int, Float, String, Bytes, the opaque types of their blocks, and Arrays of them; a pure function also takes callbacks over them";
        // A type parameter is not one of the types a bridge carries.
        if !type_parameters.is_empty() {
            return refuse(unsupported_type);
        }
        let handle = |type_ref: &CoreType| self.handle_type(&owner, bridge, type_ref);
        let mut shapes = Vec::new();
        for (index, parameter) in parameters.iter().enumerate() {
            // A parameter of a function type is a callback (spec 7.11).
            if let CoreType::Function { .. } = &parameter.type_ref {
                let mut callback_parameters = Vec::new();
                let mut current = &parameter.type_ref;
                while let CoreType::Function { parameter, result } = current {
                    match shape(parameter, &handle) {
                        Some(shape) => callback_parameters.push(shape),
                        None => return refuse(unsupported_type),
                    }
                    current = result;
                }
                let Some(result) = shape(current, &handle) else {
                    return refuse(unsupported_type);
                };
                shapes.push(Parameter::Callback {
                    parameters: callback_parameters,
                    result,
                    lifetime: callback_lifetimes
                        .iter()
                        .find(|written| written.parameter == index)
                        .map_or(CallbackLifetime::DuringCall, |written| written.lifetime),
                });
                continue;
            }
            match shape(&parameter.type_ref, &handle) {
                Some(shape) => shapes.push(Parameter::Value(shape)),
                None => return refuse(unsupported_type),
            }
        }
        let Some(result) = shape(return_type, &handle) else {
            return refuse(unsupported_type);
        };
        // The release Task of a function that returns a registration.
        let released_by = block.members.iter().find_map(|member| match member {
            CoreForeignMember::Function {
                name: task,
                release: Some(release),
                ..
            } if release.registration == name => Some(task.clone()),
            _ => None,
        });
        let role = match (release, released_by) {
            (Some(_), _) => Role::Release,
            (None, Some(release)) => {
                let Some(type_name) = handle(return_type) else {
                    return refuse(unsupported_type);
                };
                Role::Register { type_name, release }
            }
            (None, None) => Role::Plain,
        };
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
            .or_insert_with(|| member_glue(name, &function_name, mode, &shapes, &result, &role));
        // A cancelled registration is released even in a program that never
        // runs the release Task itself, so the bridge has to register it.
        if let Role::Register { release, .. } = &role {
            use_.used.entry(release.clone()).or_insert_with(|| {
                member_glue(
                    release,
                    &id(release),
                    ForeignCallMode::Task,
                    &[],
                    &result,
                    &Role::Release,
                )
            });
        }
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
    pub(super) fn foreign_glue(&self, host: bool) -> (String, String) {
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
                "\nmod {module_name} {{\n    #[allow(unused_imports)]\n    use super::__ssrg_foreign_codec::{{call_lending, call_plain, decode, encode, js_error, start_lending, start_registration, start_release, CallbackShape, Lifetime, Shape}};\n    #[allow(unused_imports)]\n    use super::__ssrg_provider_bridge::{{Blocking, External}};\n    #[allow(unused_imports)]\n    use seseragi_native_runtime::{{NativeExit, NativeExternalTask, NativeWaker, V}};\n    use seseragi_provider_abi::{{OperationKind, Value}};\n\n    static EXTERNAL: External = External::new({package:?}, {service:?});\n\n    pub fn register() {{\n        EXTERNAL.register({crate_name}::{export}, &[{contract}], &[{used}]);\n    }}\n{members}}}\n",
                package = use_.bridge.package,
                service = format!("foreign {:?}", use_.specifier),
                crate_name = use_.bridge.crate_name,
                export = use_.bridge.export,
                members = use_.used.values().cloned().collect::<String>(),
            ));
            startup.push_str(&format!("{module_name}::register(); "));
        }
        if host {
            // Before the bridges go: what registers last ends first.
            startup.push_str("seseragi_native_runtime::native_host_on_end(__ssrg_foreign_codec::close_registrations); ");
        }
        (glue, startup)
    }
}

/// How one parameter of a bridged function crosses the bridge.
enum Parameter {
    /// A value, by its glue `Shape`.
    Value(String),
    /// A function the program lends for the call (spec 7.11), by the shapes
    /// of its parameters and result.
    Callback {
        parameters: Vec<String>,
        result: String,
        lifetime: CallbackLifetime,
    },
}

/// What a bridged function does with a registration (spec 7.11).
enum Role {
    Plain,
    /// Returns a registration of the type `type_name`, which `release` ends.
    Register {
        type_name: String,
        release: String,
    },
    /// Ends the registration it takes.
    Release,
}

/// The glue of one bridged function: a pure one is called and awaited in
/// place; a task one starts when its Effect runs.
fn member_glue(
    name: &str,
    function: &str,
    mode: ForeignCallMode,
    parameters: &[Parameter],
    result: &str,
    role: &Role,
) -> String {
    if let Role::Release = role {
        return format!(
            r#"
    #[allow(dead_code)]
    pub fn {function}(captures: &[V], waker: NativeWaker) -> Result<Box<dyn NativeExternalTask>, NativeExit> {{
        start_release(&EXTERNAL, {name:?}, &captures[0], waker)
    }}
"#
        );
    }
    let source = match mode {
        ForeignCallMode::Pure => "arguments",
        ForeignCallMode::Task => "captures",
    };
    // A callback's place in the input holds its number among the call's
    // callbacks; the bridge passes the number back when it calls it.
    let mut callbacks = Vec::new();
    let input = parameters
        .iter()
        .enumerate()
        .map(|(index, parameter)| match parameter {
            Parameter::Value(shape) => format!("encode(&{shape}, &{source}[{index}])"),
            Parameter::Callback {
                parameters,
                result,
                lifetime,
            } => {
                let lifetime = match lifetime {
                    CallbackLifetime::DuringCall => "DuringCall",
                    CallbackLifetime::UntilSettled => "UntilSettled",
                    CallbackLifetime::Retained => "Retained",
                };
                let number = callbacks.len();
                callbacks.push((
                    index,
                    format!(
                        "CallbackShape {{ parameters: &[{}], result: {result}, lifetime: Lifetime::{lifetime} }}",
                        parameters.join(", ")
                    ),
                ));
                format!("Value::Int({number})")
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let shapes = callbacks
        .iter()
        .map(|(_, shape)| shape.clone())
        .collect::<Vec<_>>()
        .join(", ");
    let lent = callbacks
        .iter()
        .enumerate()
        .map(|(number, (index, _))| format!("({source}[{index}].clone(), &CALLBACKS[{number}])"))
        .collect::<Vec<_>>()
        .join(", ");
    let statics = if callbacks.is_empty() {
        String::new()
    } else {
        format!(
            "static CALLBACKS: [CallbackShape; {}] = [{shapes}];\n        ",
            callbacks.len()
        )
    };
    let call = if callbacks.is_empty() {
        format!("call_plain(&EXTERNAL, {name:?}, input)")
    } else {
        format!("call_lending(&EXTERNAL, {name:?}, input, vec![{lent}])")
    };
    let decode = format!(
        r#"Box::new(|result| match result {{
                Ok(value) => decode(&{result}, value)
                    .map_err(|message| EXTERNAL.defect({name:?}, "result", message)),
                Err(Value::String(message)) => Err(NativeExit::failure(js_error(&message))),
                Err(_) => Err(EXTERNAL.defect({name:?}, "result", "expected a failure message")),
            }})"#
    );
    let start = if let Role::Register { type_name, release } = role {
        format!("start_registration(&EXTERNAL, {name:?}, {release:?}, {type_name:?}, input, waker, vec![{lent}])")
    } else if callbacks.is_empty() {
        format!("EXTERNAL.start({name:?}, input, {decode}, waker)")
    } else {
        format!("start_lending(&EXTERNAL, {name:?}, input, {decode}, waker, vec![{lent}])")
    };
    match mode {
        ForeignCallMode::Pure => format!(
            r#"
    pub fn {function}(arguments: Vec<V>) -> V {{
        {statics}let input = Value::Array(vec![{input}]);
        let defect = |stage: &str, message: &str| -> ! {{
            panic!("{{}}", EXTERNAL.message({name:?}, stage, message))
        }};
        match {call} {{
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
        {statics}let input = Value::Array(vec![{input}]);
        {start}
    }}
"#
        ),
    }
}

/// Converts the values of the supported types between the program and a
/// bridge (spec 7.6, 7.7).
const FOREIGN_CODEC: &str = r#"
mod __ssrg_foreign_codec {
    use super::__ssrg_provider_bridge::{Blocking, Decode, External, Flight};
    use seseragi_native_runtime::{
        apply, native_text, Fields, NativeExit, NativeExternalTask, NativeOutcome, NativeWaker,
        Shared, V,
    };
    use seseragi_provider_abi::bridge::{lend_callback, CallbackTarget, InvocationTarget, PendingCall};
    use seseragi_provider_abi::{HandleToken, Pull, Reply, Value};
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;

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
                    None => match object.get().value.downcast_ref::<Registration>() {
                        Some(registration) => Value::Handle(seseragi_provider_abi::bridge::lend(
                            &registration.token,
                        )),
                        None => panic!("native bridge: a host object has no handle"),
                    },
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

    /// The parameters, result and lifetime of a callback the program lends.
    pub struct CallbackShape {
        pub parameters: &'static [Shape],
        pub result: Shape,
        pub lifetime: Lifetime,
    }

    /// How long the host may call a callback (spec 7.11), shortest first.
    #[allow(dead_code)]
    #[derive(Clone, Copy, PartialEq, PartialOrd)]
    pub enum Lifetime {
        DuringCall,
        UntilSettled,
        Retained,
        /// No callback has this one: every callback of the call is closed.
        Closed,
    }

    type Lent = Vec<(V, &'static CallbackShape)>;
    type Defect = Box<dyn std::any::Any + Send>;

    thread_local! {
        /// The callbacks the host may still call, by the call that lent them.
        static LENT: RefCell<BTreeMap<u64, Lent>> = const { RefCell::new(BTreeMap::new()) };
        static NEXT_CALL: Cell<u64> = const { Cell::new(0) };
        /// A defect a callback raised, raised again once its call returns.
        static DEFECT: RefCell<Option<Defect>> = const { RefCell::new(None) };
        /// The registrations that were not released yet, by their call.
        static KEPT: RefCell<BTreeMap<u64, Kept>> = const { RefCell::new(BTreeMap::new()) };
    }

    fn next_call() -> u64 {
        NEXT_CALL.with(|next| {
            let call = next.get();
            next.set(call + 1);
            call
        })
    }

    /// The number of the callback an invocation's input names.
    fn callback_number(input: &Value) -> Option<usize> {
        let Value::Array(items) = input else {
            return None;
        };
        usize::try_from(items.first()?.as_int()?).ok()
    }

    /// Runs the lent callback of `call` that `input` (`[number, arguments]`)
    /// names, on this thread. A defect in it is returned, for its call to
    /// raise.
    fn answer(call: u64, input: Value) -> Result<Reply, Defect> {
        let Some((function, shape)) = callback_number(&input).and_then(|number| {
            LENT.with(|lent| lent.borrow().get(&call)?.get(number).cloned())
        }) else {
            return Ok(Reply::Aborted);
        };
        let Value::Array(mut items) = input else {
            return Ok(Reply::Aborted);
        };
        let (Some(Value::Array(arguments)), 1) = (items.pop(), items.len()) else {
            return Ok(Reply::Aborted);
        };
        if arguments.len() != shape.parameters.len() {
            return Ok(Reply::Aborted);
        }
        let mut values = Vec::new();
        for (parameter, argument) in shape.parameters.iter().zip(arguments) {
            match decode(parameter, argument) {
                Ok(value) => values.push(value),
                Err(_) => return Ok(Reply::Aborted),
            }
        }
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| apply(function, values)))
            .map(|value| Reply::Value(encode(&shape.result, &value)))
    }

    /// Answers an invocation at once: the host called on the program's
    /// thread, which waits for the host. The host's call raises a defect.
    fn answer_here((reply, raised): (Reply, Option<Defect>)) -> Box<dyn InvocationTarget> {
        if let Some(payload) = raised {
            DEFECT.with(|defect| {
                defect.borrow_mut().get_or_insert(payload);
            });
        }
        answered(reply)
    }

    fn answered(reply: Reply) -> Box<dyn InvocationTarget> {
        Box::new(Answered(std::sync::Mutex::new(Some(reply))))
    }

    /// Raises the defect of a callback that a pure call ran.
    fn raise_defect() {
        if let Some(payload) = DEFECT.with(|defect| defect.borrow_mut().take()) {
            std::panic::resume_unwind(payload);
        }
    }

    /// The callbacks of one pure call. They run only on the calling thread
    /// and only while the call is in progress, as the host would call them
    /// before it returns (spec 7.11).
    struct Callbacks {
        owner: std::thread::ThreadId,
        call: u64,
    }

    impl CallbackTarget for Callbacks {
        fn invoke(&self, input: Value) -> Box<dyn InvocationTarget> {
            if std::thread::current().id() == self.owner {
                answer_here(match answer(self.call, input) {
                    Ok(reply) => (reply, None),
                    Err(payload) => (Reply::Aborted, Some(payload)),
                })
            } else {
                answered(Reply::Aborted)
            }
        }
    }

    /// The invocations of a task call's callbacks. The bridge makes them on
    /// any thread; the program answers them on its own when its scheduler
    /// takes a turn.
    struct Requests {
        /// The shortest lifetime that is still open.
        open: Lifetime,
        /// The call, which ends `until-settled` as soon as it settles.
        pending: std::sync::Weak<PendingCall>,
        waiting: std::collections::VecDeque<(Value, std::sync::Arc<Slot>)>,
    }

    /// Where the program puts one invocation's reply.
    #[derive(Default)]
    struct Slot {
        reply: std::sync::Mutex<Option<Reply>>,
        ready: std::sync::Condvar,
        /// The bridge cancelled the invocation; the program skips it.
        cancelled: std::sync::atomic::AtomicBool,
    }

    impl Slot {
        fn fill(&self, reply: Reply) {
            *self.reply.lock().unwrap() = Some(reply);
            self.ready.notify_all();
        }
    }

    /// The task call the host's invocations belong to.
    #[derive(Clone)]
    struct Queue {
        call: u64,
        owner: std::thread::ThreadId,
        lifetimes: std::sync::Arc<[Lifetime]>,
        requests: std::sync::Arc<std::sync::Mutex<Requests>>,
    }

    impl Queue {
        fn lifetime(&self, input: &Value) -> Option<Lifetime> {
            self.lifetimes.get(callback_number(input)?).copied()
        }

        /// Closes the callbacks whose lifetime is shorter than `open`. An
        /// invocation of one that still waits ends without running it.
        fn close_below(&self, open: Lifetime) {
            let mut ended = Vec::new();
            {
                let mut requests = self.requests.lock().unwrap();
                if requests.open < open {
                    requests.open = open;
                }
                let open = requests.open;
                for (input, slot) in std::mem::take(&mut requests.waiting) {
                    if self.lifetime(&input).is_some_and(|lifetime| lifetime >= open) {
                        requests.waiting.push_back((input, slot));
                    } else {
                        ended.push(slot);
                    }
                }
            }
            for slot in ended {
                slot.fill(Reply::Aborted);
            }
        }

        /// Closes every callback and lets go of the program's functions.
        fn close(&self) {
            self.close_below(Lifetime::Closed);
            let functions = LENT.with(|lent| lent.borrow_mut().remove(&self.call));
            drop(functions);
        }

        /// Answers one invocation. No call of the program stands for a
        /// `retained` callback, so its defect ends the invocation and is
        /// only reported; the host decides what follows, as it does with an
        /// exception on the TypeScript target.
        fn answer(&self, input: Value) -> (Reply, Option<Defect>) {
            let lifetime = self.lifetime(&input);
            match answer(self.call, input) {
                Ok(reply) => (reply, None),
                Err(payload) if lifetime == Some(Lifetime::Retained) => {
                    let message = seseragi_native_runtime::native_defect_message(payload);
                    eprintln!("native bridge: a retained callback failed: {message}");
                    (Reply::Aborted, None)
                }
                Err(payload) => (Reply::Aborted, Some(payload)),
            }
        }

        /// Answers the invocations that wait now. Later ones wake the
        /// scheduler again, so a busy host does not hold up the program.
        fn serve(&self) -> Option<Defect> {
            let mut defect = None;
            let waiting = self.requests.lock().unwrap().waiting.len();
            for _ in 0..waiting {
                let Some((input, slot)) = self.requests.lock().unwrap().waiting.pop_front() else {
                    break;
                };
                if slot.cancelled.load(std::sync::atomic::Ordering::SeqCst) {
                    continue;
                }
                let (reply, raised) = self.answer(input);
                if let Some(payload) = raised {
                    defect.get_or_insert(payload);
                }
                slot.fill(reply);
            }
            defect
        }
    }

    struct Queued {
        queue: Queue,
        waker: NativeWaker,
    }

    impl CallbackTarget for Queued {
        fn invoke(&self, input: Value) -> Box<dyn InvocationTarget> {
            let Some(lifetime) = self.queue.lifetime(&input) else {
                return answered(Reply::Aborted);
            };
            let slot = std::sync::Arc::new(Slot::default());
            {
                let mut requests = self.queue.requests.lock().unwrap();
                let settled = lifetime == Lifetime::UntilSettled
                    && requests.pending.upgrade().is_none_or(|pending| pending.is_settled());
                if lifetime < requests.open || settled {
                    return answered(Reply::Aborted);
                }
                if std::thread::current().id() == self.queue.owner {
                    drop(requests);
                    return answer_here(self.queue.answer(input));
                }
                requests.waiting.push_back((input, std::sync::Arc::clone(&slot)));
            }
            self.waker.wake();
            Box::new(Awaited(slot))
        }
    }

    /// An invocation the program answers later, on its own thread.
    struct Awaited(std::sync::Arc<Slot>);

    impl InvocationTarget for Awaited {
        fn reply(&self) -> Reply {
            let mut reply = self.0.reply.lock().unwrap();
            loop {
                if let Some(reply) = reply.take() {
                    return reply;
                }
                reply = self.0.ready.wait(reply).unwrap();
            }
        }
        fn pull(&self) -> Pull {
            Pull::End
        }
        fn finish(&self) {}
        fn cancel(&self) {
            // The program does not run a cancelled invocation, and a thread
            // waiting for its reply wakes up.
            self.0
                .cancelled
                .store(true, std::sync::atomic::Ordering::SeqCst);
            self.0.fill(Reply::Aborted);
        }
    }

    /// A task call with lent callbacks.
    struct Lending {
        task: Box<dyn NativeExternalTask>,
        queue: Queue,
        defect: Option<Defect>,
    }

    impl Lending {
        /// Answers the callbacks and returns the call's own outcome; a
        /// callback's defect stays in `defect`.
        fn settle(&mut self) -> Option<NativeOutcome> {
            if let Some(payload) = self.queue.serve() {
                self.defect.get_or_insert(payload);
            }
            let outcome = self.task.poll()?;
            self.queue.close_below(Lifetime::Retained);
            Some(outcome)
        }
    }

    impl NativeExternalTask for Lending {
        fn poll(&mut self) -> Option<NativeOutcome> {
            let outcome = self.settle()?;
            // The callback's defect, once the call it belongs to settled.
            if let Some(payload) = self.defect.take() {
                std::panic::resume_unwind(payload);
            }
            Some(outcome)
        }

        fn cancel(&mut self) {
            self.task.cancel();
        }
    }

    impl Drop for Lending {
        fn drop(&mut self) {
            // A registration keeps its callbacks until its release.
            if !KEPT.with(|kept| kept.borrow().contains_key(&self.queue.call)) {
                self.queue.close();
            }
        }
    }

    /// Starts a task bridge function, lending `callbacks` for their
    /// lifetimes.
    pub fn start_lending(
        external: &'static External,
        operation: &'static str,
        input: Value,
        decode: Decode,
        waker: NativeWaker,
        callbacks: Lent,
    ) -> Result<Box<dyn NativeExternalTask>, NativeExit> {
        lend(external, operation, input, |_| decode, waker, callbacks)
            .map(|lending| Box::new(lending) as Box<dyn NativeExternalTask>)
    }

    fn lend(
        external: &'static External,
        operation: &'static str,
        input: Value,
        decode: impl FnOnce(&Queue) -> Decode,
        waker: NativeWaker,
        callbacks: Lent,
    ) -> Result<Lending, NativeExit> {
        let queue = Queue {
            call: next_call(),
            owner: std::thread::current().id(),
            lifetimes: callbacks.iter().map(|(_, shape)| shape.lifetime).collect(),
            requests: std::sync::Arc::new(std::sync::Mutex::new(Requests {
                open: Lifetime::DuringCall,
                pending: std::sync::Weak::new(),
                waiting: Default::default(),
            })),
        };
        LENT.with(|lent| lent.borrow_mut().insert(queue.call, callbacks));
        let (callback, _) = lend_callback(Queued {
            queue: queue.clone(),
            waker: waker.clone(),
        });
        let returned = queue.clone();
        let prepared = std::sync::Arc::clone(&queue.requests);
        let task = external.start_lending(
            operation,
            input,
            decode(&queue),
            waker,
            callback,
            Box::new(move || returned.close_below(Lifetime::UntilSettled)),
            move |pending| {
                prepared.lock().unwrap().pending = std::sync::Arc::downgrade(pending);
            },
        );
        match task {
            Ok(task) => Ok(Lending {
                task,
                queue,
                defect: None,
            }),
            Err(exit) => {
                queue.close();
                Err(exit)
            }
        }
    }

    /// A registration the program has not released: the host may call its
    /// callbacks, also when the program let go of the registration's value.
    struct Kept {
        queue: Queue,
        /// The bridge frees what a handle holds when its last reference goes.
        _token: HandleToken,
    }

    /// The value of a registration type (spec 7.11).
    struct Registration {
        token: HandleToken,
        call: u64,
        release: RefCell<Release>,
    }

    /// How far the release of a registration is. It runs once; a repeated
    /// release has the same outcome.
    #[derive(Clone)]
    enum Release {
        Open,
        Running,
        Ended(NativeOutcome),
    }

    /// Answers the host's calls to the callbacks of the registrations.
    fn serve_registrations() {
        let queues = KEPT.with(|kept| {
            kept.borrow()
                .values()
                .map(|kept| kept.queue.clone())
                .collect::<Vec<_>>()
        });
        for queue in queues {
            // Only `retained` callbacks are open here, and those report
            // their own defects.
            drop(queue.serve());
        }
    }

    /// Closes the callbacks that the program never released, when the runtime
    /// that a host embeds ends (spec 11.14).
    #[allow(dead_code)]
    pub fn close_registrations() {
        let kept = KEPT.with(|kept| std::mem::take(&mut *kept.borrow_mut()));
        for kept in kept.into_values() {
            kept.queue.close();
        }
    }

    /// Starts a task bridge function that keeps a callback. Its handle and
    /// its callbacks stay with the program until `release` runs.
    #[allow(dead_code)]
    #[allow(clippy::too_many_arguments)]
    pub fn start_registration(
        external: &'static External,
        operation: &'static str,
        release: &'static str,
        type_name: &'static str,
        input: Value,
        waker: NativeWaker,
        callbacks: Lent,
    ) -> Result<Box<dyn NativeExternalTask>, NativeExit> {
        let decode = |queue: &Queue| -> Decode {
            let queue = queue.clone();
            Box::new(move |result| match result {
                Ok(Value::Handle(token)) => {
                    let call = queue.call;
                    let kept = Kept {
                        queue,
                        _token: seseragi_provider_abi::bridge::lend(&token),
                    };
                    KEPT.with(|all| all.borrow_mut().insert(call, kept));
                    seseragi_native_runtime::native_host_service(serve_registrations);
                    Ok(V::host_object(
                        type_name,
                        Box::new(Registration {
                            token,
                            call,
                            release: RefCell::new(Release::Open),
                        }),
                    ))
                }
                Ok(_) => Err(external.defect(operation, "result", "expected a handle")),
                Err(Value::String(message)) => Err(NativeExit::failure(js_error(&message))),
                Err(_) => Err(external.defect(operation, "result", "expected a failure message")),
            })
        };
        let lending = lend(external, operation, input, decode, waker.clone(), callbacks)?;
        Ok(Box::new(Registering {
            external,
            release,
            waker,
            lending: Some(lending),
            releasing: None,
            cancelled: false,
            defect: None,
        }))
    }

    /// A registering call. After a cancellation, or a defect in one of its
    /// callbacks, the program does not get the registration. The call then
    /// waits for the host's answer and releases it, so nothing stays
    /// registered.
    struct Registering {
        external: &'static External,
        release: &'static str,
        waker: NativeWaker,
        lending: Option<Lending>,
        releasing: Option<Box<dyn NativeExternalTask>>,
        cancelled: bool,
        defect: Option<Defect>,
    }

    impl Registering {
        /// Ends without a registration, with the callback's defect if any.
        fn end(&mut self, exit: NativeExit) -> Option<NativeOutcome> {
            if let Some(payload) = self.defect.take() {
                std::panic::resume_unwind(payload);
            }
            Some(Err(exit))
        }
    }

    impl NativeExternalTask for Registering {
        fn poll(&mut self) -> Option<NativeOutcome> {
            if let Some(lending) = &mut self.lending {
                let outcome = lending.settle()?;
                self.defect = lending.defect.take();
                self.lending = None;
                if !self.cancelled && self.defect.is_none() {
                    return Some(outcome);
                }
                let registration = match outcome {
                    Ok(registration) => registration,
                    // The host did not register anything.
                    Err(NativeExit::Failure(_)) => return self.end(NativeExit::Cancelled),
                    Err(exit) => return self.end(exit),
                };
                match start_release(self.external, self.release, &registration, self.waker.clone()) {
                    Ok(task) => self.releasing = Some(task),
                    Err(exit) => return self.end(exit),
                }
            }
            let exit = match self.releasing.as_mut()?.poll()? {
                Ok(_) => NativeExit::Cancelled,
                Err(NativeExit::Failure(_)) => self.external.defect(
                    self.release,
                    "call",
                    "the release of a registration the program did not get failed",
                ),
                Err(exit) => exit,
            };
            self.end(exit)
        }

        fn cancel(&mut self) {
            self.cancelled = true;
            if let Some(lending) = &self.lending {
                lending.queue.close();
            }
        }
    }

    /// Starts the release Task of a registration. The callbacks close before
    /// the host is asked to end the registration.
    #[allow(dead_code)]
    pub fn start_release(
        external: &'static External,
        operation: &'static str,
        value: &V,
        waker: NativeWaker,
    ) -> Result<Box<dyn NativeExternalTask>, NativeExit> {
        let Some(registration) = registration(value) else {
            return Err(NativeExit::failure(js_failure(
                &format!("argument 1 of {operation} is not a registration"),
                "BindingLookup",
            )));
        };
        let state = registration.release.borrow().clone();
        let task = if let Release::Open = state {
            if let Some(kept) = KEPT.with(|kept| kept.borrow_mut().remove(&registration.call)) {
                kept.queue.close();
            }
            *registration.release.borrow_mut() = Release::Running;
            let input = Value::Array(vec![Value::Handle(seseragi_provider_abi::bridge::lend(
                &registration.token,
            ))]);
            let decode: Decode = Box::new(move |result| match result {
                Ok(Value::Unit) => Ok(V::Unit),
                Ok(_) => Err(external.defect(operation, "result", "expected a Unit")),
                Err(Value::String(message)) => Err(NativeExit::failure(js_error(&message))),
                Err(_) => Err(external.defect(operation, "result", "expected a failure message")),
            });
            match external.start(operation, input, decode, waker.clone()) {
                Ok(task) => Some(task),
                Err(exit) => {
                    *registration.release.borrow_mut() = Release::Ended(Err(exit.clone()));
                    return Err(exit);
                }
            }
        } else {
            None
        };
        Ok(Box::new(Releasing {
            value: value.clone(),
            task,
            waker,
        }))
    }

    /// A release Task. It is not cancelled: a registration that is half
    /// released could not be released again.
    struct Releasing {
        value: V,
        /// The host's release, in the Task that runs it.
        task: Option<Box<dyn NativeExternalTask>>,
        waker: NativeWaker,
    }

    impl NativeExternalTask for Releasing {
        fn poll(&mut self) -> Option<NativeOutcome> {
            let registration = registration(&self.value)?;
            if let Some(task) = &mut self.task {
                let outcome = task.poll()?;
                *registration.release.borrow_mut() = Release::Ended(outcome);
                // Another Task may wait for the same release.
                self.waker.wake();
            }
            match &*registration.release.borrow() {
                Release::Ended(outcome) => Some(outcome.clone()),
                Release::Open | Release::Running => None,
            }
        }

        fn cancel(&mut self) {}
    }

    fn registration(value: &V) -> Option<&Registration> {
        match value {
            V::HostObject(object) => object.get().value.downcast_ref(),
            _ => None,
        }
    }

    /// An invocation that was answered when it started.
    struct Answered(std::sync::Mutex<Option<Reply>>);

    impl InvocationTarget for Answered {
        fn reply(&self) -> Reply {
            self.0.lock().unwrap().take().unwrap_or(Reply::Aborted)
        }
        fn pull(&self) -> Pull {
            Pull::End
        }
        fn finish(&self) {}
        fn cancel(&self) {}
    }

    /// Calls a pure bridge function, lending `callbacks` until it returns.
    pub fn call_lending(
        external: &External,
        operation: &'static str,
        input: Value,
        callbacks: Lent,
    ) -> Blocking {
        let call = next_call();
        LENT.with(|lent| lent.borrow_mut().insert(call, callbacks));
        let (callback, lease) = lend_callback(Callbacks {
            owner: std::thread::current().id(),
            call,
        });
        let outcome = external.call_lending(operation, input, &Flight::default(), false, Some(callback));
        // A later invocation does not reach the program.
        lease.revoke();
        LENT.with(|lent| lent.borrow_mut().remove(&call));
        raise_defect();
        outcome
    }

    /// Calls a pure bridge function without callbacks. It can still make the
    /// host call one that the program registered.
    #[allow(dead_code)]
    pub fn call_plain(external: &External, operation: &'static str, input: Value) -> Blocking {
        let outcome = external.call_blocking(operation, input, &Flight::default(), false);
        raise_defect();
        outcome
    }

    /// The failure of a task function: the bridge's message as a
    /// `Js.Error` thrown by the host (spec 7.3).
    #[allow(dead_code)]
    pub fn js_error(message: &str) -> V {
        js_failure(message, "SynchronousThrow")
    }

    fn js_failure(message: &str, phase: &str) -> V {
        V::Record(Shared::new(Fields::from([
            ("message".into(), V::text(message)),
            ("phase".into(), V::text(phase)),
        ])))
    }
}
"#;
