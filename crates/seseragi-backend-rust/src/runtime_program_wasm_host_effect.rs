// Typed host Effect suspension over the existing resumable NativeMachine.
// Separate transport keeps pure-v1/providerless output intact. Admission
// excludes language panics; unexpected engine traps retire the instance
// without claiming Rust unwinding or native resource cleanup.
#[derive(Clone)]
enum ProgramCode {
    Unit,
    Bool,
    Int,
    Text,
    Float,
    Char,
    Tuple(Vec<usize>),
    Maybe(usize),
    Either(usize, usize),
    Function(usize, usize),
    Array(usize),
    List(usize),
    Record(Vec<(&'static str, usize)>),
    Adt(Vec<(&'static str, Option<usize>)>),
    Parameter,
    Effect(Option<usize>, Option<usize>),
    HostEffect(Vec<usize>, Option<usize>, Option<usize>),
    HostFunction(Vec<usize>, usize),
}
struct ProgramRoot {
    value: V,
    codec: usize,
}
struct ProgramState {
    initialized: bool,
    closed: bool,
    next: u32,
    callbacks: BTreeMap<u32, ProgramRoot>,
    input: Vec<u8>,
    output: Vec<u8>,
}
impl Default for ProgramState {
    fn default() -> Self {
        Self {
            initialized: false,
            closed: false,
            next: 1,
            callbacks: BTreeMap::new(),
            input: Vec::new(),
            output: Vec::new(),
        }
    }
}
thread_local! {
    static PROGRAM: RefCell<ProgramState> = RefCell::new(ProgramState::default());
}
const PROGRAM_MAX_BYTES: usize = 16 * 1024 * 1024;
const PROGRAM_HOST_VALUE: &str = "program/host::Value";
type ProgramResult<T> = Result<T, &'static str>;

fn program_register(value: V, codec: usize) -> ProgramResult<u32> {
    if !matches!(value, V::Fun(_) | V::Effect(_)) {
        return Err("program ABI: expected checked callable or Effect result");
    }
    PROGRAM.with(|state| {
        let mut state = state.borrow_mut();
        if !state.initialized || state.closed {
            return Err("program ABI: closed instance");
        }
        let token = state.next;
        // Never recycle a token. A stale host callback cannot alias a new root.
        state.next = token
            .checked_add(1)
            .ok_or("program ABI: token space exhausted")?;
        state.callbacks.insert(token, ProgramRoot { value, codec });
        Ok(token)
    })
}
fn program_take<'a>(input: &mut &'a [u8], count: usize) -> ProgramResult<&'a [u8]> {
    let result = input.get(..count).ok_or("program ABI: truncated input")?;
    *input = &input[count..];
    Ok(result)
}
fn program_u32(input: &mut &[u8]) -> ProgramResult<u32> {
    Ok(u32::from_le_bytes(
        program_take(input, 4)?.try_into().unwrap(),
    ))
}
// The fewest bytes one value of `codec` occupies on the wire.
fn program_width(codec: usize, codes: &[ProgramCode]) -> usize {
    program_width_at(codec, codes, 0)
}
// A struct can contain itself without indirection, such as
// `struct Loop { next: Loop }`; no value of it exists, so stop at a depth no
// acyclic codec reaches and count the rest as zero.
fn program_width_at(codec: usize, codes: &[ProgramCode], depth: usize) -> usize {
    if depth > codes.len() {
        return 0;
    }
    match &codes[codec] {
        ProgramCode::Unit => 0,
        ProgramCode::Bool | ProgramCode::Maybe(_) | ProgramCode::Either(_, _) => 1,
        ProgramCode::Int | ProgramCode::Float => 8,
        ProgramCode::Tuple(elements) => elements
            .iter()
            .map(|c| program_width_at(*c, codes, depth + 1))
            .sum(),
        ProgramCode::Record(fields) => fields
            .iter()
            .map(|(_, c)| program_width_at(*c, codes, depth + 1))
            .sum(),
        _ => 4,
    }
}
fn program_decode_items(
    input: &mut &[u8],
    element: usize,
    codes: &[ProgramCode],
) -> ProgramResult<Vec<V>> {
    let count = program_u32(input)? as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    // Each element needs its fixed width, so a longer count is invalid.
    let width = program_width(element, codes);
    if count > PROGRAM_MAX_ITEMS || (width > 0 && count > input.len() / width) {
        return Err("program ABI: invalid sequence length");
    }
    (0..count)
        .map(|_| program_decode(input, element, codes))
        .collect()
}
fn program_count(out: &mut Vec<u8>, count: usize) -> ProgramResult<()> {
    if count > PROGRAM_MAX_ITEMS {
        return Err("program ABI: sequence exceeds boundary limit");
    }
    let count = u32::try_from(count).map_err(|_| "program ABI: sequence exceeds boundary limit")?;
    program_bytes(out, &count.to_le_bytes())
}
fn program_decode(input: &mut &[u8], codec: usize, codes: &[ProgramCode]) -> ProgramResult<V> {
    Ok(match &codes[codec] {
        ProgramCode::Unit => V::Unit,
        ProgramCode::Bool => match program_take(input, 1)?[0] {
            0 => V::Bool(false),
            1 => V::Bool(true),
            _ => return Err("program ABI: invalid Bool"),
        },
        ProgramCode::Int => {
            let value = i64::from_le_bytes(program_take(input, 8)?.try_into().unwrap());
            if !(-9_007_199_254_740_991..=9_007_199_254_740_991).contains(&value) {
                return Err("program ABI: Int outside safe range");
            }
            V::Int(value)
        }
        ProgramCode::Float => V::Float(f64::from_le_bytes(
            program_take(input, 8)?.try_into().unwrap(),
        )),
        ProgramCode::Char => {
            V::Char(char::from_u32(program_u32(input)?).ok_or("program ABI: invalid Char")?)
        }
        ProgramCode::Text => {
            let length = program_u32(input)? as usize;
            let value = std::str::from_utf8(program_take(input, length)?)
                .map_err(|_| "program ABI: invalid UTF-8")?;
            V::text(value)
        }
        ProgramCode::Tuple(elements) => V::Tuple(Shared::new(
            elements
                .iter()
                .map(|codec| program_decode(input, *codec, codes))
                .collect::<ProgramResult<Vec<_>>>()?,
        )),
        ProgramCode::Maybe(value) => match program_take(input, 1)?[0] {
            0 => V::adt("std/prelude::Nothing", V::Unit),
            1 => V::adt("std/prelude::Just", program_decode(input, *value, codes)?),
            _ => return Err("program ABI: invalid Maybe variant"),
        },
        ProgramCode::Either(left, right) => match program_take(input, 1)?[0] {
            0 => V::adt("std/prelude::Left", program_decode(input, *left, codes)?),
            1 => V::adt("std/prelude::Right", program_decode(input, *right, codes)?),
            _ => return Err("program ABI: invalid Either variant"),
        },
        ProgramCode::HostEffect(_, _, _) | ProgramCode::HostFunction(_, _) => {
            program_host_decode(program_u32(input)?, codec)?
        }
        ProgramCode::Array(element) => {
            V::Array(Shared::new(program_decode_items(input, *element, codes)?))
        }
        ProgramCode::List(element) => {
            V::list_from_values(program_decode_items(input, *element, codes)?)
        }
        ProgramCode::Record(fields) => {
            let mut values = BTreeMap::new();
            for (name, codec) in fields {
                values.insert((*name).to_owned(), program_decode(input, *codec, codes)?);
            }
            V::Record(Shared::new(values))
        }
        // WASM only holds a type parameter's host value, by its token.
        ProgramCode::Parameter => {
            V::adt(PROGRAM_HOST_VALUE, V::Int(i64::from(program_u32(input)?)))
        }
        ProgramCode::Adt(variants) => {
            let (owner, payload) = variants
                .get(program_u32(input)? as usize)
                .ok_or("program ABI: invalid variant")?;
            let payload = match payload {
                Some(codec) => program_decode(input, *codec, codes)?,
                None => V::Unit,
            };
            V::adt(owner, payload)
        }
        ProgramCode::Function(_, _) | ProgramCode::Effect(_, _) => {
            return Err("program ABI: host callbacks and Effect inputs are unsupported")
        }
    })
}
fn program_bytes(output: &mut Vec<u8>, bytes: &[u8]) -> ProgramResult<()> {
    if output
        .len()
        .checked_add(bytes.len())
        .is_none_or(|n| n > PROGRAM_MAX_BYTES)
    {
        return Err("program ABI: result exceeds boundary byte limit");
    }
    output.extend_from_slice(bytes);
    Ok(())
}
fn program_encode(
    value: V,
    codec: usize,
    codes: &[ProgramCode],
    out: &mut Vec<u8>,
) -> ProgramResult<()> {
    match (&codes[codec], value) {
        (ProgramCode::Unit, V::Unit) => Ok(()),
        (ProgramCode::Bool, V::Bool(value)) => program_bytes(out, &[u8::from(value)]),
        (ProgramCode::Int, V::Int(value))
            if (-9_007_199_254_740_991..=9_007_199_254_740_991).contains(&value) =>
        {
            program_bytes(out, &value.to_le_bytes())
        }
        (ProgramCode::Float, V::Float(value)) => program_bytes(out, &value.to_le_bytes()),
        (ProgramCode::Char, V::Char(value)) => program_bytes(out, &u32::from(value).to_le_bytes()),
        (ProgramCode::Text, V::Text(value)) => {
            let bytes = value.get().as_bytes();
            let len = u32::try_from(bytes.len())
                .map_err(|_| "program ABI: text exceeds boundary limit")?;
            program_bytes(out, &len.to_le_bytes())?;
            program_bytes(out, bytes)
        }
        (ProgramCode::Tuple(elements), V::Tuple(values))
            if elements.len() == values.get().len() =>
        {
            for (value, codec) in values.get().iter().zip(elements) {
                program_encode(value.clone(), *codec, codes, out)?;
            }
            Ok(())
        }
        (ProgramCode::Maybe(_), V::Adt(value))
            if value.get().0 == "std/prelude::Nothing" && matches!(&value.get().1, V::Unit) =>
        {
            program_bytes(out, &[0])
        }
        (ProgramCode::Maybe(codec), V::Adt(value)) if value.get().0 == "std/prelude::Just" => {
            program_bytes(out, &[1])?;
            program_encode(value.get().1.clone(), *codec, codes, out)
        }
        (ProgramCode::Either(left, right), V::Adt(value)) => {
            let (tag, codec) = match value.get().0 {
                "std/prelude::Left" => (0, *left),
                "std/prelude::Right" => (1, *right),
                _ => return Err("program ABI: unexpected Either owner"),
            };
            program_bytes(out, &[tag])?;
            program_encode(value.get().1.clone(), codec, codes, out)
        }
        (ProgramCode::Function(_, _), value @ V::Fun(_)) => {
            let token = program_register(value, codec)?;
            program_bytes(out, &token.to_le_bytes())
        }
        (ProgramCode::Effect(_, _), value @ V::Effect(_)) => {
            let token = program_register(value, codec)?;
            program_bytes(out, &token.to_le_bytes())
        }
        (ProgramCode::Array(element), V::Array(values)) => {
            program_count(out, values.get().len())?;
            for value in values.get().iter() {
                program_encode(value.clone(), *element, codes, out)?;
            }
            Ok(())
        }
        (ProgramCode::List(element), list @ (V::ListEmpty | V::List(_))) => {
            let mut values = Vec::new();
            let mut cursor = &list;
            while let Some(cell) = cursor.list_cell() {
                values.push(cell.head.clone());
                cursor = &cell.tail;
            }
            program_count(out, values.len())?;
            for value in values {
                program_encode(value, *element, codes, out)?;
            }
            Ok(())
        }
        (ProgramCode::Record(fields), V::Record(values)) if values.get().len() == fields.len() => {
            for (name, codec) in fields {
                let value = values
                    .get()
                    .get(*name)
                    .ok_or("program ABI: result violates checked public type")?
                    .clone();
                program_encode(value, *codec, codes, out)?;
            }
            Ok(())
        }
        (ProgramCode::Parameter, V::Adt(value)) if value.get().0 == PROGRAM_HOST_VALUE => {
            match value.get().1 {
                V::Int(token) => program_bytes(
                    out,
                    &u32::try_from(token)
                        .map_err(|_| "program ABI: invalid host value")?
                        .to_le_bytes(),
                ),
                _ => Err("program ABI: invalid host value"),
            }
        }
        (ProgramCode::Adt(variants), V::Adt(value)) => {
            let index = variants
                .iter()
                .position(|(owner, _)| *owner == value.get().0)
                .ok_or("program ABI: unexpected variant owner")?;
            program_bytes(out, &(index as u32).to_le_bytes())?;
            match (variants[index].1, &value.get().1) {
                (Some(codec), payload) => program_encode(payload.clone(), codec, codes, out),
                (None, V::Unit) => Ok(()),
                (None, _) => Err("program ABI: result violates checked public type"),
            }
        }
        _ => Err("program ABI: result violates checked public type"),
    }
}
fn program_result(result: ProgramResult<Vec<u8>>) -> u32 {
    let (status, bytes) = match result {
        Ok(bytes) => (0, bytes),
        Err(message) => (1, message.as_bytes().to_vec()),
    };
    PROGRAM.with(|state| state.borrow_mut().output = bytes);
    status
}
// The loader supplies host entropy before initialization; a Map or Set
// hashes with it instead of an operating-system seed.
#[no_mangle]
pub extern "C" fn ssrg_hash_seed(low: u32, high: u32) {
    native_set_host_hash_seed(u64::from(low) | (u64::from(high) << 32));
}
#[no_mangle]
pub extern "C" fn ssrg_init() -> u32 {
    let fresh = PROGRAM.with(|s| !s.borrow().initialized && !s.borrow().closed);
    if !fresh {
        return program_result(Err("program ABI: instance already initialized or closed"));
    }
    if PROGRAM_TRACK_REFS {
        // Cell captures must be tracked before globals and decoded host leases
        // can allocate values. Admission limits cells to the closed data codec.
        enable_cycle_collection();
    }
    // Console operations suspend for the provider the loader was given.
    install_native_console_provider(program_console_provider);
    initialize_globals();
    PROGRAM.with(|state| state.borrow_mut().initialized = true);
    0
}
#[no_mangle]
pub extern "C" fn ssrg_input(length: u32) -> usize {
    PROGRAM.with(|state| {
        let mut state = state.borrow_mut();
        if state.closed || !state.initialized || length as usize > PROGRAM_MAX_BYTES {
            return 0;
        }
        state.input.resize(length as usize, 0);
        state.input.as_ptr() as usize
    })
}
#[no_mangle]
pub extern "C" fn ssrg_export(index: u32) -> u32 {
    let active = PROGRAM.with(|s| s.borrow().initialized && !s.borrow().closed);
    if !active {
        return program_result(Err("program ABI: closed instance"));
    }
    let result = program_export(index)
        .ok_or("program ABI: unknown export")
        .and_then(|(value, codec)| program_register(value, codec))
        .map(|token| token.to_le_bytes().to_vec());
    program_result(result)
}
#[no_mangle]
pub extern "C" fn ssrg_call(token: u32) -> u32 {
    let call = PROGRAM.with(|state| {
        let state = state.borrow();
        if state.closed {
            return Err("program ABI: closed instance");
        }
        let root = state
            .callbacks
            .get(&token)
            .ok_or("program ABI: detached callback")?;
        Ok((root.value.clone(), root.codec, state.input.clone()))
    });
    let result = call.and_then(|(function, codec, input)| {
        let codes = program_codecs();
        let ProgramCode::Function(parameter, result) = codes[codec] else {
            return Err("program ABI: root is not callable");
        };
        let mut bytes = input.as_slice();
        let argument = program_decode(&mut bytes, parameter, &codes)?;
        if !bytes.is_empty() {
            return Err("program ABI: trailing input bytes");
        }
        // No RefCell borrow or host callback survives this source stage.
        let value = function.apply(argument);
        let mut output = Vec::new();
        program_encode(value, result, &codes, &mut output)?;
        Ok(output)
    });
    program_result(result)
}
#[no_mangle]
pub extern "C" fn ssrg_detach(token: u32) {
    let value = PROGRAM.with(|state| state.borrow_mut().callbacks.remove(&token));
    drop(value);
}
#[no_mangle]
pub extern "C" fn ssrg_output_ptr() -> usize {
    PROGRAM.with(|state| state.borrow().output.as_ptr() as usize)
}
#[no_mangle]
pub extern "C" fn ssrg_output_len() -> usize {
    PROGRAM.with(|state| state.borrow().output.len())
}
#[no_mangle]
pub extern "C" fn ssrg_callbacks() -> usize {
    PROGRAM.with(|state| state.borrow().callbacks.len())
}
#[no_mangle]
pub extern "C" fn ssrg_live() -> usize {
    LIVE.with(Cell::get)
}
#[no_mangle]
pub extern "C" fn ssrg_dispose() -> usize {
    if PROGRAM_RUN.with(|run| run.borrow().is_some()) {
        // A raw caller must finish cancellation/cleanup before dropping roots.
        return usize::MAX;
    }
    let values = PROGRAM.with(|state| {
        let mut state = state.borrow_mut();
        state.closed = true;
        state.input = Vec::new();
        state.output = Vec::new();
        std::mem::take(&mut state.callbacks)
    });
    drop(values);
    clear_globals();
    clear_dictionaries();
    PROGRAM_HOSTS.with(|hosts| hosts.borrow_mut().clear());
    LIVE.with(Cell::get)
}

struct ProgramRun {
    machine: NativeMachine,
    failure: Option<usize>,
    success: Option<usize>,
    waiting: Option<ProgramHostRequest>,
}
thread_local! {
    static PROGRAM_RUN: RefCell<Option<ProgramRun>> = const { RefCell::new(None) };
}

#[no_mangle]
pub extern "C" fn ssrg_start(token: u32) -> u32 {
    let result = (|| {
        if PROGRAM_RUN.with(|run| run.borrow().is_some()) {
            return Err("program ABI: another root Effect is running");
        }
        let (plan, codec) = PROGRAM.with(|state| {
            let state = state.borrow();
            if !state.initialized || state.closed {
                return Err("program ABI: closed instance");
            }
            let root = state
                .callbacks
                .get(&token)
                .ok_or("program ABI: detached Effect")?;
            Ok((root.value.clone(), root.codec))
        })?;
        let codes = program_codecs();
        let ProgramCode::Effect(failure, success) = codes[codec] else {
            return Err("program ABI: root is not an Effect");
        };
        if !matches!(plan, V::Effect(_)) {
            return Err("program ABI: invalid checked Effect plan");
        }
        let run = ProgramRun {
            machine: NativeMachine::new(NativeContext::default(), plan),
            failure,
            success,
            waiting: None,
        };
        PROGRAM_RUN.with(|slot| *slot.borrow_mut() = Some(run));
        Ok(Vec::new())
    })();
    program_result(result)
}

#[no_mangle]
pub extern "C" fn ssrg_cancel() -> u32 {
    PROGRAM_RUN.with(|run| {
        if let Some(run) = run.borrow_mut().as_mut() {
            // Keep all continuation frames, captured values and registered
            // finalizers. The machine observes cancellation at a checkpoint.
            run.machine.context.cancelled = true;
            0
        } else {
            1
        }
    })
}

// The source location of a typed failure or a Defect, as
// `file:line:column`, or an empty text without one.
fn program_location(out: &mut Vec<u8>, source: Option<&'static NativeSource>) -> ProgramResult<()> {
    let location = source.map(ToString::to_string).unwrap_or_default();
    let count = u32::try_from(location.len())
        .map_err(|_| "program ABI: source location exceeds boundary limit")?;
    program_bytes(out, &count.to_le_bytes())?;
    program_bytes(out, location.as_bytes())
}
fn program_outcome(
    outcome: NativeOutcome,
    failure: Option<usize>,
    success: Option<usize>,
) -> ProgramResult<Vec<u8>> {
    let codes = program_codecs();
    let mut out = Vec::new();
    match outcome {
        Ok(value) => {
            program_bytes(&mut out, &[1])?;
            program_encode(
                value,
                success.ok_or("program ABI: Never success produced a value")?,
                &codes,
                &mut out,
            )?;
        }
        Err(NativeExit::Failure(error)) => {
            program_bytes(&mut out, &[2])?;
            program_location(&mut out, error.source)?;
            program_encode(
                error.value,
                failure.ok_or("program ABI: Never failure produced a value")?,
                &codes,
                &mut out,
            )?;
        }
        Err(NativeExit::Defect(messages)) => {
            program_bytes(&mut out, &[3])?;
            let count = u32::try_from(messages.len())
                .map_err(|_| "program ABI: too many Defect messages")?;
            program_bytes(&mut out, &count.to_le_bytes())?;
            for message in messages {
                program_location(&mut out, message.source)?;
                let bytes = message.as_bytes();
                let count = u32::try_from(bytes.len())
                    .map_err(|_| "program ABI: Defect message exceeds boundary limit")?;
                program_bytes(&mut out, &count.to_le_bytes())?;
                program_bytes(&mut out, bytes)?;
            }
        }
        Err(NativeExit::Cancelled) => program_bytes(&mut out, &[4])?,
    }
    Ok(out)
}

#[no_mangle]
pub extern "C" fn ssrg_poll(quantum: u32) -> u32 {
    let result = (|| {
        if !(1..=1024).contains(&quantum) {
            return Err("program ABI: invalid Effect quantum");
        }
        // No TLS borrow crosses a source callback or a result-root registration.
        let mut run = PROGRAM_RUN
            .with(|slot| slot.borrow_mut().take())
            .ok_or("program ABI: no running Effect")?;
        if let Some(request) = &run.waiting {
            let result = program_host_request(request);
            PROGRAM_RUN.with(|slot| *slot.borrow_mut() = Some(run));
            return result;
        }
        for _ in 0..quantum {
            match run.machine.turn() {
                NativeTurn::Runnable => {
                    if let Some(mut request) =
                        PROGRAM_HOST_PENDING.with(|pending| pending.borrow_mut().take())
                    {
                        // Native leaves yield at their checkpoint BEFORE the
                        // placeholder can reach Bind/Register/Scope frames.
                        request.masked = run.machine.context.masked
                            || run
                                .machine
                                .stack
                                .iter()
                                .any(|frame| matches!(frame, NativeFrame::Register(..)));
                        match program_host_request(&request) {
                            Ok(bytes) => {
                                run.waiting = Some(request);
                                PROGRAM_RUN.with(|slot| *slot.borrow_mut() = Some(run));
                                return Ok(bytes);
                            }
                            Err(message) => run
                                .machine
                                .resume(Err(NativeExit::defects(vec![message.into()]))),
                        }
                    }
                }
                NativeTurn::CloseScope(original, previous_mask) => {
                    run.machine.state = Some(run.machine.context.cleanup(
                        &mut run.machine.stack,
                        original,
                        Vec::new(),
                        previous_mask,
                    ));
                }
                NativeTurn::Complete(outcome) => {
                    return program_outcome(outcome, run.failure, run.success)
                }
                NativeTurn::ProcessSignalPull(_) => {
                    run.machine.resume(Err(NativeExit::defects(vec![
                        "program ABI: process signals are unavailable in WASM".into(),
                    ])));
                }
                NativeTurn::ChildProcess(_, _) => {
                    run.machine.resume(Err(NativeExit::defects(vec![
                        "program ABI: child processes are unavailable in WASM".into(),
                    ])));
                }
                NativeTurn::Operation(_, _)
                | NativeTurn::FileSystem(_, _)
                | NativeTurn::Stdin(_, _)
                | NativeTurn::Http(_)
                | NativeTurn::HttpNext(_)
                | NativeTurn::HttpWrite(_)
                | NativeTurn::HttpServerWait(_)
                | NativeTurn::WebSocket(..)
                | NativeTurn::External(..) => {
                    // Full target admission prevents these turns. Preserve the
                    // scope stack even for a violated internal contract.
                    run.machine.resume(Err(NativeExit::defects(vec![
                        "program ABI: unadmitted host operation".into(),
                    ])));
                }
            }
        }
        PROGRAM_RUN.with(|slot| *slot.borrow_mut() = Some(run));
        Ok(vec![0])
    })();
    program_result(result)
}

#[no_mangle]
pub extern "C" fn ssrg_runs() -> u32 {
    PROGRAM_RUN.with(|run| u32::from(run.borrow().is_some()))
}

// Each source callback and each cold invocation shares this managed marker.
// A weak lease never keeps a host reference alive by itself.
type ProgramHostLease = Weak<Node<BTreeMap<String, V>>>;
struct ProgramHostRequest {
    token: u32,
    codec: usize,
    arguments: Vec<V>,
    _lease: V,
    masked: bool,
    // A provider operation names no host callback and no codec.
    console: Option<NativeConsoleOperation>,
}
thread_local! {
    static PROGRAM_HOSTS: RefCell<BTreeMap<u32, ProgramHostLease>> = const { RefCell::new(BTreeMap::new()) };
    static PROGRAM_HOST_PENDING: RefCell<Option<ProgramHostRequest>> = const { RefCell::new(None) };
}
fn program_host_decode(token: u32, codec: usize) -> ProgramResult<V> {
    if token == 0 || PROGRAM_HOSTS.with(|hosts| hosts.borrow().contains_key(&token)) {
        return Err("program ABI: invalid/reused host callback token");
    }
    let arity = match &program_codecs()[codec] {
        ProgramCode::HostEffect(parameters, _, _) | ProgramCode::HostFunction(parameters, _) => {
            parameters.len()
        }
        _ => return Err("program ABI: invalid host callback codec"),
    };
    if arity == 0 {
        return Err("program ABI: a host function takes a source argument");
    }
    let marker = Shared::new(BTreeMap::from([
        ("token".into(), V::Int(i64::from(token))),
        ("codec".into(), V::Int(codec as i64)),
    ]));
    let weak = Rc::downgrade(
        marker
            .0
            .as_ref()
            .ok_or("program ABI: missing callback lease")?,
    );
    PROGRAM_HOSTS.with(|hosts| hosts.borrow_mut().insert(token, weak));
    // Captures: the lease, the arguments still to come, then those applied.
    Ok(V::fun(
        vec![V::Record(marker), V::Int(arity as i64)],
        program_host_apply,
    ))
}
fn program_host_apply(captures: &[V], argument: V) -> V {
    let mut next = captures.to_vec();
    next.push(argument);
    let V::Int(remaining) = captures[1] else {
        panic!("program ABI: invalid host arity lease");
    };
    if remaining > 1 {
        next[1] = V::Int(remaining - 1);
        return V::fun(next, program_host_apply);
    }
    let lease = next[0].clone();
    let arguments = next.split_off(2);
    let (V::Int(token), V::Int(codec)) = (lease.field("token"), lease.field("codec")) else {
        panic!("program ABI: invalid host callback lease");
    };
    if matches!(
        program_codecs()[codec as usize],
        ProgramCode::HostFunction(_, _)
    ) {
        // Released only after the reply, so the lease outlives the call.
        let value = program_host_function_call(token as u32, codec as usize, arguments);
        drop(lease);
        return value.unwrap_or_else(|message| panic!("{message}"));
    }
    let mut captures = vec![lease];
    captures.extend(arguments);
    V::leaf(captures, |captures, _| {
        let V::Int(token) = captures[0].field("token") else {
            return Err(NativeExit::defects(vec![
                "program ABI: invalid host token lease".into(),
            ]));
        };
        let V::Int(codec) = captures[0].field("codec") else {
            return Err(NativeExit::defects(vec![
                "program ABI: invalid host codec lease".into(),
            ]));
        };
        PROGRAM_HOST_PENDING.with(|pending| {
            *pending.borrow_mut() = Some(ProgramHostRequest {
                token: token as u32,
                codec: codec as usize,
                arguments: captures[1..].to_vec(),
                _lease: captures[0].clone(),
                masked: false,
                console: None,
            })
        });
        Ok(V::Unit)
    })
}
#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "seseragi")]
extern "C" {
    // Runs the host function with the encoded arguments and keeps its reply
    // in the loader; returns the reply's byte length.
    fn ssrg_host_call(token: u32, codec: u32, pointer: *const u8, length: u32) -> u32;
    // Copies the kept reply to `pointer`; 1 is a value and 3 a Defect text.
    fn ssrg_host_take(pointer: *mut u8) -> u32;
}
// Only a WASM loader supplies host functions; a native build of the same
// runtime (used to test it) answers every call with a Defect.
#[cfg(not(target_arch = "wasm32"))]
unsafe fn ssrg_host_call(_token: u32, _codec: u32, _pointer: *const u8, _length: u32) -> u32 {
    "host functions need the WASM loader".len() as u32
}
#[cfg(not(target_arch = "wasm32"))]
unsafe fn ssrg_host_take(pointer: *mut u8) -> u32 {
    let message = b"host functions need the WASM loader";
    std::ptr::copy_nonoverlapping(message.as_ptr(), pointer, message.len());
    3
}
// A synchronous host function is called in place. No RefCell borrow of the
// program state is held across the import, and the loader refuses calls
// back into this instance until it returns.
fn program_host_function_call(token: u32, codec: usize, arguments: Vec<V>) -> Result<V, String> {
    let codes = program_codecs();
    let ProgramCode::HostFunction(parameters, result) = &codes[codec] else {
        return Err("program ABI: invalid host function codec".into());
    };
    let mut input = Vec::new();
    for (argument, parameter) in arguments.into_iter().zip(parameters) {
        program_encode(argument, *parameter, &codes, &mut input).map_err(str::to_owned)?;
    }
    let length = unsafe { ssrg_host_call(token, codec as u32, input.as_ptr(), input.len() as u32) };
    let mut reply = vec![0u8; length as usize];
    let kind = unsafe { ssrg_host_take(reply.as_mut_ptr()) };
    match kind {
        1 => {
            let mut bytes = reply.as_slice();
            let value = program_decode(&mut bytes, *result, &codes).map_err(str::to_owned)?;
            if !bytes.is_empty() {
                return Err("program ABI: trailing host reply bytes".into());
            }
            Ok(value)
        }
        3 => Err(String::from_utf8(reply).unwrap_or_else(|_| "Host function failed".into())),
        _ => Err("program ABI: invalid host reply".into()),
    }
}
// A Console operation becomes a provider request at the same checkpoint as a
// host Effect, so acquisition and masked cleanup treat both alike.
fn program_console_provider(operation: NativeConsoleOperation, captures: &[V]) -> NativeOutcome {
    let arguments = match (operation, captures) {
        (NativeConsoleOperation::Flush, [V::Unit]) => Vec::new(),
        (NativeConsoleOperation::Flush, _) => {
            return Err(NativeExit::defects(vec![
                "program ABI: Console flush takes Unit".into(),
            ]))
        }
        (_, [V::Text(text)]) => vec![V::Text(text.clone())],
        _ => {
            return Err(NativeExit::defects(vec![
                "Console requires String; render values with Show first".into(),
            ]))
        }
    };
    PROGRAM_HOST_PENDING.with(|pending| {
        *pending.borrow_mut() = Some(ProgramHostRequest {
            token: 0,
            codec: 0,
            arguments,
            _lease: V::Unit,
            masked: false,
            console: Some(operation),
        })
    });
    Ok(V::Unit)
}
fn program_text(output: &mut Vec<u8>, text: &str) -> ProgramResult<()> {
    let length = u32::try_from(text.len()).map_err(|_| "program ABI: String exceeds boundary")?;
    program_bytes(output, &length.to_le_bytes())?;
    program_bytes(output, text.as_bytes())
}
fn program_console_request(
    operation: NativeConsoleOperation,
    request: &ProgramHostRequest,
) -> ProgramResult<Vec<u8>> {
    let mut output = vec![6, operation as u8, u8::from(request.masked)];
    for argument in &request.arguments {
        let V::Text(text) = argument else {
            return Err("program ABI: invalid Console argument");
        };
        program_text(&mut output, text.get())?;
    }
    Ok(output)
}
// ConsoleError crosses as `{kind, message}`, the shape both targets use.
fn program_console_outcome(kind: u32, bytes: &[u8]) -> ProgramResult<NativeOutcome> {
    let mut input = bytes;
    let mut text = |input: &mut &[u8]| -> ProgramResult<V> {
        let size = program_u32(input)? as usize;
        let text = std::str::from_utf8(program_take(input, size)?)
            .map_err(|_| "invalid Console provider UTF-8")?;
        Ok(V::text(text))
    };
    let outcome = match kind {
        1 => Ok(V::Unit),
        2 => {
            let kind = text(&mut input)?;
            let message = text(&mut input)?;
            Err(NativeExit::failure(V::Record(Shared::new(BTreeMap::from(
                [("kind".into(), kind), ("message".into(), message)],
            )))))
        }
        3 | 4 => return program_host_outcome(kind, bytes, None),
        _ => return Err("invalid Console provider response tag"),
    };
    if !input.is_empty() {
        return Err("trailing Console provider response bytes");
    }
    Ok(outcome)
}
fn program_host_request(request: &ProgramHostRequest) -> ProgramResult<Vec<u8>> {
    if let Some(operation) = request.console {
        return program_console_request(operation, request);
    }
    let codes = program_codecs();
    let ProgramCode::HostEffect(parameters, _, _) = &codes[request.codec] else {
        return Err("program ABI: invalid host request codec");
    };
    let mut output = vec![5];
    program_bytes(&mut output, &request.token.to_le_bytes())?;
    program_bytes(&mut output, &(request.codec as u32).to_le_bytes())?;
    program_bytes(&mut output, &[u8::from(request.masked)])?;
    for (argument, parameter) in request.arguments.iter().zip(parameters) {
        program_encode(argument.clone(), *parameter, &codes, &mut output)?;
    }
    Ok(output)
}
fn program_host_outcome(
    kind: u32,
    bytes: &[u8],
    codec: Option<usize>,
) -> ProgramResult<NativeOutcome> {
    let codes = program_codecs();
    // Only a Defect or a cancellation answers a provider operation here.
    let (failure, success) = match codec.map(|codec| codes[codec].clone()) {
        Some(ProgramCode::HostEffect(_, failure, success)) => (failure, success),
        None if matches!(kind, 3 | 4) => (None, None),
        _ => return Err("program ABI: invalid host response codec"),
    };
    let mut input = bytes;
    let outcome = match kind {
        1 => Ok(program_decode(
            &mut input,
            success.ok_or("host callback returned Never success")?,
            &codes,
        )?),
        2 => Err(NativeExit::failure(program_decode(
            &mut input,
            failure.ok_or("host callback returned Never failure")?,
            &codes,
        )?)),
        3 => {
            let count = program_u32(&mut input)?;
            if count == 0 || count as usize > input.len() / 4 {
                return Err("invalid host Defect count");
            }
            let mut messages = Vec::new();
            for _ in 0..count {
                let size = program_u32(&mut input)? as usize;
                messages.push(
                    std::str::from_utf8(program_take(&mut input, size)?)
                        .map_err(|_| "invalid host Defect UTF-8")?
                        .to_owned(),
                );
            }
            Err(NativeExit::defects(messages))
        }
        4 => Err(NativeExit::Cancelled),
        _ => return Err("invalid host response tag"),
    };
    if !input.is_empty() {
        return Err("trailing host response bytes");
    }
    Ok(outcome)
}
#[no_mangle]
pub extern "C" fn ssrg_host_reply(kind: u32) -> u32 {
    let bytes = PROGRAM.with(|state| state.borrow().input.clone());
    PROGRAM_RUN.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(run) = slot.as_mut() else { return 1 };
        let Some(request) = run.waiting.take() else {
            return 1;
        };
        let mut outcome = if kind == 4 && (request.masked || !run.machine.context.cancelled) {
            Err("host callback cancelled outside an unmasked cancellation request")
        } else if request.console.is_some() {
            program_console_outcome(kind, &bytes)
        } else {
            program_host_outcome(kind, &bytes, Some(request.codec))
        }
        .unwrap_or_else(|message| Err(NativeExit::defects(vec![message.into()])));
        // Acquisition succeeds into Register BEFORE observing cancellation.
        // Unmasked host success is a cancellation boundary of its own.
        if !request.masked && run.machine.context.cancelled && outcome.is_ok() {
            outcome = Err(NativeExit::Cancelled);
        }
        run.machine.resume(outcome);
        0
    })
}
#[no_mangle]
pub extern "C" fn ssrg_hosts() -> u32 {
    let bytes = PROGRAM_HOSTS.with(|hosts| {
        let mut hosts = hosts.borrow_mut();
        hosts.retain(|_, lease| lease.strong_count() > 0);
        let mut bytes = Vec::new();
        program_bytes(&mut bytes, &(hosts.len() as u32).to_le_bytes())?;
        for token in hosts.keys() {
            program_bytes(&mut bytes, &token.to_le_bytes())?;
        }
        Ok(bytes)
    });
    program_result(bytes)
}
