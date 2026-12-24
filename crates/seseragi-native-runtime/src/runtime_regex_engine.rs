enum NativeRegexInstruction {
    Consume(NativeRegexMatcher, usize),
    Jump(usize),
    Split(usize, usize),
    Save(usize, usize),
    Assert(NativeRegexAssertion, usize),
    Reset(usize, usize),
    CounterSplit {
        counter: usize,
        minimum: i64,
        maximum: Option<i64>,
        body: usize,
        exit: usize,
        slots: Vec<usize>,
    },
    Increment(usize, usize),
    Accept,
}

struct NativeRegexFragment {
    start: usize,
    exits: Vec<(usize, bool)>,
}

#[derive(Clone)]
struct NativeRegexThread {
    instruction: usize,
    start: usize,
    captures: Vec<Option<usize>>,
    counts: Vec<i64>,
    iteration_starts: Vec<Option<usize>>,
    iteration_captures: Vec<Option<Vec<Option<usize>>>>,
}

struct NativeRegexMatch {
    start: usize,
    end: usize,
    captures: Vec<Option<usize>>,
}

impl NativeRegexNode {
    fn capture_slots(&self, slots: &mut Vec<usize>) {
        match self {
            Self::Capture(index, child) => {
                slots.extend([index * 2, index * 2 + 1]);
                child.capture_slots(slots);
            }
            Self::Concat(children) | Self::Alternate(children) => {
                for child in children {
                    child.capture_slots(slots);
                }
            }
            Self::Repeat(child, _, _) => child.capture_slots(slots),
            _ => {}
        }
    }
}

impl NativeRegex {
    fn emit(&mut self, instruction: NativeRegexInstruction) -> usize {
        let index = self.instructions.len();
        self.instructions.push(instruction);
        index
    }

    fn patch(&mut self, exits: Vec<(usize, bool)>, target: usize) {
        for (index, exit) in exits {
            let next = match &mut self.instructions[index] {
                NativeRegexInstruction::CounterSplit { exit: next, .. } if exit => next,
                NativeRegexInstruction::Consume(_, next)
                | NativeRegexInstruction::Jump(next)
                | NativeRegexInstruction::Save(_, next)
                | NativeRegexInstruction::Assert(_, next)
                | NativeRegexInstruction::Reset(_, next)
                    if !exit =>
                {
                    next
                }
                _ => panic!("invalid Regex compiler patch"),
            };
            *next = target;
        }
    }

    fn compile_node(&mut self, node: &NativeRegexNode) -> NativeRegexFragment {
        use NativeRegexInstruction as I;
        use NativeRegexNode as N;
        let single = match node {
            N::Empty => Some(I::Jump(usize::MAX)),
            N::Consume(matcher) => Some(I::Consume(matcher.clone(), usize::MAX)),
            N::Assert(assertion) => Some(I::Assert(*assertion, usize::MAX)),
            _ => None,
        };
        if let Some(instruction) = single {
            let start = self.emit(instruction);
            return NativeRegexFragment {
                start,
                exits: vec![(start, false)],
            };
        }
        match node {
            N::Concat(parts) => {
                let mut result = self.compile_node(&parts[0]);
                for part in &parts[1..] {
                    let next = self.compile_node(part);
                    self.patch(result.exits, next.start);
                    result.exits = next.exits;
                }
                result
            }
            N::Alternate(branches) => {
                let mut fragments: Vec<_> = branches
                    .iter()
                    .map(|branch| self.compile_node(branch))
                    .collect();
                let mut result = fragments.pop().unwrap();
                for mut first in fragments.into_iter().rev() {
                    let start = self.emit(I::Split(first.start, result.start));
                    first.exits.extend(result.exits);
                    result = NativeRegexFragment {
                        start,
                        exits: first.exits,
                    };
                }
                result
            }
            N::Capture(index, child) => {
                let open = self.emit(I::Save(index * 2, usize::MAX));
                let body = self.compile_node(child);
                let close = self.emit(I::Save(index * 2 + 1, usize::MAX));
                self.patch(vec![(open, false)], body.start);
                self.patch(body.exits, close);
                NativeRegexFragment {
                    start: open,
                    exits: vec![(close, false)],
                }
            }
            N::Repeat(child, minimum, maximum) => {
                let counter = self.counter_count;
                self.counter_count += 1;
                let reset = self.emit(I::Reset(counter, usize::MAX));
                let mut slots = vec![];
                child.capture_slots(&mut slots);
                let split = self.emit(I::CounterSplit {
                    counter,
                    minimum: *minimum,
                    maximum: *maximum,
                    body: usize::MAX,
                    exit: usize::MAX,
                    slots,
                });
                let body = self.compile_node(child);
                let increment = self.emit(I::Increment(counter, split));
                self.patch(vec![(reset, false)], split);
                let I::CounterSplit { body: target, .. } = &mut self.instructions[split] else {
                    unreachable!()
                };
                *target = body.start;
                self.patch(body.exits, increment);
                NativeRegexFragment {
                    start: reset,
                    exits: vec![(split, true)],
                }
            }
            _ => unreachable!(),
        }
    }

    fn assertion_matches(
        &self,
        assertion: NativeRegexAssertion,
        position: usize,
        input: &[char],
    ) -> bool {
        use NativeRegexAssertion::*;
        match assertion {
            AbsoluteStart => position == 0,
            AbsoluteEnd => position == input.len(),
            Start if !self.options.multiline => position == 0,
            End if !self.options.multiline => position == input.len(),
            Start => {
                position == 0
                    || (native_regex_line_terminator(input[position - 1])
                        && !(input[position - 1] == '\r' && input.get(position) == Some(&'\n')))
            }
            End => {
                position == input.len()
                    || (native_regex_line_terminator(input[position])
                        && !(input[position] == '\n'
                            && position.checked_sub(1).map(|i| input[i]) == Some('\r')))
            }
        }
    }
}

// The threads reached at one position. Only whether an iteration has consumed
// input decides what follows, so where it started must not tell threads apart:
// that would add a state per scalar.
enum NativeRegexSeen {
    Gen { marks: Vec<u32>, current: u32 },
    One(std::collections::HashSet<(usize, i64, bool)>),
    Many(std::collections::HashSet<(usize, Vec<(i64, bool)>)>),
}

impl NativeRegexSeen {
    fn new(instruction_count: usize, counter_count: usize) -> Self {
        match counter_count {
            0 => Self::Gen {
                marks: vec![0; instruction_count],
                current: 0,
            },
            1 => Self::One(std::collections::HashSet::new()),
            _ => Self::Many(std::collections::HashSet::new()),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Gen { marks, current } => {
                if *current == u32::MAX {
                    marks.fill(0);
                    *current = 1;
                } else {
                    *current += 1;
                }
            }
            Self::One(set) => set.clear(),
            Self::Many(set) => set.clear(),
        }
    }

    fn insert(&mut self, thread: &NativeRegexThread, position: usize) -> bool {
        match self {
            Self::Gen { marks, current } => {
                let slot = &mut marks[thread.instruction];
                if *slot == *current {
                    false
                } else {
                    *slot = *current;
                    true
                }
            }
            Self::One(set) => set.insert((
                thread.instruction,
                thread.counts[0],
                thread.iteration_starts[0] == Some(position),
            )),
            Self::Many(set) => set.insert((
                thread.instruction,
                thread
                    .counts
                    .iter()
                    .zip(&thread.iteration_starts)
                    .map(|(count, start)| (*count, *start == Some(position)))
                    .collect(),
            )),
        }
    }
}

struct NativeRegexScratch {
    seen: NativeRegexSeen,
    stack: Vec<NativeRegexThread>,
    consuming: Vec<NativeRegexThread>,
    seeds: Vec<NativeRegexThread>,
    next_seeds: Vec<NativeRegexThread>,
}

impl NativeRegexScratch {
    fn new(regex: &NativeRegex) -> Self {
        Self {
            seen: NativeRegexSeen::new(regex.instructions.len(), regex.counter_count),
            stack: Vec::new(),
            consuming: Vec::new(),
            seeds: Vec::new(),
            next_seeds: Vec::new(),
        }
    }
}

impl NativeRegex {
    fn closure(
        &self,
        input: &[char],
        position: usize,
        scratch: &mut NativeRegexScratch,
        mut matched: Option<NativeRegexMatch>,
    ) -> Option<NativeRegexMatch> {
        use NativeRegexInstruction as I;
        scratch.stack.clear();
        scratch.consuming.clear();
        scratch.seen.reset();
        for thread in scratch.seeds.drain(..).rev() {
            scratch.stack.push(thread);
        }
        let mut cutoff = None;
        while let Some(mut thread) = scratch.stack.pop() {
            if matched.as_ref().is_some_and(|m| thread.start > m.start)
                || cutoff.is_some_and(|c| thread.start >= c)
            {
                continue;
            }
            if !scratch.seen.insert(&thread, position) {
                continue;
            }
            match &self.instructions[thread.instruction] {
                I::Consume(_, _) => scratch.consuming.push(thread),
                I::Jump(next) => {
                    thread.instruction = *next;
                    scratch.stack.push(thread);
                }
                I::Split(first, second) => {
                    let mut rest = thread.clone();
                    rest.instruction = *second;
                    thread.instruction = *first;
                    scratch.stack.push(rest);
                    scratch.stack.push(thread);
                }
                I::Save(slot, next) => {
                    thread.instruction = *next;
                    thread.captures[*slot] = Some(position);
                    scratch.stack.push(thread);
                }
                I::Assert(assertion, next) => {
                    if self.assertion_matches(*assertion, position, input) {
                        thread.instruction = *next;
                        scratch.stack.push(thread);
                    }
                }
                I::Reset(counter, next) => {
                    thread.instruction = *next;
                    thread.counts[*counter] = 0;
                    thread.iteration_starts[*counter] = None;
                    thread.iteration_captures[*counter] = None;
                    scratch.stack.push(thread);
                }
                I::CounterSplit {
                    counter,
                    minimum,
                    maximum,
                    body,
                    exit,
                    slots,
                } => {
                    let count = thread.counts[*counter];
                    let enter_body = count < *minimum || maximum.is_none_or(|m| count < m);
                    if count >= *minimum {
                        let mut exiting = thread.clone();
                        exiting.exit_counter(*counter, *exit);
                        scratch.stack.push(exiting);
                    }
                    if enter_body {
                        thread.instruction = *body;
                        thread.iteration_captures[*counter] = Some(thread.captures.clone());
                        for &slot in slots {
                            thread.captures[slot] = None;
                        }
                        thread.iteration_starts[*counter] = Some(position);
                        scratch.stack.push(thread);
                    }
                }
                I::Increment(counter, split) => {
                    let previous = thread.counts[*counter];
                    let I::CounterSplit {
                        minimum,
                        maximum,
                        exit,
                        ..
                    } = &self.instructions[*split]
                    else {
                        unreachable!()
                    };
                    let count = (previous + 1).min(maximum.unwrap_or(*minimum));
                    if thread.iteration_starts[*counter] == Some(position) {
                        if previous >= *minimum {
                            if let Some(captures) = thread.iteration_captures[*counter].take() {
                                thread.captures = captures;
                            }
                        }
                        thread.exit_counter(*counter, *exit);
                    } else {
                        thread.instruction = *split;
                        thread.counts[*counter] = count;
                    }
                    scratch.stack.push(thread);
                }
                I::Accept => {
                    cutoff = Some(thread.start);
                    matched = Some(NativeRegexMatch {
                        start: thread.start,
                        end: position,
                        captures: thread.captures,
                    });
                }
            }
        }
        matched
    }

    fn find(&self, input: &[char]) -> Option<NativeRegexMatch> {
        let mut scratch = NativeRegexScratch::new(self);
        self.find_from_with_scratch(input, 0, &mut scratch)
    }

    fn find_from_with_scratch(
        &self,
        input: &[char],
        first_start: usize,
        scratch: &mut NativeRegexScratch,
    ) -> Option<NativeRegexMatch> {
        scratch.seeds.clear();
        let mut matched = None;
        for position in first_start..=input.len() {
            if matched.is_none() {
                scratch.seeds.push(NativeRegexThread {
                    instruction: self.start,
                    start: position,
                    captures: if self.capture_count == 0 {
                        Vec::new()
                    } else {
                        vec![None; self.capture_count * 2]
                    },
                    counts: if self.counter_count == 0 {
                        Vec::new()
                    } else {
                        vec![-1; self.counter_count]
                    },
                    iteration_starts: if self.counter_count == 0 {
                        Vec::new()
                    } else {
                        vec![None; self.counter_count]
                    },
                    iteration_captures: if self.counter_count == 0 {
                        Vec::new()
                    } else {
                        vec![None; self.counter_count]
                    },
                });
            }
            matched = self.closure(input, position, scratch, matched);
            if position == input.len() {
                return matched;
            }
            scratch.next_seeds.clear();
            let scalar = input[position];
            for mut thread in scratch.consuming.drain(..) {
                if matched.as_ref().is_some_and(|m| thread.start > m.start) {
                    continue;
                }
                let NativeRegexInstruction::Consume(matcher, next) =
                    &self.instructions[thread.instruction]
                else {
                    unreachable!()
                };
                if matcher.matches(scalar, self.options) {
                    thread.instruction = *next;
                    scratch.next_seeds.push(thread);
                }
            }
            std::mem::swap(&mut scratch.seeds, &mut scratch.next_seeds);
            if scratch.seeds.is_empty() && matched.is_some() {
                return matched;
            }
        }
        matched
    }

    fn find_all(&self, input: &[char]) -> Vec<NativeRegexMatch> {
        let mut scratch = NativeRegexScratch::new(self);
        let mut matches = Vec::new();
        let mut next = 0;
        while next <= input.len() {
            let Some(matched) = self.find_from_with_scratch(input, next, &mut scratch) else {
                break;
            };
            let (start, end) = (matched.start, matched.end);
            matches.push(matched);
            if end > start {
                next = end;
            } else if end < input.len() {
                next = end + 1;
            } else {
                break;
            }
        }
        matches
    }
}

impl NativeRegexThread {
    fn exit_counter(&mut self, counter: usize, exit: usize) {
        self.instruction = exit;
        self.counts[counter] = -1;
        self.iteration_starts[counter] = None;
        self.iteration_captures[counter] = None;
    }
}
