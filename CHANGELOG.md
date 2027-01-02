# Change Log

## [0.99.3] - 2027-01-02

### Fixed

- Array and collection literals passed to generic functions let elements with different or omitted fields decide the type parameter, regardless of element order (#2863, #2878, #2880).
- The formatter accounts for indentation when deciding whether to break parenthesized expressions placed on the line after `=` (#2871).
- Native `std/stdin` line reads resume from the start of the partial line when cancelled mid-line (#2872).

### Tests

- Sweep all standalone `examples/spec/fixtures/rust-backend` fixtures through a single strict `tsc --noEmit` invocation in a parallel CI job (`strict-ts-fixtures`), tracking known remaining failures by exact error code and count (#2835).

## [0.99.2] - 2027-01-02

### Fixed

- A literal passed straight to a function takes the declared type of the parameter. `take [{ f: 2, y: 1 }, { y: 1 }]` is accepted for `Array<{ f?: Int, y: Int }>`, and so is `{ o: { y: 1 } }` for `{ o: { f?: Int, y: Int } }` (#2837).
- A record literal passed to a generic function takes the declared types of the fields that no type parameter decides. `gen { o: { y: 3 }, a: 1 }` is accepted for `{ o: { f?: Int, y: Int }, a: A }` (#2858).
- `effects.succeed` and `effects.fail` in the body of an `effect fn` accept a record without the optional fields of the declared type. `effect fn load u: Int -> { f?: Int, y: Int } = effects.succeed ({ y: u })` was rejected (#2864).
- A `let` with a type annotation in a `do` block no longer reads a field that the type of its value does not show. `let v: { f?: Int, y: Int } = hidden 5` gives `Nothing` for `v.f` even if the record holds an `f` of another type (#2850).
- The generated TypeScript passes a strict type check for `http.emptyBody`, `http.bytesBody`, and recursive functions that are generic or return a type of the same module (#2853, #2835).
- The editor's rename no longer breaks code. Renaming a trait method keeps explicit type arguments, as in `tag<Int> 1`. Renaming a newtype changes its type and its constructor together. The `self` receiver of an `impl` can no longer be renamed (#2868).

## [0.99.1] - 2027-01-02

### Fixed

- A record passed to a generic function takes the record type that the whole call fixes. Calls such as `reduce { y: 0 }`, where the result has more optional fields, did not compile on native (#2818).
- A record literal passed to a generic function no longer fixes a type that a later argument does not have. `map.insert 1 { y: 9 } (map.insert 3 { y: 3 } values)` is accepted where the items of `values` have more optional fields (#2833).
- A record, array or list literal in a comparison takes the type of the other operand. `a == { m: Nothing }`, `a == []` and a literal without an optional field were rejected (#2834).
- The generated TypeScript passes a strict type check for `map.insert` with a record literal or `Nothing`, `==` on records, `maybe.withDefault`, `maybe.orElse`, `list.append` and `list.concat` with literals, generic functions that take a `Range<A>`, and functions that call each other (#2826, #2832).
- On the TypeScript target, a `std/stdin` read that starts right after another read was cancelled no longer loses input or fails as a concurrent read (#2821).
- On the TypeScript target, opening a PostgreSQL pool rejects a `maxConnections` value above 2147483647, as on native (#2828).
- `seseragi format` breaks a long pipeline in an array element or a record field before each `|>` (#2822).
- `seseragi format` puts a short custom operator declaration on one line, and breaks a long one before `->`, also after `pub` or `deprecated` (#2843, #2847).

## [0.99.0] - 2027-01-01

### Changed

- A function that needs a record field can no longer be used as a function type whose parameter does not have that field. Such a program passed the type check and then stopped with a Defect. To fix a rejected program, add the field to the parameter of the function type, or make it optional (`x?: Int`) in the function. A function that needs fewer fields than the function type passes is now accepted (#2819).
- In a call of a generic function, an `if` or `match` whose branches have different record types is rejected in some calls that passed before. `let` already rejects such branches. Give the branches the same type (#2819).
- `seseragi format` puts one blank line between top-level declarations on separate lines. Consecutive `import` lines stay as they are (#2796).

### Fixed

- `seseragi format` breaks a long pipeline inside parentheses before each `|>`. In a tuple, only the items that do not fit are broken (#2800).

## [0.98.5] - 2027-01-01

### Fixed

- A field that a record type hides no longer shows up as an optional field of another type when a function goes to a generic function such as `map`, or a value to a generic struct. A value of the wrong type could come out of it (#2815).
- Nested `if` expressions whose branches are tuples no longer double the time of the type check at each level when one has an error (#2811).
- Nested array and list literals with an element of the wrong type no longer double the time of the type check at each level (#2812).

## [0.98.4] - 2027-01-01

### Changed

- The `compatibility` part of `<output>.report.json` has schema 2. Each declaration lists its own types and the `references` to others, and `privateDeclarations` holds those that are not exported. The schema of the surrounding conversion report stays 1 (#2807).

### Fixed

- `seseragi dts convert` takes time and writes a report in proportion to the number of declarations. Linked types made both grow with its square (#2807).
- Nested blocks, `match` and `do` no longer double the parser's work at each level. Short programs with about eight or more levels could fail with `SES-P0002` (#2804).
- Nested `if` expressions whose branches have a type error no longer double the time of the type check at each level (#2808).
- On Windows, file operations report the same kinds of failures as on other systems. A path below a file gives `NotADirectory`, and reading a directory gives `IsADirectory` (#2778).
- On Node.js, `seseragi benchmark` rejects a baseline that is not valid UTF-8. It replaced the invalid bytes, so one case could be reported as both added and removed (#2797).

## [0.98.3] - 2027-01-01

### Changed

- Projects with many modules that import one another need less memory and time to check. A chain of 600 modules needs about 60 MiB instead of 850 MiB, and about a third of the time (#2779).

### Fixed

- The Playground reports unresolved imports, import cycles and undeclared dependencies with the codes of the CLI and at the specifier. An import that names its own package resolves through `[exports]` (#2784).
- `seseragi format` removes line breaks before the `=` of a short `type`, `newtype` or `alias` that follows a semicolon on the same line (#2776).
- `seseragi format` keeps the line break before the closing `}` of a `match` whose first arm is on the line of the `{` (#2792).
- On Node.js, `std/sse` drops only the first byte order mark of a stream, wherever the chunks are split. When the mark was split, a second one was lost too, which changed the events and errors (#2773).
- On Node.js, `seseragi benchmark --save-baseline` follows the path as given, as the native target does. It shortened `link/../base` and `base/`, so it could replace a different file (#2775).

## [0.98.2] - 2027-01-01

### Changed

- Two interrupt or terminate signals of the same kind within 0.5 seconds count as one. A terminal sends Ctrl-C both to `seseragi` and to the program, and `seseragi` now passes it on. To force a program to stop, press Ctrl-C again after that time (#2762).
- Projects with many modules that import one another are checked faster. A chain of 300 modules takes less than half the work (#2779).

### Fixed

- Stopping only `seseragi`, for example with `kill`, also stops the program it runs, after its finalizers. This applies to `run`, `test`, `benchmark` and `doc --test`. The program kept running after SIGTERM, and SIGINT had no effect. Windows is unchanged (#2762).
- `seseragi format` removes line breaks inside a `let` or `fn` declaration that follows a semicolon on the same line, as it does for other declarations (#2765).
- On JavaScript targets, a short value from a server-sent event no longer keeps the whole chunk it arrived in, nor does an unfinished line (#2767).
- `seseragi doc --help` and `seseragi options --json` say that `--target` comes from `[test].target`, then `[run].target`. They said that the default was `node` (#2780).
- In the editor, expanding the selection inside a `` `[...] `` list selects its elements without the `[` (#2759).
- In the editor, comments, declarations and imports that end with a multibyte character can be folded (#2764).

## [0.98.1] - 2027-01-01

### Changed

- `seseragi doc` writes signatures as in the source, such as `type Tree<A>` instead of `type Tree: forall A. Tree<_>`. The `signature` in `search-index.json` changes too. It also warns when the package has no `[exports]` (#2754).

### Fixed

- `seseragi doc` includes the comment of a `pub let`, and of a function, type or trait that a module publishes again with `pub import`. Both were missing without a warning (#2754).
- In `maps.empty () == known`, and in other comparisons with a call whose type arguments are open, the other operand fixes the type. The comparison did not compile, though a function that took the same two values did (#2755).
- Writing a module's type where a value is needed, as in `maps.size maps.Map`, or a value where a type is needed, now says what the module exports the name as. The error said that the module had no such export. `(maps.empty (): maps.Map<String, Int>)` now gets the advice to write the type on a `let` (#2756).

## [0.98.0] - 2027-01-01

### Changed

- A single web file whose `main` requires a service without a browser provider, such as `FileSystem`, no longer builds. It built before, and it ran as long as it did not use the service. Remove the service from the `with` of `main` (#2748).

### Fixed

- A single file built with `--target web` uses the default providers, so a program that needs `Clock`, `Storage` or `Navigation` starts in the browser (#2748).
- A program whose `main` takes the same service under two names starts on `process` and `web`. The names share one provider (#2751).
- Resetting a form no longer moves a control bound with `bindValue` or `bindChecked` away from its Signal, and a `select` returns to the option of its `value`, not to the first one (#2745).
- `locationSignal` of `std/web/navigation` no longer stays at an earlier location when the location changes while an observer runs, such as when the observer redirects (#2746).

## [0.97.1] - 2027-01-01

### Fixed

- Keys that an input method takes, such as the Enter that ends a Japanese composition, no longer reach `onKeyDown` and `onKeyUp`. In the Playground that Enter no longer names a file, moves the editor's search, or opens a search result (#2742).
- In the Tour, the browser's Select All command selects the source on WebKit, so typing replaces it. It selected the whole page (#2740).

## [0.97.0] - 2027-01-01

### Changed

- The `Random` that `seseragi test` provides follows the same algorithm as `seseragi run`, so one seed gives the same values in both. `property` passes integers from `-2^52` to `2^52-1` instead of 32-bit ones. A test that expects particular values for a fixed `--seed` needs new values (#2583).
- A `std/websocket/server` connection accepts messages of up to 16 MiB on Bun, Node and native. Node took up to 100 MiB, and native had no limit. A longer message closes the connection with code 1009, and `messages` fails with `WebSocketConnectionFailed` (#2717).

### Fixed

- On Bun and native, `messages` of a `std/websocket/server` connection fails with `WebSocketConnectionFailed` when the peer sends a frame that breaks the protocol, as on Node. It ended normally with a close of code 1006 (#2717).

## [0.96.11] - 2027-01-01

### Changed

- While `seseragi dev` waits, it reads only the files that can have changed, so an app with large public assets no longer keeps the CPU busy (#2728).

### Fixed

- Text with a lone surrogate no longer becomes a `String`. `std/web/storage` `get` fails with `StorageUnavailable` for such a value and `keys` leaves such a key out. Such text from a provider is a defect, and inside a failure U+FFFD replaces the lone surrogate (#2730).
- In DOM events, U+FFFD replaces a lone surrogate in the value of `onInput` and `onChange` and in `key`. When an input method sends one character in two `input` events, `onInput` waits for the whole character (#2731).
- A string that a program WASM module passes to JavaScript keeps a leading U+FEFF (#2732).
- A program that a second termination signal or the end of `shutdown_grace_ms` forces to stop says so on standard error (#2735).

## [0.96.10] - 2026-12-31

### Changed

- The language server answers semantic token and document symbol requests, and refreshes the diagnostics after an edit, in time proportional to the length of a file, instead of its square (#2708, #2712).
- After an edit, the language server sends diagnostics only for the documents whose diagnostics can have changed, and a project with many files in one directory loads faster (#2719).
- `seseragi doc`, `build` and `run` no longer go through the source again for each declaration, so a file with many declarations takes less time (#2722).
- `seseragi build --target process` with source maps reads the maps once and emits several modules at a time, so a package with many files builds faster (#2725).
- Adding many parts to a `std/http/multipart` form no longer slows down with the square of their number (#2711).

### Fixed

- A `std/websocket` connection whose receive buffer is full no longer fails with `WebSocketBufferOverflow` when the peer closes it. The waiting messages and the close arrive (#2714).
- Cancelling a send of a `std/websocket/server` connection on Bun and Node closes the connection and drops the waiting sends, as on native (#2716).

## [0.96.9] - 2026-12-31

### Changed

- Formatting a file with many declarations, or with a long `do` or block, no longer slows down with the square of its size (#2700).
- Checking a module with many functions or types that derive `Eq`, `Ord` or `Hash` no longer slows down with the square of their number (#2702).

### Fixed

- The formatter joins a line break after `for` and before its `<-`, and the line breaks in the header of a short `let` inside a block, so that they always take the same layout (#2608, #2691).
- On the process and web targets, a short path segment, fragment, query entry or origin taken from a URL no longer keeps the whole URL in memory. The same holds for the path and query of an HTTP server request, and for the scheme in an `UnsupportedHttpScheme` error (#2694).
- The language server exits with status 1 when `exit` arrives without a `shutdown` before it. After `shutdown` it refuses requests and ignores notifications (#2703).
- On the native target, a WebSocket frame whose payload length is written in a longer form than needed closes the connection with code 1002 (#2705).

## [0.96.8] - 2026-12-31

### Changed

- Mounting a page with many bindings to an `elementRef` no longer slows down with the square of their number (#2692).

### Fixed

- `Map`, `Set` and JSON objects no longer slow down with the square of their size when many keys are strings with the same hash, which input from outside could contain. Adding a tuple key to a `Map` takes about 1.4 to 1.8 times as long as before (#2686).
- On the process and web targets, a short string or field name taken from `json.parse` no longer keeps the whole input in memory. Parsing JSON made mostly of strings takes up to about 2.5 times as long as before (#2672).
- The language server accepts any letter case in the `Content-Length` header, and refuses a message larger than 64 MiB instead of running out of memory (#2689).

## [0.96.7] - 2026-12-31

### Changed

- Updating a `Signal` no longer slows down with the number of subscriptions that do not depend on it (#2677).
- Sending a large HTTP body on the process and web targets, and reading a server-sent event with a long line on every target, now take time in proportion to their size (#2682).

### Fixed

- On macOS and Linux, `fs.list`, `fs.canonicalize`, temporary files, and `process.currentDirectory` no longer return a path to another file when a name contains `\` or is not UTF-8, so removing a listed file no longer removes another one. They fail instead (#2683).
- `path.normalize` no longer turns a relative path such as `./C:/a` into the absolute `C:/a`, and `fs.list` returns `./a:b` for a file named `a:b` in the current directory (#2683).
- Native programs report command-line arguments and environment values that are not UTF-8 as typed errors (#2683).
- On the native target, layers of JSON decoders and codecs are limited only by the stack, as on the process target (#2680).

## [0.96.6] - 2026-12-31

### Changed

- `std/fs` leaves `..` to the operating system, so `link/../file` names the file beside the target of the link. A path through a directory that does not exist, such as `none/../file`, is now `FileNotFound`; call `path.normalize` first to drop `..` by its text alone. A relative `ExecutablePath` follows the same rule (#2663).
- Ordinary writes of `std/fs` no longer wait for the disk, which took milliseconds for each write with Node and on the native target on macOS. `writeAtomic` still waits (#2665).
- `Map` and `Set` no longer slow down with `Int` keys that do not fit in 32 bits, which could all collide. The same holds for tuples and `deriving Hash`. The numbers that `hash` returns change (#2662).
- Type checking is faster for modules with many types that implement an operator, and for packages with long chains of imports (#2629).
- On the process and web targets, canceling Fibers is faster, also when many of them wait for the same `Deferred` (#2656).

### Fixed

- `fs.metadata` accepts files that were modified before 1970 and keeps every nanosecond of their times. `fs.createDirectories` and `fs.canonicalize` give the same results on Node as on Bun and native, and `fs.removeFile` reports `IsADirectory` for a directory on macOS (#2663).
- A web app that uses a `foreign` package no longer stops before it starts. Two names of the same file share one load (#2644).
- On the native target, many sleeping Fibers no longer slow down the others, so timed streams such as `throttleFirst` keep to their times (#2658), and `traverseParallel` and `forEachParallel` over many values no longer take time close to quadratic in their count (#2659).
- On the process target, a Fiber that gives up its turn with `yieldNow` while another cancellation ends no longer gets ahead and changes the result of `race` or a parallel operation (#2577).
- On the process target, a cancellation while both sides of `streams.buffer` are writing no longer skips a `release` (#2631).
- With Node, waits longer than about 24.8 days no longer shrink to a millisecond: the timeouts and cleanup grace periods of tests (#2632) and benchmarks (#2639), and the grace periods for stopping a program or a child process (#2651).
- On the process and web targets, a short result of `std/path` no longer keeps the long path it came from in memory (#2667).
- `seseragi format` opens only the blocks, tuples and records that do not fit once a long line is split, and a second run no longer changes the result (#2646, #2653).
- `seseragi format` ignores optional line breaks inside a block with one expression (#2635), the result of `for` (#2643), an arm of a `match` on one line (#2673), and `import` and `pub import` (#2666).

## [0.96.5] - 2026-12-31

### Changed

- Type checking takes time in line with the length of the source. `seseragi lint` on a file with 2,000 functions went from about 6 seconds to less than one (#2610), and modules with many `deriving` clauses or `instance` declarations are checked and built faster (#2615).

### Fixed

- On the native target, `seseragi build` no longer takes a very long time for a `do` with many statements (#2621).
- On the process and web targets, an Effect `do` with thousands of statements no longer overflows the stack of the JavaScript engine, unless every few statements it declares a local function or a generic `let`, or repeats a name (#2617).
- `std/sse.events` delivers the events that were complete before a mistake in the same chunk, and then fails (#2616).
- `streams.zip` and `streams.merge` choose their result by scheduler turns also when they are nested or run inside `effects.race`. A side that prints before it fails now ends later than a side that ends at once (#2619).
- With Node, a cancellation that arrives while `println` is writing no longer skips the `release` of an acquisition that prints, and no longer changes the winner of a nested `race` (#2623). On Bun and Node, whether an output starts before a cancellation no longer depends on how busy the machine is.

## [0.96.4] - 2026-12-31

### Fixed

- On the native target, building a string piece by piece takes time proportional to its length instead of its square (#2554).
- On the native target, the memory of finished Fibers is released while their scope stays open. A scope that kept calling `fork` used to grow without end (#2588).
- On the native target, HTTP and WebSocket servers accept a connection as soon as it arrives instead of up to 5 milliseconds later (#2590), and programs notice standard input and the end of a child process sooner (#2591).
- The native HTTP server keeps a connection open for the next request after a response (#2599).
- The standard HTTP clients reuse connections for `GET` and `HEAD` requests without a body. With the Node provider, a `GET` no longer fails when it meets a connection that the server has closed (#2594).
- On the native target, closing an HTTP server while a request fails no longer ends the program with a defect. A request that fails after its whole response is reported as well (#2611).
- On the process target, a nested `race` chooses the same result as on the native target when the cleanup of a losing Fiber gives up its turn (#2577).
- `parseOffsetDateTime` reports offset minutes and seconds of 60 or more at their own position even when a later part of the text is also wrong (#2564).
- A function declared inside `do`, or a declaration such as `type` inside a body, is reported with the reason and the way to fix it (#2597).
- `seseragi format` joins `if` with its condition (#2600), and `match` and `do` with what follows them (#2604), when they were written on several lines.
- `seseragi test` writes no colors or terminal links when its output is redirected (#2602).

### Documentation

- The specification describes when the HTTP client and the native HTTP server keep a connection (#2594, #2599), and how the turns of different Fibers are compared (#2577).

## [0.96.3] - 2026-12-31

### Fixed

- Updating a `Signal` whose derived signals join again and again now takes time proportional to their number; a few dozen joins used to keep an update from ending. On the process target, updating a very long chain of derived signals no longer crashes, and on the native target many subscribed signals update faster (#2578).
- On the process target, `forEachParallel` over many values and deeply nested `ensuring` no longer take time quadratic in their count, and Fibers that take turns, such as those sharing a `Semaphore`, no longer wait a millisecond for every turn (#2572).
- On the process target, nested `race`, `traverseParallel` and `forEachParallel` choose the failure of the earliest turn, and in one turn the one with the higher priority. They could choose another one (#2576).
- `std/regex` patterns with thousands of alternatives or quantifiers no longer take time and memory quadratic in their count, and matching with ordinary patterns is faster (#2557).
- `seseragi format` joins the header of a `let` (#2562), `type`, `newtype`, `alias`, `struct`, `trait` or `instance` (#2568) declaration that was written on several lines, as it does for `fn`.
- A mistake in the body of a declaration with a valid `deprecated` modifier is no longer reported as an invalid modifier as well (#2570).
- The syntax tree records where the type of a record field is missing in `trait` and `instance` methods and in `impl` operators (#2560).

### Documentation

- The specification describes the table of contents of the Tour as the course map that it is now (#2563).

## [0.96.2] - 2026-12-30

### Fixed

- On the process target, `timeout` and Ctrl-C also take effect while a program keeps running Effects that never wait for the host, such as passing values through a `Queue` or updating a `Ref` (#2524).
- On the native target, comparing or hashing very deep values and calling deeply nested closures end with a defect when they use up the stack. The process used to crash (#2532).
- On the native target, programs that use `Ref`, Fibers or `Deferred` no longer slow down with the amount of data they keep. Unreachable cycles are now collected when the live values have doubled since the last collection (#2550).
- `streams.concat` nested many times opens in time proportional to the depth instead of its square (#2547), and closing deeply nested streams such as `streams.zip` takes less time (#2551).
- The date and time parsers of `std/time` report offset 0 for a year with an invalid sign even when a later part of the text is also wrong (#2535).
- In the Tour course map, Tab and Shift+Tab move only among the visible buttons (#2534).
- The syntax tree records where a type is missing in `trait` and `instance` methods (#2537), in record type fields (#2540), and in `impl` members and before `where` (#2542).
- A duplicate or empty `deriving` clause is reported once, without a second error for the same declaration (#2553).

### Documentation

- The specification says when an inlay hint range may go past the end of the document (#2533), and tells quick fixes that explain a diagnostic apart from those that edit the document (#2539).

## [0.96.1] - 2026-12-30

### Fixed

- On the process target, `timeout` and Ctrl-C take effect while a program keeps running I/O that ends at once, such as `println` or SQLite. It used to hold them back (#2516).
- On the process target, `decimal.quantize` returns at once for extremely small numbers, as on native. It used to stop with a defect or take seconds. Parsing a number with a long run of trailing zeros no longer takes time quadratic in their count (#2529).
- The Playground keeps your edits when an official sample changes or is removed. Saved data that cannot be read is set aside, and can be downloaded, instead of being deleted (#2432).
- The Playground and the Tour open when the browser refuses to store data. The Playground says that your code is not saved (#2527).
- The syntax tree marks an unclosed bracket as missing and a closing bracket without an opening one as an error (#2513).
- Completion offers function parameters and `match` variables at the end of an expression, shows the types of lambda parameters, and no longer lists outer names that an inner one hides (#2517).
- Range formatting in editors formats a correct declaration even when the one before it is incomplete (#2520), and no longer indents declarations that follow an unclosed bracket (#2522).

## [0.96.0] - 2026-12-30

### Changed

- A package whose source, tests, benchmarks or generated directory overlaps another one through a symbolic link is rejected with `SES-K0101`, as it already was when the paths themselves overlap. Such a package used to run, and `seseragi test` ran its ordinary source as tests. To migrate, give each of the four its own directory; links to directories inside the package that do not overlap still work (#2489).

### Added

- `Duration` from `std/time` has `Ord` and `Hash` instances. Durations can be compared, used as `Map` keys and `Set` elements, and held by types that derive `Ord` or `Hash` (#2474).

### Fixed

- On the process target, a defect that happens while a stream releases its resources no longer comes with a suppressed defect for the typed failure that stopped the stream (#2481).
- Cancelling a running stream with `interrupt`, `timeout` or `race` reports a defect of its cleanup on the process target, as on native. It used to be dropped, and so was a defect of the stream when an enclosing `scoped` also failed to release a resource (#2482).
- When a stream has several defects, the first one to happen is now the primary diagnostic on both targets. `zip` and `merge` used a fixed order, and the process target put a cleanup defect before the defect of the body (#2499).
- On the process target, `zip` and `merge` report a defect of one side even when the other side stops at the same time. A typed failure of the left side used to hide it, and the program went on (#2504).
- On the native target, a scope now waits for all of its child Fibers before it releases a resource, even one acquired after the `fork` (#2484).
- Renaming one half of an import that binds a type and a constructor of the same name keeps the other half imported (#2479).
- The language server keeps resolving imports of a package file that was deleted while the editor holds it with unsaved changes (#2483).
- The syntax tree of an unterminated string records an error node and the missing quote. Range formatting leaves the declaration that holds such a string unchanged (#2485).
- The syntax tree of an unfinished `import` or `operator` declaration marks what is missing and where. Diagnostics are unchanged. Range formatting leaves an `import {` without its closing brace, and the lines that it takes in, unchanged (#2486).
- The syntax tree of a function signature marks a missing `>`, parameter type or result type. A missing `>` is also reported at the unclosed `<`, not in the next declaration (#2488).
- Playground no longer applies a compile or Format result that started before you switched tabs and came back, and it clears `Compiling…` when a run is cancelled (#2475, #2478, #2480).
- Running a program in Playground or Tour no longer adds entries to the browser history, so one Back returns to the previous page (#2487).
- The Playground Explorer keeps keyboard focus on a folder row after you create, expand or collapse it (#2509).

## [0.95.1] - 2026-12-30

### Fixed

- `std/time.atTimeZone` keeps the previous UTC offset through the last fraction of a second before a time zone transition earlier than 1970, in the TypeScript and native runtimes (#2437).
- HTTP clients keep an empty query at the end of a URL. A request to `/q?` used to reach the server as `/q`, so `requestQuery` returned `Nothing` instead of `Just ""` (#2476).
- SemVer ranges with `^` and `~` no longer reach past the next major, minor or patch version when a component is at its maximum value (#2467).
- Run entries, export names and export targets of a manifest reject a path that starts with a Windows drive prefix after Unicode NFC normalization, such as `K:/lib` with the Kelvin sign, on every platform (#2460).
- The language server resolves `self/` imports when the editor opens only a subfolder of a package. It looks for the nearest `seseragi.toml` above the opened folder too (#2471).
- Playground tooltips show `unknown` for a declaration whose type cannot be inferred, as the expression tooltip does (#2439).
- Playground diagnostic cards, editor markers and tooltips point to the right source range in files with CRLF line endings (#2468).
- Diagnostics that name the module of a single file, such as `SES-T0202`, read the same for the process and native targets. The native target used to call the module `experimental/main` (#2473).

## [0.95.0] - 2026-12-27

### Changed

- `seseragi dts convert` expands transparent type aliases at use sites instead of emitting `opaque type`, and rejects 1-element or empty tuples with `SES-F0101`. `Promise<T>` is unwrapped only in a `Task` return position; in arguments, array/tuple elements, and callback parameters it stays `Js.Promise<T>` (#2440, #2447).
- `seseragi dts convert` makes callback `concurrency` optional and documents that `concurrency` and `reentrant` have no effect on synchronous callbacks; existing configuration files containing those fields are still accepted (spec 8.16) (#2456).
- Spec 2.9 clarifies when a recursive `effect fn` requires a result type annotation (#2459).

### Added

- `seseragi dts convert` converts nullable named types (`User | null`, `Cat | undefined`, `readonly string[] | null`) to `Js.NullOr<T>` / `Js.UndefinedOr<T>` and links generic nullish aliases properly (#2451).
- `seseragi dts convert` converts `Uint8Array<ArrayBuffer>` and `Uint8Array<ArrayBufferLike>` (emitted by TypeScript 5.9) to `Bytes`. `Uint8Array<SharedArrayBuffer>`, user-declared `Uint8Array<T>`, and standalone `ArrayBuffer` remain rejected (#2454).

### Fixed

- `seseragi dts convert` keeps namespaces, avoids colliding generated type parameters with declared types, and reports omitted exports explicitly (#2440).
- `seseragi dts convert` allows opaque values that are not objects or functions (such as enums or primitive aliases) to cross the foreign boundary (#2447).
- Standard library and Prelude type parameters (`E`, `A`, etc.) are kept separate from a module type with the same name, avoiding spurious `SES-T0101` / `SES-T0201` errors (#2442).
- A type parameter hides a module type (including an imported type) of the same name within its scope, fixing `SES-T0101` and internal TypeScript emit errors in `operator<A>` and nested functions (#2448).

## [0.94.0] - 2026-12-27

### Changed

- `where` is a reserved word everywhere. A local `let where` and a field named `where` used to compile. To migrate, choose another name. JSON from `deriving` uses the field name as the key, so renaming a field changes the key; write the `JsonEncode` and `JsonDecode` instances by hand to keep it (#2425).
- A `foreign` block rejects members that the grammar does not have: a `property` without exactly one receiver, a `method` without a receiver, `constructor value`, `method value` and `property value`, text after the type of a `pure value`, and names in the wrong letter case. To bind a host name that starts with a capital letter, write a lowercase name and give the host name after `=`, such as `pure value version: String = "VERSION"` (#2430).
- Two keys of `[exports]` that are the same after Unicode NFC normalization are an error (SES-K0101) at the second key, even if they name the same module. To migrate, keep one of them; an `import` works with either spelling (#2438).
- `seseragi dts convert` gives a parameter whose name starts with a capital letter a lowercase name. The capital name is now an error, so run `seseragi dts convert` again for a generated binding that has one (#2430).
- `listen` and `serveOnce` of `std/http/server` stop the program with the Defect `HTTP server options are invalid` for a `port` outside 0 to 65535, and for a `hostname` that is empty, has whitespace at either end, or contains an ASCII space or control character. On native, and for some hostnames on TypeScript, this used to be an `HttpServerError` that `attempt` could catch. A hostname that cannot be resolved and a port in use are still an `HttpServerError`. To migrate, check values from configuration or environment variables before the call (#2431).

### Added

- `as`, `alias`, `deprecated`, `deriving`, `foreign`, `from`, `impl`, `import`, `infix`, `infixl`, `infixr`, `instance`, `newtype`, `opaque`, `operator`, `struct`, `trait` and `type` are names wherever a name can be, such as a function, a parameter, a field and a method. They used to be names only in some places. Outside braces, such a word at the start of a line still starts a declaration (#2425).
- A custom operator can be `.=` (#2425).

### Fixed

- A `pure value` in a `namespace` of a `foreign` block can be used. Reading one used to stop the program with `is not defined` (#2430).
- A `Float` crosses the `foreign` boundary as any `number`, with NaN, the infinities and `-0`. NaN and the infinities used to stop the program (#2430).
- An `effect fn` without a result type that calls itself, directly or through another such function, gets an error at the call that asks for the result type and shows how to write it. It used to be `Expression invalid` or `This position requires an Effect value` (#2426).
- An `import` finds a key of `[exports]` in another package when the two differ only in Unicode normalization, such as `é` written as one character or two. It used to be SES-N0104 (#2438).
- On native, `listen` of `std/websocket/server` treats the same characters as whitespace at the ends of a `hostname` as TypeScript does: U+FEFF is rejected and U+0085 is not (#2431).

### Performance

- Building a value with `Just`, `Left`, `Right`, a `newtype` or an ADT of the same module no longer adds a function call and a closure to the generated TypeScript. A `newtype` now costs nothing in a release build. The position of a failure in an argument stays the same (#2435).

## [0.93.0] - 2026-12-26

### Changed

- An `import` with anything that the grammar does not have between `import` and `from` is a syntax error (SES-P0001). `import map from "..."`, `import { map filter } from "..."`, `import * from "..."` and `import from "..."` used to compile, and the parts that could not be read were dropped. To migrate, write `import { map, filter } from "..."` or `import * as array from "..."` (#2418).
- The parameters of an `effect fn` are always joined with `->`, with or without a success type. `effect fn f x: Int y: Int = ...` and `effect fn f x: Int y: Int -> Int = ...` used to compile and are now syntax errors, and `effect fn f x: Int -> y: Int = ...` works. Text in the header that the parser cannot read is an error too; it used to be ignored. To migrate, write `->` between the parameters (#2422).
- A type parameter such as `F<>` or `F<Int>` is a syntax error. To migrate, write one `_` for each type argument, as in `F<_>` (#2418).
- A `trait` whose type parameters are not names separated by `,`, such as `trait T<A B>` or `trait T<,>`, is a syntax error, as it already was for other declarations (#2418).
- An imported operator takes no other name, and `import { operator <+> as <-+> }` says so. The grammar in the specification no longer has this form, which was never implemented (#2419).
- `seseragi format` puts the first item and the closing brace of a body on several lines on lines of their own, wherever the source broke the line. This covers a block, `do`, `for`, `rec`, `trait`, `instance`, `impl` and `foreign`, and a `match` whose arms are on lines of their own. A long inline `do` now breaks at its braces like other blocks. `seseragi format --check` can fail on sources that passed before. To migrate, run `seseragi format` once (#2411, #2421).
- `seseragi upgrade` no longer replaces a CLI that Cargo installed next to the LSP. It shows the Cargo command and ends with exit status 2 (#2415).

### Fixed

- `seseragi upgrade --check` gives the advice that fits how the CLI was installed: the install script, Homebrew, Cargo or another way. A release selected with `SESERAGI_VERSION` is not called available, and a version that is not three numbers is an error (#2415).
- `seseragi format` indents a method right after the `{` of an `instance` correctly on the first run. A second run used to change it (#2421).
- On the native target, the defect for invalid options of `listen` in `std/websocket/server` has the `file:line:column` of the call, as on the TypeScript targets (#2414).

## [0.92.0] - 2026-12-26

### Changed

- `seseragi run`, `build` and `dev` stop with exit status 2 when they get a file of a package that the package does not start from. They used to ignore the file and use the entry of the package. `run` takes the module of `[run]`; `build` and `dev` also take the modules of `[exports]` and `[web.programs]`. A command that named another file and succeeded by running the entry now fails. To migrate, pass the package directory or the entry file (#2398).
- On the native target, `run`, `build` and `dev` report SES-K0203 for an import of a standard module that needs a browser: `std/web/dom`, `std/web/file`, `std/web/navigation` or `std/web/storage`. An import that nothing uses is reported too, so a program that ran before can fail. To migrate, remove the import. `experimental build-native` and `emit-rust` do not change (#2386).
- `seseragi lint` checks a file or a directory of `tests/` or `benchmarks/` that it is given. It used to check the modules of the package instead, and to end with exit status 0. A command that passed before can now fail with exit status 2. To migrate, fix the reported errors (#2385).
- `seseragi lint` checks a file that is no module of its package, such as `scripts/x.ssrg`, on its own. It used to print nothing and end with exit status 0. A command that passed before can now fail with exit status 2. To migrate, fix the reported errors. A file that needs a relative import has to be a module of the package (#2388).

### Fixed

- `seseragi test` and `seseragi benchmark` check the limit of `cleanup_grace_ms` at the same moments as the time limit of a case, on the TypeScript targets and on native. With `cleanup_grace_ms = 0`, a cleanup that finishes without waiting or yielding is not a leak, and one that keeps yielding is stopped (#2349).
- `seseragi lock update` escapes control characters in the paths of dependencies, so `seseragi build` can read the lockfile (#2404).
- In the TypeScript runtime, `json.fromUnknown` rejects an instance of a class that extends `null`. It still accepts dictionaries whose prototype is an empty object, and instances of classes that extend `Array` (#2403).
- In the editor, completion after the alias of an `import * as` lists the public names of a module of the project or of a package. The names that are only behind the alias are no longer suggested without it, and imported names stay in the list while the right side of a `let` is empty (#2379).
- The editor no longer reports correct relative imports as errors in a package without `[run]`. Diagnostics, hover and go to definition also work in files that the entry does not reach, and in `tests/` and `benchmarks/` (#2383).
- The editor shows the errors of a file in a dependency whichever file is opened first, also when the dependency is outside the package that uses it. The package that uses it follows edits that are not saved yet, and changes made outside the editor. An open file of a dependency always shows its own lint warnings (#2399).
- The editor responds faster in large packages: after an edit it analyzes only the modules that the edit affects (#2390, #2393).
- In the VS Code extension, project commands and the restart of the language server no longer wait until an error message is closed. A program started with Run Project can be stopped from the message of a second Run Project, and stops when VS Code closes. The status of the development server and Japanese text in the output are shown correctly (#2396).
- Errors in the terminal show the text next to the underline that belongs to that place. An `if` with branches of different types used to show the text of `then` at the `else` branch. A text about another place, such as the first definition of a name, is shown with its line and column (#2378).
- `seseragi build`, `run` and `lock update` take less time. They compile a package once instead of once more for each target whose providers they select (#2402).
- Generated source maps and metadata no longer hold the absolute path of a module with deprecated declarations, so the output does not depend on where the package is. They name the module as `seseragi://<package>/<module>` instead (#2409).
- The Playground refuses a file or folder name that starts with a drive name, such as `C:`, which the compiler does not accept. A saved workspace with such a name is restored with `_` in front of it, and a message lists the changed names. References in the code are not changed (#2377).

## [0.91.0] - 2026-12-26

### Changed

- `seseragi format` puts every item of an array, a list, a tuple or a record on its own line when one of them holds a `match`, a `do` or another block on several lines. It used to keep the items on the lines of the source and pull the first one up to the bracket (#2350).
- `seseragi format` keeps the brackets around a multi-line block on the lines of the block, as in `f (do {` and `})`, and no longer indents the block for them. The closing bracket used to take a line of its own, or to stay where the source put it when an argument or a comma followed (#2353).
- Because of these two changes, `seseragi format --check` can fail on sources that passed before. To migrate, run `seseragi format` once (#2350, #2353).
- An `import * as` that nothing uses is reported as SES-L0302, and a private `trait` that nothing uses as SES-L0303. `seseragi lint --deny-warnings` can fail on code that passed before. To migrate, remove the unused import or trait (#2355).

### Fixed

- An import whose module provides an instance that type checking selected is no longer reported as unused (#2355).
- A `match` arm can continue on the next line with an expression that holds a function literal, such as `if ok then f else \x -> g x`. `seseragi format` breaks long arms this way, so it could turn a valid source into a syntax error (#2356).
- `seseragi doc` writes source paths relative to the package. The search index and the source pages used to hold absolute paths, so the output depended on where the package was (#2359).
- The native HTTP server answers `431 Request Header Fields Too Large` when the request line and the headers together exceed 16 KiB, like Bun and Node. It used to close the connection without an answer, or to answer 400 (#2361).
- On the native target, closing a `std/websocket` `messages` stream now preserves already-received, unconsumed events in FIFO order (along with completion or overflow failure) for the next `messages` stream instead of dropping them (#2358).
- In the TypeScript runtime, `seseragi test` and `seseragi benchmark` now flush stdout and stderr and exit after reporting a case whose cleanup leaked instead of hanging when a leaked Fiber keeps yielding (#2351).
- Browser navigation preserves literal percent signs in the current location, including `%zz` and a trailing `%`. Explicit inputs to `parseUrl`, `resolveUrl` and `parseQuery` still require valid percent escapes (#2345).
- `storage.keys` in browsers and in the Playground returns keys in Unicode scalar order, consistent with String comparison. For example, U+E000 sorts before U+1F600 (#2368).
- The help of `test` and `benchmark` lists both `--timeout` and `--timeout-ms`, and the help of `experimental build-native` lists `--profile` (#2370).
- The specification says which error the hex and Base64 decoders return when an input has more than one (#2367), and when `std/json.parse` detects a duplicate name and which position it reports (#2371).

## [0.90.0] - 2026-12-26

### Changed

- On the TypeScript targets, a cancelled scope closes in the same order as one that ends by itself: first the finalizers of `ensuring`, `bracket` and `onCancel`, from the inside out, then the Fibers that it started, then the resources of `acquireRelease`. Before, a cancellation could use another order, and released a resource acquired inside the `use` of a `bracket` before the `release` of that `bracket`. A resource or a Fiber that is started inside the `use` of a `bracket` therefore closes after its `release`, as it already did on success and with `--target native`. To migrate, wrap the body of `use` in `scoped` if it needs the value of the `bracket`. That form closes in the right order in earlier versions too, so a program can change before it upgrades (#2318).
- The commands refuse, with exit status 2, an option that is given twice, such as `seseragi test --filter one --filter two`. This covers `--host`, `--port` and `--open` of `dev`, `--out-dir` and `--target` of `build`, `--check` of `format`, and the options of `test` and `doc`. They used to take the last value, or to ignore the repeated flag. `--timeout` and `--timeout-ms` count as the same option. To migrate, keep only the one that you need (#2319, #2322, #2324).
- `seseragi new`, `seseragi lock update` and `seseragi help` refuse an unknown option with exit status 2. They could read it as a path, and create a project there or overwrite a lockfile. To migrate, remove the option, or write a path that starts with a hyphen after `./`, as in `./--dir/app` (#2314).

### Fixed

- On the TypeScript targets, a scope no longer hangs when the cleanup of one of its Fibers waits for the end of an older one. The scope now cancels all of them before it waits (#2318).
- In `seseragi test` on the TypeScript targets, the test clock stands still while another Fiber can go on, also when one of the two is in a cleanup (#2318).
- With `--target native`, `seseragi test` and `seseragi benchmark` report a case whose child Fiber does not finish its cleanup as a resource leak and go on. They used to stop with `registered native waiter` and no results (#2311).
- With `--target native`, a test or benchmark case whose cleanup is still computing is no longer reported as a resource leak when `cleanup_grace_ms` runs out while a Fiber can go on (#2311).
- With `--target native`, concurrency operations that return an `Effect`, such as `std/effect::fork` and `std/deferred::await`, compile inside a `do` block with a broader environment or failure type, such as `std/test`'s `t.test` (#2317).
- A syntax error inside an expression points at the place where the expression goes wrong, as at the `)` in `1 + (2 * )`. It used to cover the whole expression or the place after `=` (#2308).
- A pattern written as a lambda parameter, as in `\(x, y) -> x`, is named in the error, with how to take the value apart in the body (#2308).
- In browsers and Workers, `std/entropy` can return more than 65,536 secure random bytes at once. Such a request used to fail (#2309).
- `std/stdin` keeps a U+FEFF at the start of a line. It used to remove it from every line (#2323).
- `std/sse` delivers the last event of a response whose final blank line ends with a CR. It used to drop the event (#2329).
- On the TypeScript targets, looking up or removing an HTTP header ignores case only for ASCII letters, so a name with a Kelvin sign no longer matches `X-Key` (#2326).
- `parseQuery` of `std/web/navigation` removes only one leading `?`, and counts the place of an invalid percent escape in the text that it was given (#2333).
- Reading the path segments and the fragment of the browser location replaces invalid UTF-8 with U+FFFD instead of ending in a defect. `renderUrl` keeps the original escapes (#2337).
- `seseragi doc`, `seseragi test` and `seseragi benchmark` refuse an unknown `--target` before they read the package, so `doc` no longer writes documents first (#2330).
- `seseragi options --json` lists `library` for `--emit` of `build`, and `process` and `test-js` for `--target` of `doc`, `test` and `benchmark` (#2327, #2330).

## [0.89.2] - 2026-12-26

### Security

- An HTTP server on Bun, the default target, no longer sends the source, the stack and the file paths of an error to the client. A handler that ends in a defect, a request without `Host`, and a request with a malformed `Host` used to get Bun's error page. A defect is now a 500 without a body, and its details go to standard error (#2305).

### Fixed

- On the TypeScript targets, an HTTP/1.0 request without `Host` is read as one to `localhost`, a `Host` that names no server is refused with 400, and `//other/a` is a path instead of another host (#2305).
- On Bun, `canonicalize` returns the absolute path of a file that exists but cannot be read (#2305).

## [0.89.1] - 2026-12-26

### Fixed

- With `--target native`, `readLine` and a child process no longer sleep for up to 10 milliseconds before they look at input that has already arrived. Reading many lines is much faster (#2296).
- With `--target native`, `parseUrl` accepts hosts written in Persian, Urdu and other languages that use the Arabic script, and Hebrew hosts with vowel points (#2297).
- With `--target native`, `std/http/server` joins several `Cookie` lines with `; `, writes header values as Latin-1 without the spaces around them, and refuses an HTTP/1.1 request without `Host` with 400, as on the TypeScript targets (#2303).
- With `--target native`, a `streamResponse` whose body is not sent, for `HEAD`, 204 or 304, releases its stream at once. A stream that never ends used to keep running after the client had left (#2303).
- A type that an `effect fn` names without importing it is reported once, with the import that it needs. A mismatch between two types that look the same used to appear instead (#2300).
- For a name that needs no import, such as `map` in `arrays.map`, the error says so instead of pointing at another module's function (#2300).

## [0.89.0] - 2026-12-26

### Changed

- A Fiber that has just started, or whose wait has completed, runs to its next checkpoint before it observes a cancellation. A Fiber that ends before that checkpoint is `FiberSucceeded` or `FiberFailed`, where it used to be `FiberCancelled`. To let a cancellation stop it earlier, call `effects.yieldNow ()` there (#2285).

### Added

- The package `seseragi/d1` uses a Cloudflare D1 database in a Host Embedding for Workers, with `query`, `execute` and `batch`. The host passes the database to `create` as `bindings: { d1: env.DB }` (#1558).

### Fixed

- On the TypeScript targets, a resource that `acquireRelease` has just acquired is released when `interrupt` comes right after `fork` (#2285).
- A value that a Fiber took from a `Queue` or a `Deferred` is no longer lost when a cancellation comes right after the wait (#2285).
- With `--target native`, `withPermit` can be passed as an Effect that can fail or that needs more services (#2285).
- The reader of `fromSignalBuffered` goes on before the `set` that waited for it returns, in the same order on every target (#2285).
- On the TypeScript targets, a PostgreSQL transaction whose commit fails is rolled back, and a failed rollback is a typed failure instead of a defect. SQLite reads `-0` as the integer `0` (#2289).
- A type name in an annotation that is not imported is the only error shown. A type mismatch between two types that look the same used to follow it (#2291).

## [0.88.1] - 2026-12-25

### Fixed

- The result of `compare` and `totalCompare` can be shown, debugged and compared without writing `Ordering` anywhere, as in `show (compare 1 2)`. It used to be `SES-T0101` (#2286).
- A dependency that only distributes providers works without a `src` directory, as `docs/PROVIDER_AUTHORING.md` describes (#2279).
- Errors in `seseragi.toml` and `provider.json` name the missing or unknown key, or the kind of value that is expected, instead of internal type names (#2279).
- `process.signals` no longer waits forever when it is cancelled while it starts to wait, and closing it removes its cancellation listener (#2277).
- `seseragi help` names the `seseragi.toml` setting that an option falls back to, together with the default (#2282).

## [0.88.0] - 2026-12-25

### Changed

- A `trait` without a type parameter is `SES-P0001`. An `instance` of one used to end in an internal error. To migrate, write `trait Name<A> { ... }`, or remove a trait that nothing uses (#2273).
- An empty `<>`, `with` or `where`, a second `with` in one declaration, and `import {,}` are `SES-P0001`. To migrate, remove the empty part, and write the two clauses as one, as in `with Stdin, Console` (#2273).
- `seseragi dts convert` stops with `SES-F0101` when a field of a type with a `union` setting has a type without a JSON codec, such as `number`. The binding did not compile. To migrate, remove the `union` setting and bind the type with a hand-written adapter (#2253).
- `Js.Nullable<A>` is the same type as `Js.UndefinedOr<Js.NullOr<A>>`, and messages show the second form (#2253).
- `seseragi format` puts spaces around comparisons that it used to join, such as `a<(b)`, and breaks a record with one field that is too long for its line. Formatting a file again can change its layout, but not its meaning (#2263, #2268).

### Added

- `seseragi build --emit library` writes a JavaScript file and a `.d.ts` for each module that `[exports]` names, so that TypeScript can call its public functions. It is the default for a package with `[exports]` and no `[run]`. A function can take functions, and `[tool.typescript-abi.traits]` lets the caller pass the dictionary of a trait constraint (#1666).
- `seseragi build --target native --emit embedding` writes a Rust crate, with which a Rust host calls the functions that `run.exports` selects. It can use provider crates and `foreign` bridges, and passes structs, ADTs, `Maybe`, `Either` and tuples as Rust types (#2100).
- `Js.nullOrToMaybe`, `Js.undefinedOrToMaybe`, `Js.maybeToNullOr` and `Js.maybeToUndefinedOr` convert between the nullish TypeScript types and `Maybe`, so a converted binding with optional parameters can be called (#2253).
- `json.fromUnknown` copies a `Js.Unknown` into `Json`, which a decoder can read (#2253).

### Fixed

- `seseragi dts convert` binds a function that returns `unknown` or `object`. `seseragi lock update` used to stop with `SES-F0202` (#2253).
- An import that does not resolve no longer removes the highlighting, hover, definitions and outline of the whole file in an editor. The import is the only error shown, also inside a package (#2274).
- The LSP highlights `<$>` and the `+` of an `impl` as operators and the name of a `newtype` as a type. A module alias such as `arrays` in `arrays.length` is highlighted, is found by the reference search, and leads to its import (#2267).
- A deprecated module that is used inside `${}` in a template gives `SES-L0201` (#2267).
- The VS Code extension and the Playground highlight the words that the language reads. A string without a closing quote does not color the next line, names in Japanese can be selected with a double click, and the Playground no longer writes `/* */`, which is not a comment (#2264).
- In the VS Code extension and the Playground, the line after an open bracket, `=`, `->`, `then` or `else` is indented (#2271).
- `Nothing ?? Nothing ?? 3` compiles without a type annotation (#2255).
- A source that starts with a byte order mark can be read, and `seseragi format` removes the mark (#2255).
- `1._0`, control characters in a literal, and an `operator` declaration with a symbol or a form that is not allowed are reported with the reason (#2255).
- `seseragi format` gives the same result when a line break is inside type arguments (#2255).
- A second `fails`, `where` or `deriving`, and a `pub` or `deprecated` inside `rec`, are reported where they are written (#2273).
- `intBetween` of the `Random` in tests and benchmarks no longer returns a value outside a range with bounds above 2^53 (#2261).

## [0.87.0] - 2026-12-25

### Changed

- `seseragi build` and `seseragi lock update` stop when the `provider.json` of a direct dependency is broken, even if no provider of it is selected (#2222).
- `seseragi build --emit embedding` uses the choices in `[providers]`, which it used to ignore without a message. It stops with `SES-K0208` when a chosen provider does not support the host target. To migrate, choose a provider for that target or remove the entry (#2222).
- `seseragi dts convert` keeps `Promise` and optional parameters in the type of a callback, so `Js.Callback<String, String>` can become `Js.Callback<String, Js.Promise<String>>`. The same holds for a callback approved as `during-call` and `sync`. To migrate, change the adapters that pass such a callback (#2236, #2239).
- `seseragi dts convert` stops with `SES-F0101` at a callback with a rest parameter, such as `(...values: string[]) => void`. To migrate, approve `Js.Unknown` for it in `parameters`, or bind it with a hand-written adapter (#2236).
- In the binding settings, `symbols."Foo"` always names the function when an interface and a function are both called `Foo`. To migrate, write `symbols."Foo#type"` for the type. A namespace is `symbols."Foo#namespace"` (#2239).
- A `pure fn` or `task fn` in a `foreign` block whose result is `Js.Promise<A>` is `SES-F0001`. Every call of it used to fail. To migrate, declare `task fn` with the result `A` (#2248).
- `seseragi dts convert` stops with `SES-F0102` when `callbacks` approves a callback without parameters. To migrate, use an adapter on the host side that calls `callback(undefined)` (#2248).
- `seseragi dts convert` stops with `SES-F0101` at a function that takes or returns a type with a `union` setting. The binding did not compile. To migrate, approve `Js.Unknown` for that parameter or result, or bind it with a hand-written adapter (#2248).
- `seseragi format` also breaks a long `struct` with `deriving`, arguments separated by spaces, and the lists after `with` and `where` at 88 columns. Formatting a file again can change its layout, but not its meaning (#2243).

### Added

- `[providers]` can select a TypeScript provider that a direct dependency contains, for the `process` target. `docs/PROVIDER_AUTHORING.md` shows how to write one (#2222).
- `styleTarget` and `bindStyle` accept a name such as `backgroundColor`, as `html.style` does (#2233).

### Fixed

- A `mount` inside another one no longer triggers unrelated handlers of the outer one (#2233).
- A `select` whose options are replaced by a region keeps the value that was written or chosen, whatever the order of the bindings (#2233).
- `DispatchPreventDefault` from `onWheel` stops the scroll also when the program is mounted on `body` (#2233).
- `seseragi dts convert` converts a rest parameter after an optional one, a namespace that shares its name with a function or class, and a nested namespace without `export` (#2236, #2239).
- `seseragi dts convert` writes bindings that compile when names collide, are reserved or cannot be written, and for classes in a namespace. It warns about each declaration that it renames (#2236, #2239).
- A defect in `seseragi test` and `seseragi benchmark` shows `file:line:column`, as in `seseragi run` (#2231).
- A failed benchmark shows the text given to `fail` instead of internal JSON, also in `detail` of `--json`, with the console and log output of the case (#2231).
- An invalid test or benchmark name is reported with its module, the name and the rule that it breaks (#2231).
- On `node`, a defect in the cleanup of a test case fails only that case. It used to end the whole test run (#2231).
- When both the use of a resource and its cleanup end in a defect, both are shown. The second one is a `suppressed Defect` (#2237).
- The TypeScript runtime does not keep a waiter of `Deferred` that was already cancelled, and `createByteStdin` refuses an invalid `initialOffset` (#2241, #2245).
- On Node, writing to standard output or the log after the reader has closed the pipe, as in `| head`, fails with `ConsoleError` or `LogError`. It used to end the program with an uncaught exception (#2247).
- A hole in an array from the host is checked as `undefined`, so `Array<Int>` no longer contains `undefined` (#2248).
- A value that is not an `Error` and that the host throws becomes a `Js.Error` with a readable message (#2248).
- When a scope ends while a program is closing a database, a pool, a cursor or an HTTP server, it waits until the close has finished (#2256).
- Escape closes the full view of the Playground and the Tour also when the focus is inside the preview. In the explorer, the right arrow key on an empty folder keeps the selection (#2250).
- `seseragi format` does not break a line inside the type arguments of `Either<A, B>` in a broken tuple or record, and keeps a record in a type annotation on one line when the declaration fits up to `=` (#2243).

## [0.86.0] - 2026-12-25

### Changed

- When a parent and a child both handle the same kind of DOM event, the parent handler now runs after the child handler. Before, only the child handler ran. To keep a child event from its parent, as in a dialog that closes on a click on its backdrop, add `stopClickPropagation: True` to the child, or return `DispatchStopPropagation` from `onKeyDown` and the like (#2136).
- `dom.run` and `dom.mount` keep the elements that the previous view already had. Focus, a click in progress and scroll positions survive an update. The text of an `input` or a `textarea` without `value` also stays; change its `id` or `key` to get a new one. Give the items of a list that changes order a `key`, or text and focus can move to a neighbor. CSS animations no longer restart on every update (#2210).
- A function passed to `map`, `filter`, `reduce` and the like while a top-level `let` is initialized is now `SES-N0201` if it reads a later `let`. The program used to stop at run time, or to run when the array was empty. To migrate, reorder the `let` declarations (#2218).
- The clock of `std/test` moves to one deadline at a time, once no Fiber can run and none waits for the host. Two parallel sleeps of one and two seconds now take two seconds, not three. `debounce` and `throttleFirst` drop values as the specification says, and a `timeout` around host work no longer fires before the work ends. Update tests that expect the old times (#2117).
- `seseragi run` on a single file runs in the directory of the caller, so relative paths reach your files. It used to run in a temporary directory that was then removed (#2219).
- Programs that `seseragi run` starts no longer read `.env` and `bunfig.toml` from the working directory. To migrate, set the environment variables before you call `seseragi run` (#2219).
- `seseragi run` and `seseragi build --target process` on a single file refuse an import of a browser-only module such as `std/web/file` with `SES-K0203`, as they do for a package (#2227).
- A WebSocket server with empty `protocols` selects no subprotocol. On Bun it used to select the first one that the client offered. To migrate, list the name in the `protocols` of the server too (#2227).
- The native WebSocket client fails with `WebSocketConnectionFailed` when the server selects none of the offered subprotocols, as Bun, Node and browsers do (#2227).
- A statement that ends the transaction, such as `COMMIT`, inside a `TransactionProgram` of `seseragi/postgres` fails with `DriverFailure` and the code `TRANSACTION_ENDED`. The statements after it are not sent. This used to succeed (#2181).

### Added

- `TransactionProgram` of `seseragi/sqlite` and `seseragi/postgres` has `Functor`, `Applicative` and `Monad` instances. A `do` block can use the result of one statement in the next (#2181).
- `transactionEither` of both packages commits a program that returns `Right` and rolls back one that returns `Left` (#2192).
- `Sum`, `Product`, `ReduceStep`, `EffectExit`, `FiberExit` and `WebSocketError` have `Eq`, `Show` and `Debug` instances, and `DomRuntimeError` has `Eq`. A type with type parameters needs the same instance for its contents (#2131).

### Fixed

- The failure type of a value such as `fromEither (Right 1)` settles to `Never`. It works on native and in the same `do` as other Effects. native also accepts `effects.attempt (fail (Right 1))` and `let f = fromEither` (#2200).
- The errors for `show (Right 1)` and `Nothing == Nothing` point at the value whose type is open (#2200).
- Reading a `let` before it is initialized, for example through a function in a struct, reports "`later` is read before it is initialized" at the read on both targets. `build --profile release` no longer goes on with `undefined` or a later value (#2218).
- The option named by the `value` of a `select` is shown as selected, also inside `bindRegion` (#2210, #2212).
- `Debug` of the standard types writes control characters as `Debug<String>` does, for example `\0` and `\u{85}` (#2170).
- A WebSocket failure no longer contains the URL, which could carry a token into a log (#2131).
- A WebSocket connection that opens after its `connect` was cancelled is closed. The PostgreSQL pool and the SQLite database are closed even when a rollback ends abnormally (#2220).
- `bytesResponse` on Bun no longer adds a `content-type` that the program did not write (#2227).
- A `__proto__` field of a foreign record is kept as a field (#2205).
- `createHostRuntime` refuses unknown targets and invalid exports, and the provider loader keeps the source location of a defect and refuses control characters in it (#2202, #2208).
- Release output leaves out runtime code that the program does not use. The smallest program is about half as large (#2215).

## [0.85.0] - 2026-12-25

### Changed

- A type argument that a declaration uses as the environment of an `Effect` or a `Stream` must be a record type without optional fields, as the specification says. With `struct Job<R> { run: Effect<R, Never, Int> }`, the types `Job<Int>` and `Job<{ seed?: Int }>` are now `SES-E0001` at the type argument. The same holds for an explicit type argument of a function, as in `pass<Int>`, for the types and functions of other modules, and for `Body` and `Multipart` of `std/http`. To migrate, pass a record type whose fields are all required (#2177).
- Type arguments written for `succeed`, `fail`, `fromEither`, `mapError`, `print`, `println`, `printValue` and `readLine` are checked inside an Effect body as anywhere else. `succeed<Int> 1` and `println<Int> "x"` used to be accepted there and ignored. To migrate, write every type argument in the order of the declaration, as in `succeed<{}, Never, Int> 1`, or leave them out (#2187).
- `fromEither` and `fromMaybe` of `std/effect` take the type arguments `<R, E, A>`, as the specification says, instead of `<E, A>`. To migrate, add the environment first, as in `effects.fromEither<{}, String, Int>` (#2187).
- A type argument of a method or of a Prelude function that is the environment of an `Effect` or a `Stream` must be a record type without optional fields (#2187).
- `json.parse` returns `InvalidJsonSyntax` for JSON that nests deeper than 1024 levels. Before, such a text could stop the program, depending on its depth (#2154).
- `ExpectedJsonType` names the types `boolean` and `string`, not `JsonBool` and `JsonString`. Update code that compares these names (#2154).
- `timeZoneId` returns the primary IANA name: `Etc/UTC` for `UTC` instead of `Etc/UCT`, and `Europe/Kyiv` instead of `Europe/Kiev` (#2154).
- `query` of `seseragi/postgres` refuses several statements separated by `;` before it runs any of them. Before, it ran them all and then failed (#2180).
- `seseragi/postgres` fails with `DriverFailure` and the code `POSTGRES_MISUSE` for an empty SQL text, SQL with a NUL, an empty connection string or an invalid `maxConnections`. These used to be defects (#2180).
- When a foreign call fails, `seseragi run` prints where it was thrown and observed below the message, without `--show-internals`. The first line, the exit code, standard output and the JSON diagnostics stay the same. Update tools that expect a single line on standard error (#2126).

### Added

- A failure in a host file with a source map points at the original source file (#2126).
- `string` of `seseragi/postgres` reads a column of any type as the text of PostgreSQL, and `floatValue` and `float` accept NaN and the infinities (#2180).

### Fixed

- An alias that stands for its argument, such as `alias Same<R> = R`, can be the environment of an `Effect` or a `Stream` again. In 0.84.0, `pub fn a<R> e: Effect<Same<R>, Never, Int> -> Int` stopped with `SES-E0001` (#2177).
- `fromEither`, `mapError` and `printValue` work as ordinary functions outside an Effect body and as values. A call in a pure function used to be `SES-T0101`, and a value such as `let f = fromEither` stopped the program with "not defined" (#2187).
- `printValue` of `std/console` works in a pure function and as a value on the TypeScript targets. It used to stop with "undefined is not an object" (#2187).
- `fail` can be the argument of a function that takes an Effect with another success type inside an Effect body, as in `run (fail 1)` (#2187).
- A method used as a value, as in `job.map<Int, String>`, uses the type arguments written for it instead of ignoring them (#2187).
- Inside an Effect body, a Prelude Effect function can be passed by its name, as in `forEach printValue [3, 4]` and `traverse succeed [1]`. It used to be `SES-T0101`. native also accepts `console.printValue` and `effects.fromEither` in this form (#2187).
- A lost PostgreSQL connection no longer stops the program or the pool. The running operation fails with `DriverFailure`, and the next one uses a new connection (#2180).
- `int` of `seseragi/postgres` reads `bigint` columns, such as the result of `count(*)`. A value outside the range is `IntOutsideRange` (#2180).
- A row with date, time, `jsonb` or array columns no longer stops the program when it does not read them (#2180).
- The values in the result of `resolveLocal` can be passed to the functions of `std/time` (#2154).
- `formatOffsetDateTime` writes an offset with seconds, as in `-04:56:02`, and `parseOffsetDateTime` reads it (#2154).
- On the native target, a value that nests 128 levels or deeper can be converted to JSON (#2154).

## [0.84.2] - 2026-12-25

### Changed

- Source maps and diagnostics name a module as `seseragi://<package>/<module>`, as section 7.15 of the specification says. Before, they used the internal module name, as in `seseragi://fixture/diag@0.0.0::main`, and `--show-internals` printed `-` for the place. Update tools that read these URIs (#2126).
- A foreign block that finds no host function under its name now fails with the phase `BindingLookup`. The errors that the bridge itself raises are generated `interop` frames without a place, instead of internal function names of the runtime (#2126).
- `seseragi doc` reports a mistyped word in the first line of a code block, such as `seseragi rnu`, and tests the blocks in lists and quotations, with `~~~`, and with four or more backquotes (#2151).
- On the TypeScript target, a defect while `tests` is built ends `seseragi test` with exit code 2, as on the native target (#2164).

### Fixed

- A foreign failure lists every host call from the outermost to the innermost, and names the class whose constructor threw (#2126).
- A foreign task that fails shows both the place that made it and the place that received the failure (#2126).
- `<$>`, `map` and `<*>` on a `MutableSignal` no longer need the type of the result to be written, and `pure f <*> x` takes the type of `pure` from `x` (#2134).
- `onScroll` is called only for the element that scrolled, not for its parents (#2136).
- `seseragi doc` shows the comments of `impl` and `instance`. They were dropped without a warning (#2151).
- `seseragi run`, `seseragi test` and benchmarks stopped with Ctrl-C now run their finalizers and remove their temporary directory before they end with exit code 130. A second Ctrl-C waits for at most one second (#2164).
- On the native target, the result of a `std/effect` function such as `effects.race` or `effects.attempt` can be passed where an `Effect` with more services is expected. It did not compile before (#2110).

## [0.84.1] - 2026-12-25

### Changed

- Spec 13.12 says that the HTML of a DOM scenario leaves out the `data-ssrg-` attributes and the script of the program (#2157).

### Fixed

- On the TypeScript target, cancelling while `zip` or `merge` was stopping one side could release a resource before its stream had closed, or never finish (#2141).
- An update made while `signals.subscribe` was calling its observer for the first time never reached that observer (#2133).
- A newline at the start of a `textarea` or `pre`, and a carriage return in text or an attribute, changed when a browser read the rendered HTML (#2135).
- Updating a region with a `key` took the focus and the pointer capture away from inputs that stayed, and did not show a new `value`, `checked` or `selected` after the user had typed (#2147).
- Releasing a button outside the mounted element left `activePointerCount` of `PointerEvent` too high (#2152).
- `dom.disconnect` inside the callback of `dom.observeResize` never finished, and a defect in that callback left `dom.awaitObservation` waiting (#2155).

## [0.84.0] - 2026-12-24

### Changed

- A field that the type of a record does not show stays hidden when the value takes a wider type or is spread. For example, `{ x: 1, y: 2 }` passed as `{ y: Int }` and then as `{ x?: String, y: Int }` now reads `x` as `Nothing` instead of the `Int`. To keep a field, name it in every type that the value passes through. Both TypeScript and native targets change (#2107).
- A spread whose optional field has a different type from the same field before it, as in `{ ...{ x: 1 }, ...o }` with `o: { x?: String }`, is now an error (`SES-T0101`). Write the field after the spreads, as in `{ ...{ x: 1 }, ...o, x: "a" }`, or give both fields the same type. When the types match and the earlier field is required, the result is now required (#2107).
- Two fields with one name in a `struct` or a record type, two methods with one name in a `trait`, and a trait listed twice in `deriving` are now errors (`SES-N0002`). Remove or rename the repeated one (#2107).
- An `impl` for a type of another module, such as `impl Maybe<Int>`, is now an error (`SES-T0503`), also through an alias. Write a function that takes the value, or wrap the type in a `struct` or `newtype` of your module and write the `impl` for it (#2107).
- A top-level `let` that refers to itself, as in `let f: Int -> Int = \x -> f x`, is now an error (`SES-N0201`). Declare it with `fn`, as in `fn f x: Int -> Int = f x` (#2107).
- Supertraits that lead back to the same trait are now an error at the declaration (`SES-T0203`). No instance of such a trait could be written before. Remove one of the `where` constraints (#2107).
- A view that `dom.mount` or `dom.mountContent` starts ends with the scope that called it, and ending a view cancels its running dispatch. A program whose `main` ends without `awaitMount` no longer leaves the view on the page: use `dom.run` or `dom.runContent`, or call `dom.awaitMount` at the end of `main`. Work after a `dom.unmount` inside a dispatch no longer runs: move it before the call, or do it after `awaitMount` (#2146).
- The environment of an `Effect` or a `Stream` must be a record type without optional fields, as the specification says. A type such as `Effect<{ seed?: Int }, Never, Int>` or `Effect<Int, Never, Int>` is now an error (#2166).
- `seseragi dts convert` rejects a mutable tuple such as `[string, number]` in a parameter or result with `SES-F0101` instead of converting it to the immutable `(String, Float)`. Declare it as `readonly [string, number]`, set `type = "Js.Unknown"` for it in `seseragi.bindings.toml`, or pass it through a hand-written adapter (#1927).
- `Show` on standard library errors no longer puts quotes around strings, as sections 4 and 9.11 of the specification say. For example, `show (InvalidJsonValue "x")` is now `InvalidJsonValue x` instead of `InvalidJsonValue "x"`. The message for an unhandled error changes in the same way. Update programs and tests that compare this text, or use `Debug`, which keeps the quotes. Both TypeScript and native targets change (#2066).
- `run`, `build` and `dev` on the TypeScript targets apply the `[providers]` table of the root `seseragi.toml` instead of ignoring it. A program that uses a service whose selected provider is not available for its target, such as a native provider on Bun, stops with `SES-K0208` before `main`. Remove the selection to use the default provider of each target, or select a provider that supports the target (#2065).
- `effects.timeout`, `timeoutFail`, `race`, `parallel`, `traverseParallel` and `forEachParallel` no longer depend on how many steps each side takes within one scheduler turn. The source of a `timeout`, the left side of a `race` and the lowest index of a parallel failure win whenever they end in the same turn. A zero `timeout` around an Effect that never waits now returns its success or failure instead of `Nothing`. To keep a side later, start it with `effects.yieldNow ()` (#2103).
- An `[exports]` target whose module is missing, or is spelled with a different case than the file, is now an error (`SES-K0101`) at its line in `seseragi.toml`. Correct the module path or remove the export (#2106).
- A custom `[web].index` must hold `<!-- seseragi:head -->` inside `<head>` and `<!-- seseragi:entry -->` inside `<body>`. Move a marker that is in the other element (#2106).
- `seseragi build` with the `release` profile warns (`SES-K0105`) when `hash_seed` is a fixed integer. Use `"entropy"`, the default, for a production build (#2106).
- The error for packages that depend on each other names them, as in `` `acme/app` -> `acme/http` -> `acme/app` `` (#2106).
- `streams.merge` passes on the value that arrived in the earlier scheduler turn first, so a left side that never runs out no longer holds back the right side. Within one turn the left side still goes first, and a failure that has arrived still goes before a value. On the native target, `bufferDropping` and `bufferFailing` yield only while the buffer is full, so they keep the same values as on TypeScript (#2102).
- On the TypeScript target, `effects.race` and `timeout` no longer let the time it takes to close a `streams.merge` or `streams.zip` decide the winner. The side that ended in the earlier scheduler turn wins, as on the native target (#2120).
- The value of an optional record field is shown with the parentheses that any other constructor payload takes: `{ b?: Just (-2) }` instead of `{ b?: Just -2 }`. In multi-line output, the value now starts on the line after `Just`. Update programs and tests that compare this text (#2131).
- `run`, `build` and `dev` read `bun.lock` and `package-lock.json` for the host packages that `foreign` blocks use. A broken lockfile, a package missing from `package.json` or from the lockfile, and a requirement or version that differs from the lockfile or from the installed package are now errors. Run the install command of the package manager again to fix them (#2106).
- A public declaration that shows a type or trait declared without `pub` is now an error (`SES-T0603`), not only a `pub alias`. This includes the failure type of `main`, as in `pub effect fn main -> Unit fails AppError`, and the inferred contract of a `pub effect fn` that leaves it out. Add `pub` to the type or trait, or use `pub opaque type` to keep its constructors hidden (#2132).
- An `import` after a declaration is now a syntax error. Move it to the top of the file (#2132).
- `seseragi/sqlite` refuses SQL with more than one statement, and values that do not match the number of parameters, instead of dropping the rest. Write one `Statement` for each statement and pass exactly the values that it takes (#2168).
- `seseragi/sqlite` binds a `Float` without a fraction, such as `floatValue 3.0`, as a real. Before, it became an integer, so `select ? / 2` gave `1` (#2168).
- Type parameters must start with an uppercase letter: write `fn f<A> x: A -> A` instead of `fn f<a>`. Field names must start with a lowercase letter, also where a type declares them. Both are now errors at the declaration (`SES-P0001`) (#2171).
- An operator of precedence 8 binds tighter than a prefix `-`, `!` or `*` on its left, as the specification says. Write parentheses, as in `(-a) ^^ b`, to keep the earlier meaning (#2171).
- An operator can no longer contain `//`, which starts a comment, or start with `...` (#2171).
- Two actions of one `do` block that need a service of the same name with different types are now an error (`SES-E0001`), also in a nested `do`. Before, a value of the wrong type could reach the program. Give each service its own field name (#2125).
- A nested `do` whose last action never fails, as in `v <- effects.scoped $ do { ...; signals.read count }`, now has the type of its value. The native target builds such a program, and using the value as another type is now an error (`SES-T0101`) (#2112).

### Added

- `==` works on `Json`. The order of object fields does not matter, and numbers compare by value, so `1` equals `1.0` (#2131).
- Symbols such as `<:`, `>:` and `>->` can be declared as operators (#2171).
- `==`, `show` and `debug` work on `Ordering`, `LoopControl`, `LogLevel` and the errors of `std/sse`, `std/http/multipart` and `std/web/file`. `show` and `debug` work on `LogValue` and `LogEvent`, and `==` works on the errors of `std/web/navigation` and `std/web/storage`, on `StorageArea` and on `UrlBuildError` (#2131).

### Fixed

- `seseragi/sqlite` reports input that SQLite cannot take, such as empty SQL or `NaN`, as a `DriverFailure`, and an integer column outside the range of `Int` as a `RowDecodeFailure`. Both stopped the program before (#2168).
- A `seseragi/sqlite` database stays usable after a statement ends its transaction, and the statements after it do not run (#2168).
- A string or character without a closing quote is an error (`SES-P0001`). Before, the opening quote became part of the value (#2171).
- A comment right after an operator, as in `let a =// note`, and a line that starts with `..`, `..=` or `:=` are read as specified. The formatter writes optional fields as `id?: String` (#2171).

## [0.83.14] - 2026-12-24

### Added

- `seseragi lint --explain` and the language server also show where the expected type comes from when it is fixed by a use of a generic name: the generalized type, the type of this use, and the argument or field that fixed it (#1666).
- They also explain mismatches of lambdas and elements inside arrays, Lists, tuples, records and struct fields, of annotated lambda parameters, of array indexes, and of the ends of a range (#1666).
- Native programs can connect to `wss://` servers with the default `WebSocketClient`. It uses the same TLS and the same bundled certificate authorities as `https://`, and does not read the certificate store of the OS. An expired or untrusted certificate, or one for another host, fails with `WebSocketConnectionFailed` before the handshake request is sent (#2056).
- Editors that support a hierarchical outline show local functions under the function that contains them (#2108).

### Changed

- Signature help points at the argument under the cursor instead of the number of applied arguments. Hover on an argument shows the type of that argument, and completion of a record field says whether it is required (#2128).
- The default native `WebSocketClient` is now an official provider crate, shared with `HttpClient`. A `seseragi.lock` that names the native official providers must be updated with `seseragi lock update` (#2056).

### Fixed

- Rename changes only names. It replaced the whole declaration of a type parameter, dropped the arguments of a generic type such as `Box<Int>`, and renamed the field of a record written as `{ size, }`. A rename that would make a name refer to another symbol now stops with an error (#2108).
- The formatter joins a type parameter list that is broken over lines inside a block with comments (#2108).
- A `do` block that ends with `signal := value` or `*signal` type checks as an argument of a function, as it does with `signals.set` and `signals.read` (#2105).
- The default native `WebSocketClient` cuts the connection when the peer does not answer a close within 30 seconds. `messages` then ends with `RemoteClosed` with code 1006. Before, the connection and its thread stayed until the peer disconnected (#2093).

## [0.83.13] - 2026-12-24

### Added

- `seseragi lint --explain` also explains type mismatches in bindings, lambda bodies, patterns, conditions and guards, `if` and `match` branches, array and List elements, and struct fields. For a missing instance it lists the candidates and why each one does not fit (#1666).
- The language server shows the same explanations: the code actions "Explain the type mismatch" and "Explain the missing instance", and the command `seseragi.explainDiagnostic`. VS Code prints them to the "Seseragi Type Explanation" output (#1666).
- A `match` that misses cases lists every missing pattern. The code action "Add the missing arms" adds an arm for each, and "Add a catch-all arm" adds one `_` arm (#2064).

### Fixed

- An import that does not resolve and an error in `seseragi.toml` are reported at their line and column. A package with a `seseragi.lock` no longer reports a manifest error as an outdated lockfile (#2063).
- `[build].profile` in `seseragi.toml` also applies to native builds and to the programs listed in `web.programs`. A package that sets `release` now gets a release build there too (#2053).
- The specification writes the standard library signatures in valid syntax, and states the environment that `streamResponse`, `response` of `std/sse` and `listen` of `std/websocket/server` need.
- `==` works on `HtmlBuildError` of `std/web/html` and on `DomError`, `HydrationMode`, `CleanupMode` and `DomOptions` of `std/web/dom`, and `show` works on the last three, as the specification declares (#2084).
- On the TypeScript target, a parameter, `let`, or pattern variable with the same name as an import now keeps its own value. It read the imported value without an error (#2129).
- An operator that a module republishes with `pub import { operator <+> }` can now be used through that module on the TypeScript target. The program stopped while it loaded (#2129).

## [0.83.12] - 2026-12-24

### Added

- `seseragi build --emit embedding` writes `host-embedding.js` and `host-embedding.d.ts`, which a JavaScript host imports to call the exported functions of a program. `create` starts a runtime, `invoke` calls a function and `close` ends the runtime. A `main` is not needed, and importing the file starts nothing (#1558).
- `--host-target` chooses the host at build time: `bun-process` (the default), `node-process` or `workers`. On Cloudflare Workers a program can use `Console`, `Logger`, `Clock`, `TimeZones`, `Random`, `Entropy`, `HttpClient` and `WebSocketClient`, without `nodejs_compat`. A service that the chosen host does not have stops the build with a diagnostic that names the function and the field (#1558).
- The official providers for Bun and Node export `createProvider`. Each Host Embedding runtime gets its own instances, so a host can run several runtimes at once and close one without affecting the others (#1558).

## [0.83.11] - 2026-12-24

### Fixed

- On the TypeScript target, a host release that fails after its registration was cancelled now stops the program with a defect, as on native, instead of being ignored (#1695).
- Names such as `package`, `private` and `static`, and string patterns with a digit after NUL, no longer generate JavaScript that fails to load (#2072).
- `std/regex` keeps matching time close to linear in the input length when repetitions are nested, as in `(a+)+b`, on both TypeScript and native targets. Match results do not change (#2066).

## [0.83.10] - 2026-12-24

### Fixed

- On the TypeScript targets, a defect in the request body of `http.exchange`, or in the input of a child process, ends the program as a defect instead of becoming a typed failure (#2071, #2073).
- On Bun, a child process that stops reading its input no longer ends the program with an unhandled `EPIPE` error (#2073).
- Cancelling a child process no longer waits for the processes that the child started (#2075).
- A child process that ends before it reads all of its input always reports its exit. `runCaptured` returns its result, and `runStreaming` sends the exit event instead of failing with `ChildInputFailed`, on the TypeScript and native targets (#2080, #2081).

## [0.83.9] - 2026-12-23

### Added

- Native programs can use `https://` URLs with the default `HttpClient`. It supports TLS 1.2 and 1.3 and trusts only the certificate authorities bundled with the toolchain; it does not read the certificate store of the OS. On x86_64 it needs AES, PCLMULQDQ, BMI1, BMI2, ADX, AVX and AVX2, and returns `HttpTlsFailure` before connecting when the CPU lacks one of them (#1438).

### Changed

- The default native `HttpClient` is now an official provider crate that uses the same Rust ABI as external providers. Building it needs no network access and no C compiler. A `seseragi.lock` that names the native official providers must be updated with `seseragi lock update` (#1438).
- Release archives and installations include `THIRD-PARTY-LICENSES`, the licenses of the bundled crates (#1438).

## [0.83.8] - 2026-12-23

### Changed

- The TypeScript runtime's `createHostRuntime` takes one entry for each field of the environment, in the order the services are made, instead of a map from provider identities. Two fields that use the same provider get separate instances, and they are closed in reverse order. `HostInvokeError`, whose `code` is `closed`, `unknown-function` or `invalid-input`, replaces `HostRuntimeClosedError`. No code that the CLI generates uses either (#1558).
- `invoke` of a Host Embedding runtime checks and copies its input and its result by the rules of 7.12. An input of the wrong type rejects with `invalid-input` before the function starts, and the message names the place, not the value (#1558).

### Fixed

- When a Host Embedding runtime fails to close one service, it still closes the others. The first failure is reported and the rest are attached to it as notes (#1558).
- Aborting an `invoke` after its function already failed with a defect no longer turns the result into a cancellation (#1558).

## [0.83.7] - 2026-12-23

### Added

- `seseragi options --json` lists the options each command accepts, with their spelling, value type, default and manifest key (#1931).
- `seseragi target capabilities process|web|native --json` reports the services and features a target supports. It is built from the same tables the build checks against (#1931).
- `seseragi run` and `seseragi build` accept `--locked` for packages. A missing, outdated or mismatched `seseragi.lock` stops the command with exit code 1 before it updates, writes or runs anything (#1931).

### Fixed

- `seseragi run --help` no longer lists `--target web`, which `run` always rejected. The help of `build` and `dev` lists `wasm` (#1931).

## [0.83.6] - 2026-12-23

### Added

- A `foreign` declaration can state how long the host keeps a callback: `until-settled` until the task completes, and `retained` until a release Task written `= release name` ends the registration. Both work on the TypeScript and native targets. Cancelling a registration that is still in progress releases it (#1695).
- `seseragi dts convert` writes the lifetimes, the registration type and the release Task from the `callbacks` settings. `function:<export>` names a function of the same namespace by its full path (#1695).

### Fixed

- Opaque types declared in a `foreign` namespace are accepted in the declarations of that block (#1695).
- Native programs can use the values of `foreign` opaque types as results of Effect operations such as `attempt`, `bracket` and `timeout` (#1695).

## [0.83.5] - 2026-12-23

### Added

- Native programs can call `sendBytes`, `sendEmpty` and `exchange` of `std/http` through an external Rust `HttpClient` provider. The provider registers `exchange` with `subscription_with_attachment` and pulls the request body through the `Attachment`; a provider registered without one stops the program before `main` with exit code 2 (#1106).

## [0.83.4] - 2026-12-23

### Added

- `seseragi lint --explain d1` also explains argument and operand types that do not match, and function bodies that do not match the declared result type, including the success type of an `effect fn`. Each explanation lists the two constraints in source order with their byte ranges, names type variables `a`, `b`, `c`, and shows types that inference did not fix as `<unknown>` (#1666).

## [0.83.3] - 2026-12-23

### Added

- `seseragi build --emit` chooses what a build writes. `javascript` is the default, and `none` only checks the program (#1558, #1931).
- `--emit declarations` writes `host-embedding.d.ts`, the TypeScript declarations of the functions `run.exports` selects for a Host Embedding. It is declarations only: no `create` to run is generated yet, and the type of `bindings` will become narrower in a later version (#1558).
- `--emit interface` writes `host-embedding.json`, the same functions with their Seseragi types, for tools (#1558).

## [0.83.2] - 2026-12-23

### Added

- Native programs can call `runStreaming` through an external Rust `ChildProcesses` provider. The provider registers it with `subscription_with_attachment` and pulls the input stream through the `Attachment`; a provider registered without one stops the program before `main` with exit code 2 (#1106).

## [0.83.1] - 2026-12-22

### Added

- Starting with toolchain 0.83.1, `std/test` provides `property` with seeded generation and shrinking, plus `functorLaws`, `applicativeLaws`, `monadLaws`, `semigroupLaws` and `monoidLaws` to group checks by law (#1666).

## [0.83.0] - 2026-12-22

### Changed

- Native HTTP servers reject response header names that are not HTTP tokens and values with control characters other than HTAB or characters above U+00FF. Remove or encode them before building the response (#1995, #2003).
- Native multipart MIME types and the MIME types of browser files allow only spaces and tabs around parameters and no control characters other than HTAB in quoted values (#1997, #1999, #2025, #2026).
- Native HTTP and WebSocket servers reject hostnames that are empty or contain whitespace or control characters. Native WebSocket servers also reject paths containing `#`. Pass a trimmed hostname and a path without a fragment (#2008, #2010, #2011, #2012).
- TypeScript child process hosts reject NUL in arguments, directories, environment entries and executable paths, empty executables and directories, and path separators in executables looked up on the search path. Use the path form for executables with a separator (#2029, #2030).
- WebSocket providers for both runtimes must report close codes from 1000 to 4999, and accepted server connections must have a protocol that is empty or one the server offers. TypeScript connection attachments must be closed records (#2031, #2034, #2035, #2036).
- External filesystem providers for native programs must return directory entry names that are not empty, `.` or `..` and contain no `/` or NUL; other names are provider defects (#2018, #2020).
- TypeScript entropy and random providers reject sizes outside their documented bounds with a `RangeError` before calling the adapter (#2037, #2038).

### Fixed

- Native `withLastEventId` returns `InvalidSseEventId` for an id that cannot be a header value instead of panicking; HTAB stays valid (#1991, #2000).
- Native `requestPath` returns `/` for a request URL without a path (#2011, #2012).

## [0.82.0] - 2026-12-22

### Changed

- HTTP request and response header values reject every control character except HTAB, and TypeScript response header names must be HTTP tokens. Remove other control characters before building headers. Native server responses still accept control characters other than CR and LF (#1993, #1994, #1996).
- On the TypeScript runtime, `withLastEventId` returns `InvalidSseEventId` for an id that cannot be a header value instead of failing with a defect; HTAB stays valid (#1991, #1992).
- `parseUrl`, `resolveUrl` and `parseQuery` in `std/web/navigation` return `InvalidPercentEncoding` for percent escapes that are not UTF-8. Encode such text as UTF-8 first. The current location still accepts these URLs (#2013, #2014).
- On the TypeScript runtime, multipart MIME types allow only spaces and tabs around parameters and no other control characters in quoted values (#1997, #1998).
- TypeScript WebSocket servers reject blank hostnames, hostnames with whitespace or control characters, and paths containing `#`. PostgreSQL connection strings and SQLite filenames must not contain NUL (#2008, #2009, #2018, #2019).
- TypeScript providers must return HTTP headers with token names and valid values, durations within the nonnegative 64-bit range, closed time zone records, directory entry names without separators, and file timestamps without leading zeros. WebSocket host operations accept only connections issued by the host and valid close codes and reasons (#2004, #2005, #2006, #2007, #2015, #2016, #2018, #2019).

### Fixed

- The browser HTTP client checks streaming request headers, empty URLs and declared body lengths before starting a request (#2021, #2022).

## [0.81.0] - 2026-12-22

### Changed

- TypeScript providers must return closed records with exactly the declared own data fields. Remove extra properties and replace accessors with data properties in storage, navigation, entropy, random, child process, HTTP and WebSocket errors, child signals and browser storage inputs (#1974, #1976, #1978, #1980, #1983, #1988).
- Remove whitespace and control characters from provider, service, operation, handle, module and export identifiers. Use nonblank source paths without NUL or line breaks. Named codec identities must be trimmed and control-free, and named decoders must return a defined value (#1970, #1972, #2024).

### Fixed

- Record projection and PostgreSQL and SQLite rows preserve `__proto__` as a data field. File metadata rejects negative sizes (#1970, #1986).
- Navigation validates decoded URLs and reports invalid host locations as failures. Browser navigation stops retaining a detached listener (#2024, #1988).
- Closed WebSocket connections release their tokens. HTTP request bodies exceeding the declared byte length fail before copying the excess chunk (#1990).
- The Rust provider ABI conformance check validates the subscription attachment operations introduced in 0.77.0 (#1956).

## [0.80.0] - 2026-12-22

### Added

- `seseragi dts convert` generates foreign constructor, method, and property bindings for TypeScript classes (section 8.10), using a stable fallback name with a `SES-F0104` warning on member name collisions (#1927, #1935).
- `seseragi dts convert` supports opt-in discriminated union conversion via `[entries.<name>.symbols.<symbol>.union]`, generating ADT definitions, decoders, and linear-size encoders that wrap record constructors/patterns in parentheses and call `map.empty ()` (#1927, #1939).
- Host embedding specification additions in sections 11.14 and 15.63 (#1558, #1961).
- TypeScript runtime adds `createProviderRuntimeOwner` and `defineProviderFactory` so factory-backed provider instances stay isolated per runtime while v1 fixed entries retain global singleton ownership via `runtimeState()` (#1558, #1965).
- TypeScript runtime adds `createHostRuntime` and `HostRuntimeClosedError` for isolated host embedding on `node-process` and `bun-process` with 4-outcome invocation results (`success`, `failure`, `defect`, `cancelled`) and rejects `bindings` on v1 providers without `factoryExportName` (#1558, #1966).
- TypeScript runtime adds `renderHostEmbeddingDeclaration` for typed `.d.ts` host embedding declarations and includes `host-embedding.ts` and `host-embedding-dts.ts` in runtime staging (#1558, #1967). It rejects reserved keywords, generated names (`HostInvokeOptions`, `HostInvokeResult`), and shadowed built-in types (`Promise`, `Readonly`, `Record`, `AbortSignal`).
- TypeScript foreign boundary enforces callback lifetimes (`during-call`, `until-settled`, `retained`) with `CallbackReleasedError`, propagates `CallbackScope` into records, adds `setCallbackReleasedHandler` and `withRetainedCallback`, and accepts an optional external `callbackScope` in `invokeForeignTask` (#1695, #1957, #1968).

### Changed

- Foreign callbacks passed through the TypeScript runtime now throw (or reject for `invocation: "promise"`) with `CallbackReleasedError` when invoked after their lifetime ends. Callers retaining callbacks past the foreign call or promise settlement must declare `lifetime: "retained"` and release them explicitly (#1695, #1957, #1968).

### Fixed

- `seseragi dts convert` preserves all type parameters of unconstrained functions with TypeScript defaults and records the policy in generated metadata (#1927, #1933).
- `seseragi dts convert` rejects non-normalized declaration, output and projection policy paths on every platform. Replace drive prefixes, empty segments and dot segments with normalized package-relative paths (#1951, #1953).
- Foreign `packageUri` formatting in runtime diagnostics returns `null` instead of throwing on malformed `file:` URLs or invalid percent-encoding (#2027, #2028).

## [0.79.0] - 2026-12-21

### Added

- `seseragi build` accepts `--diagnostic-format text|json`, and `seseragi run` and `seseragi build` accept `--deny-warnings`, as section 12.19 of the specification lists (#1931). With `--deny-warnings`, a warning stops the command with exit status 1 before it runs the program or writes output. The diagnostic keeps its severity and code, as section 12.13 says. The native and wasm targets refuse `--diagnostic-format json` and `--deny-warnings` with exit status 2.
- `seseragi format` accepts `--stdin-file path`, `--range-start-byte n --range-end-byte n` and `--diagnostic-format text|json` (section 12.19). `--stdin-file` reads standard input like `-` and names the path in diagnostics. A range formats only the complete nodes it touches, as LSP range formatting does (section 12.8). Both ends are required, and a range applies to one file or standard input.
- `seseragi doc` accepts `--output path` (section 12.19). The directory must be inside the package; an absolute path or a `..` segment is refused. The default stays `dist/doc`.
- Section 12.13 of the specification now lists five codes the tools already emit: `SES-K0200`, `SES-F0100`, `SES-F0105`, `SES-F0106` and `SES-F0110`.
- Use `seseragi run --show-internals` to display available diagnostic frames for unhandled `Js.Error` failures and runtime defects in process text output (#1666).
- `seseragi lint --explain d1` shows the conflicting annotation and literal types and their byte ranges for a local let binding. Use the diagnostic ID from JSON output for the same source (#1666).
- Starting with toolchain 0.79.0, `Eq` and `Show` work on `LocalResolution`, `ScheduleDecision`, `ChildInput`, `ChildEvent`, `CapturedProcess`, `ResponseHead`, `Response` and `HttpEvent` on both TypeScript and native targets. `Executable` also supports `Show` (#1627).
- `Duration`, `UtcOffset`, `ZonedDateTime`, `Status` and `Headers` gain `Eq` and `Show`. `Instant`, `Path` and `Bytes` gain `Show`. Displaying bytes or headers prints only the byte length or entry count, including in nested values. Equality still compares contents.
- `RandomRangeError` supports `Eq`. Two `InvalidProbability` values compare equal when `std/float.totalCompare` returns `Equal`, including two NaNs. Negative and positive zero compare differently. `Float` itself still has no `Eq`.

### Changed

- Layout roots, dependency paths and module paths now reject Windows drive prefixes on all platforms. Replace paths such as `C:/src` or `C:src` with package-relative paths such as `src`. Dependencies may still use `../lib` (#1941).
- Each tool in `seseragi.toml` now requires a table. Move settings such as `formatter = true` under `[tool]` to `enabled = true` under `[tool.formatter]` if the formatter supports that option (#1943).
- Provider package names cannot start with the reserved segments `std`, `self`, or `gen`. Use a non-reserved package namespace and replace trailing or repeated hyphens in target identifiers with a valid kebab-case name (#1946).
- Web applications now reject explicit process shutdown settings. If `run.target` is `"web"`, remove `signal_mode` and `shutdown_grace_ms` from `[run]` in `seseragi.toml` (#1945). Rust callers matching `ManifestError` exhaustively must handle `ManifestError::WebSignalSetting(key)`.
- Test and benchmark discovery on TypeScript and native now rejects leading or trailing Unicode whitespace and any C0 control character or DEL in case names, suite names, and test skip reasons. Remove these characters and update exact-name filters and benchmark baselines that refer to renamed cases (#1952).

### Fixed

- The lockfile reader now rejects packages missing `dependencies`. Use `dependencies = []` for packages without dependencies or regenerate the file with `seseragi lock update` (#1949).
- Web package diagnostics now name the reserved output that conflicts with a public asset and explain how to rename the entry. Spec §11.10 lists all six reserved names (#2043).
- Language and dependency ranges now ignore SemVer build metadata when ordering versions (#1938). This minor release can reject previously accepted manifests. For example, to include `0.1.0`, replace `<0.1.0+ci` with `<=0.1.0`. Exact version pins still distinguish builds.
- `seseragi run` and `seseragi build` on a package now print the warnings the compiler keeps for the root package's modules, such as `SES-L0101`, as they already did for a single file. They used to be dropped.
- The language server now returns no inlay hints when a range splits a Unicode character or exceeds a line. Whole-document requests can still end beyond the document (#1934).
- LSP completion stays scoped to the imported module or receiver while you type a member name (#2032).
- The formatter now puts the blank line between `impl` or `instance` members before the next member’s leading comments, keeping documentation with its declaration (#2039).

## [0.78.0] - 2026-12-21

### Added

- Support for the irrefutable `()` unit pattern in `let`, `do`, and `match` patterns, matching specification sections 3.2.2 and `grammar.md` (#1913, #1959). Type mismatches against non-`Unit` values report a diagnostic.

### Changed

- Added `SurfacePattern::Unit { span: ByteSpan }` to the public `seseragi_syntax::SurfacePattern` enum. This is a minor release because external Rust callers that exhaustively match `SurfacePattern` must handle the new variant.
  - Migration: add a `SurfacePattern::Unit { span }` arm (or a wildcard `_` arm) to exhaustive matches on `seseragi_syntax::SurfacePattern`.

## [0.77.1] - 2026-12-21

### Fixed

- The lexer now stops line comments and unterminated string/char literals (including those ending with a trailing backslash) before `\r\n` as well as `\n`, so trailing `\r` is kept out of `TriviaComment`, `TriviaNewline` is preserved, and the following line is not swallowed (#1954, #1955).

## [0.77.0] - 2026-12-21

### Added

- Added `Attachment` support for subscription input streams in `seseragi-provider-abi` (ABI major version remains `1`): `Attachment`, `AttachmentItem`, `AttachmentSource`, `Provider::subscription_with_attachment`, `Provider::accepts_attachment`, and `start_subscription_with_attachment` (#1106, #1956).
- `start_subscription_with_attachment` now closes the input attachment on early rejection (`MissingAttachmentSupport` and `NoHandler`), and `Attachment::next` re-checks the closed state after releasing the source lock so a racing non-blocking `close()` never drops the source close notification.

### Changed

- Added `StartError::MissingAttachmentSupport(String)` to the public `bridge::StartError` enum in `seseragi-provider-abi`. This is a minor toolchain release because Rust callers that exhaustively match `StartError` must handle the new variant.
  - Migration: add a `StartError::MissingAttachmentSupport(op)` arm (or a wildcard `_` arm) to exhaustive matches on `seseragi_provider_abi::bridge::StartError`.

## [0.76.1] - 2026-12-21

### Changed

- Added a note in section 10 (`std/http`) summarizing the rule from section 15.55 that native `HttpClient` implementations using TLS (including external providers) trust only the toolchain-bundled CA list by default and do not read the OS certificate store or `NODE_EXTRA_CA_CERTS`, `SSL_CERT_FILE`, or `SSL_CERT_DIR`, with a pointer to section 15.50 for current built-in support (#1438, #1964). No implementation change.

## [0.76.0] - 2026-12-21

### Removed

- The public Rust API for registering a process-wide HTTP and WebSocket connector has been removed from `seseragi-native-runtime` (#1438). This is a minor release because Rust integrations that used `native_http_register_connector`, `native_http_connect_tcp` or the associated transport types must change.
  - Remove the registration call and the imports from the native runtime. A replacement must implement the whole client service through `seseragi-provider-abi` v1. External `WebSocketClient` implementations can already do this. External `HttpClient` support is still pending, so there is no direct replacement for a custom HTTP connector yet.
  - Seseragi applications need no source changes. The built-in clients still return `HttpTlsFailure` for HTTPS and `WebSocketConnectionFailed` for WSS.

## [0.75.4] - 2026-12-21

### Changed

- Section 1.3 now explains when a line starting with `-`, `*`, or `!` begins a new expression. Parsing is unchanged (#1666).

## [0.75.3] - 2026-12-21

### Changed

- Resolved specification details from the 2026-12-20 decision items without changing existing runtime behavior (#1958):
  - `docs/spec/03-data-and-expressions.md` and `docs/spec/grammar.md`: clarified `()` as an irrefutable `Unit` pattern, extracted `pattern-literal` (excluding `FLOAT` and `TEMPLATE_STRING`), and noted that `{`-leading `match` / `for` subjects require parentheses (#1913).
  - `docs/spec/07-typescript-interop.md`: kept fewer-argument callback calls as runtime defects instead of implicitly filling `undefined` for `Unit`, and documented `callback(undefined)` / `Js.Callback` (#1926).
  - `docs/spec/08-dts-conversion.md` and `docs/spec/12-tooling.md`: clarified `SES-F0110` for missing adapters, mutable tuple `[A, B]` handling, and warning usage of `SES-F0103` / `SES-F0104` (#1927).
  - `docs/spec/12-tooling.md`: clarified CLI `--locked` and `--emit` exit behavior (#1931), and scoped mid-scalar LSP request errors to diagnostic operations so `selectionRange` keeps returning `null` (#1937).

## [0.75.2] - 2026-12-21

### Changed

- Clarified section 10.19 of the specification that `std/benchmark`'s `Random` consumes one output on `chance 0.0` and `chance 1.0` to preserve existing benchmark sequences and historical comparability, while always returning `False` and `True` respectively. Section 10.10 now references this exception (#1912, #1960). No implementation change.

## [0.75.1] - 2026-12-20

### Fixed

- On the TypeScript target, array concatenation, flat maps, and nested comprehensions no longer pull the sorting module into release bundles. Large inner arrays still flatten in source order without hitting the JavaScript argument limit (#1929).

## [0.75.0] - 2026-12-20

This is a minor release because `seseragi dts convert` now writes different bindings for some existing settings, and some settings it used to ignore are now errors (#1927).

### Changed

- `evaluation = "pure"` no longer turns every converted function into `pure fn`. It only states that loading the module is pure, which section 8.15 of the specification requires before any function may be `pure fn`. Each pure function is now approved on its own, as section 8.7 says.
  - Migration: for each function that should stay `pure fn`, add `mode = "pure"` under `[entries.<entry>.symbols."<name>"]` in the binding settings, then run `seseragi dts convert` again. Without it, the function is generated as `task fn`.
- A `void` parameter now becomes `Js.Undefined`, as section 8.4 says. Only a function or callback result written `void` stays `Unit`. `f(x: void): void` used to become `task fn f x: Unit -> Unit`.
- Settings that do not fit the declaration are now errors with `SES-F0102` instead of being ignored (sections 8.15 and 8.16): a `parameters` or `callbacks` entry for a parameter the function does not have, `callbacks` on a parameter that is not a function, `overloads` on a function that is not overloaded, two `overloads` entries that pick the same signature, `local` on an overloaded function, function settings (`mode`, `parameters`, `result`, `callbacks`, `overloads`, `unsafe_any`) on a type or namespace, and `union` on a function or namespace.
- `seseragi dts convert` prints each diagnostic at `file:line:column`, followed by its symbol and, for a type it cannot convert, the type as written. It used to print byte offsets where the line and column would be.

### Added

- `readonly [A, B]` is converted to the tuple `(A, B)`, as section 8.6 says. It used to stop with `SES-F0101`.
- `type = "Js.Unknown"` under `parameters` or `result` approves the `Js.Unknown` fallback that sections 8.11 and 8.12 describe, with a warning. The error for a type that cannot be converted now names this setting, or `unsafe_any = true` for `any`.
- `local` now renames a type or a namespace, as section 8.17 says. It used to be ignored. A configured name that collides with another name in the same scope is refused with `SES-F0104`.
- Exported values (`export declare const`, `let`, `var`), class constructors, methods and properties, and enum members get no generated binding. They are now listed as `SES-F0104` warnings and in the `unsupported` list of the conversion report, as sections 8.1, 8.10 and 8.15 require. They used to be left out silently, and `unsupported` was always empty. A value exported through a list, as in `declare const v: string; export { v as w };`, is reported as `w`; it used to stop the conversion with `SES-F0100`.
- When `seseragi dts convert` runs again, it warns with `SES-F0103` about each binding whose generated signature changed or that was removed since the previous run (section 8.14).

## [0.74.3] - 2026-12-19

### Added

- `Js.nullableToMaybe : Js.Nullable<A> -> Maybe<A>`, which section 7.8 of the specification names, is now available on the TypeScript target (#1922). `null` and `undefined` become `Nothing`, and any other value becomes `Just`. The name used to be refused with `SES-N0001`. A declaration of your own named `Js` still takes precedence. The native target refuses it, as it refuses the other `Js.*` boundary types (section 7.16).

### Fixed

- A synchronous callback passed to a `foreign` function no longer fails when the host calls it with more arguments than it declares, as `values.map(callback)` does (#1922). The extra arguments are dropped; fewer arguments are still a runtime defect. Section 7.11 now states this.
- When a `pure` foreign function throws, the defect message now ends with the reason, such as `foreign pure binding call threw: argument 1 was called with 0 argument(s), expected 1`. It used to say only `foreign pure binding call threw`.

## [0.74.2] - 2026-12-19

### Fixed

- On the TypeScript target, `std/array.concat`, `std/array.flatMap`, Array's `>>=`, and nested comprehensions can now flatten large arrays without hitting the JavaScript argument limit (#1923). A single large inner array used to stop the program with `Maximum call stack size exceeded`.

## [0.74.1] - 2026-12-19

### Added

- A `foreign` function can end with one rest parameter, as section 7.8 of the specification says (#1917). `pure fn join separator: String -> ...parts: Array<String> -> String` is called as `join ", " ["a", "b"]`, and the TypeScript adapter calls the host once as `join(", ", "a", "b")`. Such a declaration used to be refused with `SES-P0001`.
  - The rest parameter's type is `Array<A>`; another type is refused with `SES-F0001`. A function may have only a rest parameter, as `seseragi dts convert` writes for `max(...values: number[])`. A method writes it after the receiver, and a property cannot have one.
  - On the native target, the bridge receives the rest parameter as one `Value::Array` at the end of the arguments (section 7.16).

## [0.74.0] - 2026-12-19

### Changed

- **Breaking:** a `foreign "typescript"` member whose parameter, result or value type cannot cross the host boundary is refused with `SES-F0001` when the program is compiled (#1917). Section 7.7 of the specification says that a struct or an ADT does not cross implicitly. Such a member used to compile and stopped with "uses an unsupported foreign boundary type" when it was called. The types that cross are primitives, `Js.*`, `Array`, tuples, records, functions, `Bytes`, `BigInt`, `Decimal`, the opaque types of the foreign block and type parameters.
  - To update a program, give the member a type that crosses, such as `Js.Unknown` or an opaque type, and convert the value in Seseragi code.
- A trait instance written with `impl`, as in `impl Show<User>`, is reported as `SES-T0502` with a fix that writes `instance`, as sections 3.12 and 12.13 say (#1917). It used to be `SES-T0503`.
- An instance that is both derived and written as an `instance` is reported as `SES-T0401`, as sections 4.9 and 12.13 say (#1917). It used to be `SES-T0202`, the code for an ambiguous instance.

### Fixed

- The example in section 4.9 of the specification derives `Debug` for `UserId`, so `User`'s `deriving Debug` compiles (#1917).
- Section 3.2 says that a name of an outer scope can be shadowed and that binding the same name twice in one block or module is `SES-N0002`, as section 3.2.1 and the diagnostic registry already said (#1917).

## [0.73.1] - 2026-12-19

### Fixed

- `std/float.parse` now reports the first incorrect UTF-8 byte when reading `NaN`, `Infinity`, or `-Infinity` (#1918). For example, `NaN!` points to the `!` at offset 3 and `-Infi` points to the end of the input at offset 5.

## [0.73.0] - 2026-12-19

### Changed

- **Breaking:** `empty` in `std/stream` takes `()`, as section 10.12 of the specification and the other `empty` functions of the standard library do (#1915). `stream.empty ()` used to stop with "Function was called with the wrong number of arguments", and `stream.empty` without `()` was the empty stream. The stream still fits any requirement and failure type around it.
  - To update a program, write `stream.empty ()` where it wrote `stream.empty`.

## [0.72.1] - 2026-12-19

### Fixed

- The grammar in the specification lists the range operators `..` and `..=` among the infix operators (#1913). Section 1.7 places them between levels 4 and 3: they bind more loosely than `+`, `-`, and `:`, and more tightly than the comparison operators, and they are left-associative. The compiler already read them this way.
- Examples in the specification parse as written (#1913). The PostgreSQL and SQLite examples write their comment with `//`, and the web UI example names the file type as `file.File` after `import * as file from "std/web/file"`.

## [0.72.0] - 2026-12-19

### Changed

- `seseragi test` で `random.chance` に 0 または 1 を渡しても、乱数を消費しなくなりました。これらの呼び出しの後に得られる乱数を固定値と比較するテストは、期待値を更新してください。通常実行とベンチマークの乱数列は変わりません。

## [0.71.1] - 2026-12-19

### Fixed

- A function body written as a block without `=`, as in `fn twice x: Int -> Int { x + x }`, is reported at the block as "The body needs `=` before it", with the help "Write `=` before the block, as in `= { ... }`" (#1892). It used to say "Ordinary functions require parameter and result type annotations", although the annotations were there. The same applies to `effect fn`, methods in `impl` and `instance`, operators, and functions in `rec`. A record type such as `-> { x: Int }` is not taken for a body.
- The grammar in the specification no longer lists a block without `=` as a function body (#1892). The parser never accepted that form. A body is always written after `=`, as in `= { ... }`.

## [0.71.0] - 2026-12-19

### Changed

- `seseragi test` では、同じシードを指定すると全ケースが同じ乱数列から始まります。ケースの追加や並べ替えでほかのケースの乱数列は変わりません。従来の発見順や大きなシードの丸めに依存する期待値は、新しい乱数列に合わせて更新してください。ベンチマークの乱数列は変わりません。

## [0.70.0] - 2026-12-18

### Changed

- **Breaking:** The standard `JsonDecode` instance for `Either` in `std/json` rejects fields other than `tag` and `value` with `UnknownJsonField` (#1904), as a derived ADT does. `{"tag":"Right","value":1,"x":0}` used to decode to `Right 1`. The decoder checks the tag first, then unknown fields, then `value`.
  - To update a program, remove the extra fields from the JSON, or decode it with a hand-written `Decoder` that reads only `tag` and `value`.

## [0.69.0] - 2026-12-18

### Changed

- **Breaking:** `parseUrl` in `std/http` rejects an empty fragment and an empty userinfo (#1902). `http://example.com/#` is now `HttpUrlContainsFragment`, and `http://@example.com/` and `http://:@example.com/` are now `HttpUrlContainsUserInfo`. They used to be `Right`. `parseUrl` and `resolveUrl` in `std/web/navigation` reject the empty userinfo the same way, with `UrlContainsUserInfo`.
  - To update a program, remove the `#` or `@` from the URL.
- **Breaking:** The date and time parsers in `std/time` read a year from 0 to 9999 only as four digits (#1902). `+002024-01-01` and `-000000-01-01` are now `InvalidDateTimeText { offset: 0 }`. They used to be `Right`. Years outside that range, such as `+010000` and `-000001`, still take a sign and six or more digits.
  - To update a program, write the year with four digits and no sign, as `2024-01-01`.

### Fixed

- The native target can show the fields of a `FileSystemError` in a generic function (#1902). `show e.operation` on an error taken from an `Either<FileSystemError, A>` stopped the build with "unproven native filesystem display evidence".

## [0.68.0] - 2026-12-17

### Changed

- **Breaking:** `parse` in `std/float` reads only the spellings of a number literal (#1900). `.5`, `1.`, and `01.5` are now `InvalidFloat`. They used to be `Right`.
  - To update a program, write `0.5`, `1.0`, and `1.5`. Where the text comes from outside, handle the `Left`.

### Fixed

- The `offset` of `InvalidDateTimeText` is the first byte that is wrong (#1900). It was often the end of the text: `2024-01-01t00:00:00z` gave 20 and now gives 10. This is for `parseLocalDate`, `parseLocalTime`, `parseLocalDateTime`, and `parseOffsetDateTime` in `std/time`.
- A date whose year does not fit in an `Int` is `InvalidDateTimeText { offset: 0 }` (#1900). The `year` of `InvalidDate` held a value outside `Int`, and arithmetic on it stopped the program with an internal error.

## [0.67.1] - 2026-12-17

### Fixed

- A common mistake is now one error at the token that is wrong, with the way to write it (#1897). Before, most of these were "Expected an expression here" for the whole expression:
  - `if a = 1 then …`, an `if` without `then` or `else`, and `=>` in place of `->`
  - `case` before a pattern, `,` between the arms of a `match`, and `match value with { … }`
  - `let x <- …`, `x = …` without `let`, and `for x in xs`
  - `{ x = 1 }`, a missing `,` between fields, and a bracket without its partner
- A name that exists but is used in the wrong form is no longer "not defined" (#1897). `Rect { width: 1 }` for a constructor says to write `Rect ({ ... })`, `Point 1` for a struct says to write `Point { ... }`, and `Int "3"` says that `Int` is a type.

## [0.67.0] - 2026-12-17

### Changed

- **Breaking:** a declaration that does not parse is now `SES-P0001` where it is written (#1876). It used to disappear, and the program ran without it. The new errors are:
  - an `import` or a `foreign` that is not complete, such as `foreign "typescript" "node:url" { … }` without `from`, or `import "./shop" { a }`
  - a `foreign` of a language other than `"typescript"`
  - code that is not a member in the body of a `foreign`, `trait`, `impl`, or `instance`, including code after a member
  - an `effect fn` in an `impl`. The method did not exist for its callers
  - a `trait` or an `instance` without a body, and a lone `let` or `effect`
  - a `let` without a value and an `effect fn` without a body (#1889). A `let x` failed at run time with `_ is not defined`
  - To update a program, complete the declaration or remove it. Write an `effect fn` in an `impl` as a `fn` that returns the effect, such as `fn run self: T -> Effect<{ console: Console }, ConsoleError, Unit> = …`. Add `{ }` to a declaration without members.

### Fixed

- A declaration that is not complete is reported once, at the mistake, with the way to write it (#1889). `struct X { a Int }` points at `a`, a missing `,` at the next field, a broken type such as `Array<Int` at the type, and `fn f x: Int -> Int` says that the body is missing. `type X` no longer adds an error at the declaration after it.
- In a `foreign` body, a member on the same line after a `namespace`, as in `namespace a { … } namespace b { … }`, is no longer dropped (#1876).

## [0.66.8] - 2026-12-17

### Fixed

- A lambda applied in place takes the types of its parameters from its arguments, so `5 |> \n -> n + 1`, `(\n -> n + 1) 5`, and `(\a b -> a + b) 1 2` need no annotation (#1896). Each used to stop with `Lambda parameter type unresolved`.

## [0.66.7] - 2026-12-17

### Fixed

- A method of an `opaque type` from another module now works, such as `(token ()).read` (#1890). The type check used to stop with `SES-T0101`, although the language lets other modules use an opaque type through its public methods. An `opaque struct` and an `opaque newtype` were not affected.

## [0.66.6] - 2026-12-17

### Fixed

- A method of a type now works when the module does not import the module that declares the type, such as `(made ()).kind` with only `import { made } from "./facade"` (#1887). For a struct, the TypeScript targets built a program that failed at run time with `kind is not defined`. For a `type`, a `newtype`, and an `opaque struct`, the type check stopped with `SES-T0101` on every target.

## [0.66.5] - 2026-12-17

### Fixed

- Formatting no longer moves the index of an array or tuple element to its own line, such as `values[9007199254740991]` in `[show values[0], show values[9007199254740991]]` at a line width of 32 (#1884). The index on its own line reads as an argument, so the formatted program failed with `SES-T0101`. The line width can be set only in the Playground; the default of 88 was not affected in the official sources.

## [0.66.4] - 2026-12-17

### Fixed

- Reading a field of an imported struct, or calling its method, now builds for the TypeScript targets when the module does not import the type of the result, such as `(basket ()).top` with only `import { basket } from "./shop"` (#1875). The build used to stop with `MissingExternalTypeBinding`. The native target was not affected.

## [0.66.3] - 2026-12-17

### Fixed

- A `match` on `eitherT.run` or `writerT.run` no longer reports its patterns when the type arguments of the inner `lift` are not fixed, as in `match eitherT.run (eitherT.lift [1, 2]) { … }` (#1869). The only error is now at the `lift` call. `writerT.lift (Just 1)` used to say that no `Monoid` instance matches, and now says that its type arguments could not be inferred.

## [0.66.2] - 2026-12-17

### Fixed

- On the native target, a module can now import functions that use types of the same name from different modules, such as `import { pick } from "./shop"` and `import { herd } from "./farm"` where each returns its own `Item` (#1861). The build used to stop with `ambiguous canonical type binding` unless the module imported or declared one of the types.

## [0.66.1] - 2026-12-17

### Fixed

- `seseragi format` no longer breaks a program by moving an argument away from its call (#1872). When an inline block passed the line width and an argument followed it, as in `boxed { … } other`, the argument went to a line of its own. In a `match` arm that was a syntax error.
- `seseragi format` settles in one run when something follows an inline block that passes the line width (#1872). An `else`, an operator, or a `;` stays on the line of the closing brace, and the next item starts a line of its own.
- Inline `match` arms that follow a split arm, as in `0 -> do { … }; _ -> …`, take the indent of the first arm in one run (#1872).

## [0.66.0] - 2026-12-17

### Changed

- **Breaking:** a record alias written alone in `with` is now `SES-E0001` at its name (#1865). For `alias AppEnv = { console: Console }`, `with AppEnv` used to require a field `appEnv` that the source never names, so a function that uses `Console` failed with an unclear error, and one that uses no service compiled. Only a standard service can leave out its field name, as the language specification (5.4) already says.
  - To update a program, write the services, such as `with Console` or `with { console: Console }`. To keep the field, name it, as in `with appEnv: AppEnv`.
  - `Effect<AppEnv, E, A>` with the same alias is unchanged.

### Fixed

- A name in `with` that needs a field name is now the only error for that mistake (#1865). The function body and its callers used to add `Effect body requires an environment not provided by with`.
- The language specification (0.3 and 6.11) shows `main` with `with Console`, which compiles, instead of `with AppEnv`, which does not (#1864).

## [0.65.0] - 2026-12-17

### Changed

- **Breaking:** the result of a function call is now `SES-T0101` where it used to be accepted because its type has the same name as the expected one (#1863). For `pub type Wrap = | Wrap Item` in `shop`, where `Item` is a `type` of `shop`, a module with its own `struct Item` and `fn make u: Unit -> Item` could write `Wrap (make ())`. The program compiled, and `show` printed `Wrap undefined`. The same was true of a struct field, an array element, and an argument of an imported function. A value written in place, such as `Wrap (Item { count: 1 })`, was already an error.
  - To update a program, pass a value of the type that the constructor, the field, or the function declares.

### Fixed

- A type that a module imports or declares is no longer mixed up with a type of the same name from another module that only appears in the type of an imported function (#1863).
  - With `import { Item } from "./shop"` and `import { herd } from "./farm"`, where `herd` returns the `Item` of `farm`, `show` and `==` on a value annotated as `Item` failed with `SES-T0201`.
  - A local `struct Item` beside an imported function that returns a `type Item` failed with `SES-T0101` on `show` and on field access.

## [0.64.0] - 2026-12-17

### Changed

- **Breaking:** a type that is not `pub` keeps its identity in the `where` clause of a public trait's method (#1850). When the trait says `where Show<Hidden>`, an instance in another module could write its own type named `Hidden` there. That is now `SES-T0101`. The program used to compile, and failed at run time when the method used the constraint. The native build stopped with `SES-RUST-0001`.
  - To update a program, declare the type as `pub`, import it where the instance is written, and use it there. Or move the instance to the module that declares the trait.

### Fixed

- A type alias in the `where` clause of a public trait's method now means its target in other modules (#1850). With `pub alias Shown<A> = Maybe<A>` and `where Show<Shown<A>>` in the trait, `where Show<Maybe<A>>` in the instance was rejected with `SES-T0101` unless the module also imported `Shown`.
- On the native target, calling a method of an imported trait by its trait name, such as `Describe.describe value`, now works when the method has a `where` clause with a standard trait such as `Show`. The build used to stop with `SES-RUST-0001`.

## [0.63.4] - 2026-12-17

### Fixed

- The TypeScript generated for a module that declares a `struct`, a `pub alias`, or an `opaque type` in a `foreign` block now passes a strict type check when an imported function uses another type of the same name, such as `import { pick } from "./shop"` with `pick: Item` beside a local `struct Item` (#1862). The import used to conflict with the local type. Running the program was not affected.

## [0.63.3] - 2026-12-17

### Fixed

- Formatting a one-line `do { first; second }` inside a `$` or parentheses now settles in one pass when the line passes the width only because of its indent (#1849). The first run used to break after the `=` and the `$` as well, and a second run moved the lines back, so `seseragi format --check` failed right after `seseragi format`. The CLI, the editor and the Playground share the formatter, so all three are fixed.

## [0.63.2] - 2026-12-17

### Fixed

- On the native target, `MaybeT`, `ReaderT` and `StateT` now run on an `Either` whose failure type nothing fixes, such as `maybeT.lift (Right 1)`, as they already do on the TypeScript targets (#1856). The build used to stop with `MaybeT base Monad mismatch`. `map`, `>>=` and `do` on such a value work too.

## [0.63.1] - 2026-12-17

### Fixed

- The TypeScript generated for a call such as `Kind.kind value`, where another module declares the trait `Kind`, now passes a strict type check (#1855). It used to import a name that the other module does not export. Running the program was not affected.

## [0.63.0] - 2026-12-16

### Changed

- **Breaking:** a type alias written with `_` where a value type belongs is now `SES-T0601` (#1852). For `alias Text<A> = Either<String, A>` and `alias Constant<A> = Int`, both `value: Text<_>` and `value: Constant<_>` used to compile. The `_` in `Text<_>` matched any type, so a wrong value was not reported. The same type written without an alias, `Either<String, _>`, was already an error, and the language specification (2.10) already ruled out both.
  - To update a program, write a concrete type instead of `_`, such as `Text<Int>`, or add a type parameter to the function, such as `fn f<A> value: Text<A> -> Int`.
  - `_` still works where a type constructor is expected, such as `Lift<Text<_>, Int>` or `instance Functor<Text<_>>`.

### Fixed

- A type with a wrong number or kind of type arguments is now reported only where it is written, also when it goes through an alias. For `alias Names = Array`, or `alias X = Text` and `value: Text` with the alias above, passing a value to such a parameter used to add a second error, `SES-T0101`.

## [0.62.264] - 2026-12-16

### Fixed

- A value whose type is not fixed yet, such as `Nothing` or `Left x`, now fits the same places whatever the function around it calls its type parameters (#1853). Inside `fn f<A, B>` the open `A` of `Maybe<A>` was taken for the `A` of `f`, so these were rejected or accepted depending on those names:
  - `Both { first: Nothing, second: Just Nothing }` and `Sides { left: Left x, right: Right y }`.
  - `Pair (Left x, Right y)` for a constructor whose payload uses a type parameter twice.
  - `same (Left x) (Right y)` for a generic function.
- The arguments of a generic function or a constructor now fix each other's open parts in any order, as the fields of a struct already did. `same (Right y) (Left x)` used to be rejected under any names.
- `[Nothing, Just Nothing]` is now accepted outside functions with a type parameter `A` too.
- A `let` without a type annotation now generalizes every value with a type that is not fixed yet, as spec 2.5 says (#1853). Only function applications, tuples and records did so before. A `let` with one of these values could not be returned, passed on or compared unless the surrounding type parameter happened to be named `A`:
  - Struct values, such as `let c = Cell { v: Nothing, n: 3 }`, and struct values with a spread.
  - Arrays, Lists and comprehensions, such as `let c = [Nothing]`.
  - `if`, `match`, blocks and `do` blocks of monads such as `Maybe`.
- A field read such as `c.v` and an overriding spread such as `Cell { ...c, v: Just 1 }` now fix the open part of the struct they read from.
- The TypeScript generated for a monad `do` block that ends in a value such as `Nothing`, as in `do { x <- Just 1; Nothing }`, now passes a strict type check.
- The editor no longer shows internal names such as `Let35T0` for the type of a `let` value.

## [0.62.263] - 2026-12-16

### Fixed

- `seseragi format` no longer joins a line that starts a statement, a match arm, a declaration, or a member to the line before it (#1844, #1848). This also applies to formatting in the editor and the Playground. These used to be joined, which could leave a source that does not compile:
  - A statement written deeper than the `}` line before it.
  - A member of a `foreign` body with a `//` comment inside its head, such as `namespace // counters` before the name.
  - A `deprecated "..."` line in a `trait`, or a `namespace` line in a `foreign` body, written deeper than the member before it.
- `seseragi format` no longer puts an empty line between `deprecated "..."` and its member in an `impl` or an `instance` (#1843).
- `seseragi format` keeps `<` and `>` as type arguments when a `//` comment follows the `<`.

## [0.62.262] - 2026-12-16

### Fixed

- A call of a trait method with type parameters of its own now passes the strict TypeScript check when the method's first argument does not decide them (#1845). For example, `same 0 3 3` for `fn same<A> tag: T -> left: A -> right: A -> String where Eq<A>` used to fail with `TS2345`, because TypeScript fixed `A` to `unknown` at the first argument and then rejected the `Eq` dictionary. The generated call now uses the instantiation the checker proved, so `two 0 Nothing (Just 3)` also keeps `A` as `Maybe<Int>` instead of narrowing it to `Nothing`. Native results were already correct.

## [0.62.261] - 2026-12-16

### Fixed

- On the native target, `map`, `<$>`, `<*>`, `>>=`, `traverse` and `do` now work on an `Either` whose failure type nothing decides, such as `map (\n -> n + 1) (Right 1)` (#1841). They used to stop the build with `SES-RUST-0001`. `Valid 1`, whose error type nothing decides, builds there too.
- The TypeScript generated from the same expressions now passes the strict check. It used to name a type that nothing declares (`Cannot find name 'E'`). The program already ran correctly.

## [0.62.260] - 2026-12-16

### Fixed

- An instance without type parameters whose head holds an `Array` or a `List`, such as `instance Kind<Array<Int>>` or `instance Kind<Maybe<List<String>>>`, is now found from another module (#1840). It used to be `SES-T0201` (`no Kind instance matches the inferred call arguments`) on both targets, although the same instance worked in the module that defines it. An instance for another element type, such as `Array<String>` for `Kind<Array<Int>>`, still does not match.

## [0.62.259] - 2026-12-16

### Fixed

- A type constructor written with a trailing `_` in a type argument, such as `Lift<Either<String, _>, Int>`, is now the same type as `Lift<Either<String>, Int>` (#1839). A value of such a type used to be accepted only from an annotated `let` passed on as it is. These stopped with a type mismatch that could show the same type twice:
  - Putting it in an array, or passing it through `map` or a generic function.
  - Passing `Lift (Right 4)` directly to a function with that parameter type.
  - Passing it where the type is written without `_`, also across modules.
  - Using it with an instance such as `instance<F<_>> Run<Lift<F, _>> where Run<F>`, which stopped with `no Run instance matches the inferred call arguments`.
- Types in errors and in the editor now show such a constructor as `Either<String>` instead of `Either<String, unknown>`.

## [0.62.258] - 2026-12-16

### Fixed

- `seseragi format` now indents the lines that follow a `//` comment in the middle of an expression or a signature (#1832). This also applies to formatting in the editor and the Playground. Sources with no comment inside an expression or a signature are laid out as before.
  - The next line sits one level past the line where the declaration, member, statement, `match` arm, field or element starts. It used to sit at the same level, so `+ extra` after `let result = width // in pixels` looked like a statement of its own.
  - When a comment stands between `then` and `else`, `else` starts its own line and each branch sits one level past it. `else` used to move to the end of the branch before it.

## [0.62.257] - 2026-12-16

### Fixed

- An instance method whose `where` lists its constraints in another order than its trait now gets each dictionary it asks for, on TS and native (#1838). With `fn describe<A> ... where Show<A>, Eq<A>` in the trait and `where Eq<A>, Show<A>` in the instance, the check passed, but the TS program stopped with the Defect `__ssrg$evidence$0.eq is not a function`, and the native build stopped with `local callable dictionary trait mismatch`. The method now receives its dictionaries in the trait's order, also when the trait comes from another module. The specification now states that the order may differ.

## [0.62.256] - 2026-12-16

### Fixed

- A struct with type parameters now takes its type arguments from what each field value says of them, also when a value leaves a part of its own type open (#1834). These used to be the type error `SES-T0101` and now compile on both targets:
  - `Half { x: Left 1, y: True }` for `struct Half<A, B> { x: Either<A, B>, y: B }` (`requires A, received Bool`). `Left 1` fixes `A`, and `y` fixes `B`. A function value such as `f: \n: Int -> Nothing` works the same way.
  - `Two { x: Left x, y, z: x }` inside `fn f<A, B>`, where the result depended on the names of the function's type parameters (`requires A, received B`).
  - `P { a: Nothing, b: Nothing }` for `struct P<A> { a: A, b: Maybe<A> }`, with `a: Right 2` or `a: Just Nothing` as well. The struct gets `P<Maybe<A>>`, as a variant with the same payload does.
  - `Half { x: Left 1, y: Nothing }`, which failed only when `x` came first.
  - Open values that fix different parts of one type argument, as `T { p: Nothing, q: Just Nothing }` for `struct T<A> { p: A, q: A }` does (`T<Maybe<Maybe<A>>>`), in either order.
- `[]` in a field whose type the other fields leave open, as in `P { a: [], b: Nothing }`, still needs an annotation.

## [0.62.254] - 2026-12-16

### Fixed

- An instance head written with `_` or with a type alias now means the same constructor everywhere (#1835). `Functor<Either<E, _>>` and `Functor<Either<E>>` already named the same instance, but these programs did not compile:
  - Using such an instance from another module, as with `instance<S> Functor<Ei<S, _>>` for an imported `Ei`, stopped with `no Functor instance matches the inferred call arguments`.
  - An `Applicative` instance for `alias Res<A> = Ei<String, A>`, or for a head with a nested `_` such as `Lift<Either<E, _>, _>`, stopped with `required supertrait instance ... is not available` although the `Functor` instance was there.
  - A method that wrote `Lift<Either<E, _>, A>` in an instance for `Lift<Either<E>>` was reported as not matching its trait.
  - On native, `Applicative`, `Monad` and `Traversable` instances whose head ends in `_` stopped with `unproven monad supertrait` or `unproven canonical Traversable supertrait`, even when nothing used them.
  - On native, an instance whose head ends in `_` also stopped when its trait has a method with its own `where`, such as `fn describe<A> value: F<A> -> String where Show<A>`.

## [0.62.253] - 2026-12-16

### Fixed

- `seseragi format` no longer turns a valid source into one that does not compile, and settles in one pass at any width (#1829). This also applies to formatting in the editor and the Playground, whose Format button can choose a narrower width.
  - A long line no longer breaks inside a one-line block. `for x <- xs { println (...) }` used to become `{ println` with its argument on the next line, which reads as two statements and stops with `SES-P0001`. The block now breaks after `{` and before `}`, with its body one level in. A one-line record with a single field breaks the same way.
  - A record type in the type arguments of an `instance`, as in `instance Tag<Box<{}>> {`, is no longer taken for the instance body, and stays on its line.
  - The `}` that ends a one-line `instance` and the variants of a long `type` line now get, in the first pass, the indent a second pass gives them.
  - A condition no longer breaks between `if` or `&&` and a prefix `!`.
  - A source that the parser recovered from an error, such as a `match` arm with no body, is left as it is written.

## [0.62.251] - 2026-12-16

### Fixed

- In a struct with type parameters, a field whose declared type uses them now gives `Nothing`, `Right 2` or `[]` the type that the other fields decide (#1826). `Pair { first: 1, second: Nothing }` for `struct Pair<A> { first: A, second: Maybe<A> }` used to be the type error `SES-T0101` (`requires Maybe<Int>, received Maybe<A>`). With `second` written first, the error moved to `first` (`requires A, received Int`). `Right 2` in `Either<String, A>` failed the same way, and `[]` in `Array<A>` failed with `Array empty element type unknown`. They now compile on both targets, also inside a tuple or a function in that field, and in an update such as `Pair { ...pair, second: Nothing }`. A value of another type, such as `Just "x"` there, is still reported at the value.

## [0.62.250] - 2026-12-15

### Fixed

- `seseragi format` now settles in one pass when a line ends with a `//` comment, so `seseragi format --check` passes right after it (#1827). This also applies to formatting in the editor and the Playground.
  - The code on such a line is laid out as if the comment were absent. The comment used to count toward the line width, could remove the indent of a body, and was sometimes set off by two spaces.
  - Inside brackets that contain a comment, line breaks after the opening bracket and after commas stay where they were written. `struct User { id: Int,` used to end up on one line, with the next field and its comment below.
  - A `do` item after a `let` that ends with a type argument, such as `let read = json.field<Int>`, is no longer indented as a part of that `let`. This changes the output for sources without comments too.

## [0.62.249] - 2026-12-15

### Fixed

- In a struct with type parameters, a field whose declared type uses none of them now gives its value that type while the type arguments are still being inferred (#1821). `Tagged { value: True, note: Nothing }` for `struct Tagged<T> { value: T, note: Maybe<Int> }` used to be the type error `SES-T0101` (`requires Maybe<Int>, received Maybe<A>`). `Right 1` failed the same way, and `[]` failed with `Array empty element type unknown`. They now compile on both targets, in any field order, also inside a tuple or a function in that field.

## [0.62.248] - 2026-12-15

### Fixed

- A type alias in the signature of a `pub fn` in an `impl` block now means its target in every module that calls the method, on TS and native (#1818). With `pub alias Count = Int` and `impl U { pub fn twice self: U -> Count = ... }`, `let t: Int = u.twice` in another module used to stop with `SES-T0101`, and `show (u.twice)` with `no Show<Count> instance`. This also holds when the type is passed on with `pub import`. A `newtype` or `struct` in the signature stays its own type.

## [0.62.246] - 2026-12-15

### Fixed

- A derived instance now gives a builtin type that an alias opens its own dictionary, even when a type parameter of the same declaration has the builtin's name (#1812). With `alias Al = Int`, `type C<Int> deriving Show = | C (Int, Al)` used to stop native compilation with `dictionary parameter constraint mismatch`. On TS, the `Al` payload took the dictionary of the type parameter `Int`, so the program gave wrong results:
  - `show (C (True, 1))` printed `C (True, True)`, and `C ("a", 1) < C ("a", 2)` was `False`.
  - `debug (C ("a", 1))` stopped while running with `number is not iterable`.
  - In a struct deriving `JsonEncode`, a field `b: Al` was written as `"b":"2"` for the number 2, and `JsonDecode` rejected a number there.

  This covers `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `JsonEncode` and `JsonDecode` on types and structs, and an alias inside `Maybe` or a tuple.

## [0.62.244] - 2026-12-15

### Fixed

- A type that is not `pub` keeps its identity in the method signatures of a `pub trait` (#1813). An `instance` in another module that writes its own type with the same name, or an alias of it, is now the type error `SES-T0101`. It used to compile, and the program failed while running or printed a wrong value. This covers the type as a parameter, as the result, inside another type (`Maybe<Hidden>`), and through an alias that is not `pub`.
  - Instances in the trait's own module still work from another module, also when that module has a type with the same name.
  - An `instance` in another module may write the target of an alias that a method signature names, such as `Int` for `pub alias Count = Int`, without importing the alias. This used to be `SES-T0101`.

## [0.62.242] - 2026-12-15

### Fixed

- On the native target, `children.runStreaming` no longer sometimes ends with `ChildInputFailed` after `SignalChild` or `KillChild` (#1817). The child stops as soon as its exit is seen, and the input stream could still end after that. Closing stdin then failed instead of doing nothing. Closing stdin now succeeds once the child has stopped, as on the TypeScript target. Writing data after the child stopped still fails.

## [0.62.241] - 2026-12-15

### Fixed

- A type alias in the payload of a `pub type` or `pub newtype` now means its target in every module that imports the constructor, on TS and native (#1809). With `pub alias Al = Int`, `pub type K = | K Al` used to make `K 1` in another module stop with `argument 1 expected Al, received Int`.
- A type that is not `pub` keeps its identity in the constructors, struct fields, functions and `let` values that its module makes public.
  - A value of that type can be passed on to them from another module. This used to be a type error.
  - A type with the same name in the importing module is now a type error there. It used to compile for constructors, struct fields and function values, and the program failed while running.

## [0.62.239] - 2026-12-15

### Fixed

- A struct built with a type argument that nothing fixes, such as `Cell { v: Nothing, n: 1 }` for `struct Cell<A> { v: Maybe<A>, n: Int }`, now writes `unknown` for that argument in the generated TypeScript (#1811). The struct expression used to keep the declared name `A`, so `tsc --strict` failed with `TS2304`. This covers a struct bound by `let`, used directly, matched with `match`, put in an array, and one whose open part is deeper in a field (`v: Just Nothing`). Inside a function that declares the type parameter, such as `fn f<A> x: A -> Cell<A> = Cell { v: Just x, n: 1 }`, the struct keeps the type `Cell<A>`.

## [0.62.237] - 2026-12-15

### Fixed

- The callback of `effects.recover` may now `match` on the error and fail again with a value a pattern takes out, without a type annotation on the callback parameter (#1808). `effects.recover (\error -> match error {…}) (load ())` with an arm `Broken reason -> effects.fail reason` used to stop with `SES-T0101` where nothing outside the call fixed the failure type, as inside `effects.attempt` or in a `let` without an annotation.
  - Arms that fail with different types are still a type error.

## [0.62.236] - 2026-12-15

### Fixed

- A value that `<-` binds in a `do` block, and whose type is only partly known, can no longer be used as a value of another type (#1802). In `fn f u: Unit -> Effect<{}, String, Array<Int>> = do { x <- succeed Nothing; succeed x }`, the program used to compile and then stop on both targets. It is now the type error `SES-T0101`. The same holds for `Either`, `Maybe` and the other monads, and for every use of the name: arguments, annotated `let`s, tuples, records, arrays, `if`, `match`, struct fields and comparisons.
- A `do` block now types `<-` the same way in the body of an `effect fn` and in a `fn` that returns an `Effect` (#1799).
  - The statements after `q <- queue.unbounded ()` decide its element type in both forms. `queue.offer 1 q` used to fix it only in an `effect fn`. Statements inside `match`, `for`, a nested `do` and comprehensions count too.
  - The expected type of the block decides what a value such as `succeed Nothing` leaves open. `effect fn next -> Maybe<Int> fails String = do { r <- succeed Nothing; succeed r }` used to stop with `SES-E0001`.
  - A call whose type arguments only the expected type of the block would fix, such as `q <- queue.unbounded ()` followed by `succeed q`, is still a type error in both forms (spec 2.12).
  - The specification now describes these rules in 4.13.

## [0.62.235] - 2026-12-15

### Fixed

- `match` expressions over `let` bindings with unfixed type parameters (such as `let b = Just Nothing` or `let none = Nothing`) now erase unbound type parameter names to `unknown` in generated TypeScript scrutinee, result, and pattern-binding types so `tsc --strict` passes without `TS2304`, while preserving declared type parameters inside generic functions (#1804).

## [0.62.234] - 2026-12-15

### Fixed

- `effects.fail` now takes its success type from the other arguments of the call when nothing outside the call fixes it (#1784). `effects.attempt (effects.recover (\_ -> succeed 1) (effects.fail "f"))` used to stop with `SES-T0101` because the success type was already decided to be `Never`.
  - This also covers `|>`, `effects.mapError` around the failure, a call that holds a callback beside it, and `map`, `flatMap` and `>>=` with an annotated callback parameter.
  - The callback of `effects.recover` may fail again in some `match` arms, and may read a field of a struct error, as in `\error -> succeed error.code`.
  - Where the callback parameter is not annotated and nothing else decides its type, as in `map (\n -> n + 1) (effects.fail "f")`, the program is still a type error. Annotate the parameter.

## [0.62.233] - 2026-12-15

### Fixed

- A type parameter named `Int`, `Unit`, `Bool`, `String`, `Float` or `Char` now behaves as it does under any other name, on TS and native (#1790).
  - `effect fn over<Unit> x: Unit -> Unit = succeed x` used to stop with `SES-E0001`.
  - A type parameter of one declaration no longer affects `deriving`, instances or `for` in other declarations of the module. `fn over<Int> x: Int -> Int = x` used to make `struct Point deriving Show { n: Int }` stop with `SES-T0201`.
  - Builtin operations work where such a parameter is in scope. `any (\n -> n > 1) [1, 2]` beside a parameter named `Bool` used to stop with `SES-T0101`, and `if 1 == 1 then …` with `SES-RUST-0001` on native.
  - A builtin value in place of such a parameter is now always a type error. `fn f<Int> x: Int -> Int = if 1 == 1 then x else 1` used to compile.
  - Such a parameter also works in operator declarations, instances, local functions, `unfold` callbacks, type aliases and generic functions stored in a `let`. `instance<Char> Iterable<Items<Char>, Char>` and `let saved = mapped`, where `mapped` has a parameter named `Float<_>`, used to stop with `SES-T0101`.
  - A function value of another module, such as `pub let step: Int -> Int`, keeps its builtin types beside such a parameter. `fn f<Int> x: Int -> Int = step x` used to compile.

## [0.62.232] - 2026-12-15

### Fixed

- The generated TypeScript of `Just`, `Left`, `Right`, `Sum` and `Product` around another call, such as `Right (sum [n, 1])` in a function that returns `Either<A, Int>`, now passes a strict type check (#1800). TypeScript used to infer the payload type from the whole expected value and reported `TS2322`. The result of running the program does not change.

## [0.62.231] - 2026-12-15

### Fixed

- Trailing `;` terminators on `alias`, `newtype`, `struct`, `type`, `trait` method, and `foreign` member declarations (including multiple declarations separated by `;` on one line) are now accepted as valid syntax (#1803), while non-`;` stray tokens continue to report `SES-P0001`.

## [0.62.228] - 2026-12-15

### Fixed

- A branch that leaves its type open now takes it from the other branches (#1795). `match n { 0 -> Nothing; _ -> Just n }` without an annotation used to stop with `SES-T0101`. The same applies to `if`, arrays, lists, and the branches of an `effect fn`, for `[]`, `Left` and `Right`, your own generic types, and tuples and records that contain them. Branches of different types are still an error.

## [0.62.227] - 2026-12-15

### Fixed

- Malformed record types and invalid `pub` / `opaque` declaration modifiers now report `SES-P0001` instead of silently skipping extra tokens (#1796).
  - Record types (`{ a: Int, ... }`) now reject missing commas, duplicate commas, missing colons/types, and stray tokens inside field lists across type declarations, `let` bindings, `effect fn` clauses (`with`, `fails`, `where`), `foreign` members, `operator` declarations, and `where` constraints.
  - Declaration prefixes now reject stray tokens between `pub` and a declaration keyword, disallowed `pub` targets (such as `pub impl`, `pub instance`, `pub rec`), and `opaque` modifiers that are not followed by `type`, `newtype`, or `struct`.

## [0.62.224] - 2026-12-14

### Fixed

- A call whose type arguments are open, such as `q <- queue.unbounded ()`, is now the type error `SES-T0101` in an `effect fn` with a written contract too (#1791). Since 0.62.204 the contract used to fix the element type, also in a `do` inside `if`, `match`, a lambda or an annotated `let`. Write the type argument, as in `queue.unbounded<Int> ()`.
- The result of such a call no longer causes a second error where another call uses it, as in `makeQueue () |> effects.mapError show`.
- The production build of a small program is about 1 KB smaller, because `map`, `mapError`, `attempt`, `recover` and `flatMap` of `Effect` share one runtime form.

## [0.62.221] - 2026-12-14

### Fixed

- Malformed `struct`, `type`, `newtype`, and `alias` declarations now report `SES-P0001` instead of silently skipping invalid tokens (#1793).
  - `struct` fields now reject optional `?` markers, missing colons/types, missing or duplicate commas, unclosed braces, and extra tokens between field names and `:`.
  - `deriving` clauses on `struct`, `type`, and `newtype` now reject empty, parenthesized (e.g. `deriving (Show, Eq)`), or trailing-comma trait lists, and `struct`/`type`/`newtype`/`alias` headers no longer skip stray tokens before `{`, `=`, or the first `|`.

## [0.62.219] - 2026-12-14

### Fixed

- Two different failure types in one `flatMap`, `>>=` or `do` are now always the type error `SES-T0101` (#1773). Where nothing fixed the failure type, as in `effects.attempt (flatMap (\_ -> println "a") (text ()))` with `text` failing with `String`, the program used to compile. It then printed a wrong message on TS and stopped on native. Convert one of the failures with `effects.mapError`.
- A generic `effect fn` whose body is `source >>= \value -> …` now compiles on native. It used to stop with `SES-RUST-0001`.
- `forEach` on native now accepts a callback that needs fewer services, or never fails, inside an `Effect` that needs them.
- `effects.fail` beside another `Effect` in one call, as in `same (effects.fail "a") (text ())`, no longer stops with `SES-T0101` depending on the statements before it.

## [0.62.218] - 2026-12-14

### Fixed

- User-declared `struct`, ADT, and `newtype` declarations named `Ref` with `deriving` clauses now compile and run on the native Rust backend (#1788).
  - Canonical type resolution in the native backend now checks the module's checked `type_names` before falling back to `std/ref::Ref`, so local `Ref` declarations keep their module owner while inferred standard `std/ref::Ref` values without an explicit type import continue to resolve to `std/ref::Ref`.

## [0.62.217] - 2026-12-14

### Fixed

- A relative path to a file or directory inside a package now selects that package, whichever directory the command starts in (#1778). `seseragi run src/main.ssrg` at the package root used to stop with `SES-K0102` or `SES-K0001`, and `seseragi run main.ssrg` in `src/` used to treat the file as if it were outside the package.
  - This covers `run`, `build`, `test`, `benchmark`, `lint` and `doc`, on TS and native.
  - A file outside every package still runs by itself.
- `seseragi run` with the name of a file that does not exist is now always an error (#1778). Inside a package, `seseragi run ./src/missing.ssrg` used to run the package.

## [0.62.216] - 2026-12-14

### Fixed

- A type that reuses a built-in name, such as `type Maybe<A>`, `type Array<A>` or `type Int`, no longer breaks expressions that do not name it (#1781). With such a type in the module, `Just 1 >>= \x -> Just (x + 1)`, `reduce`, `map (\x -> x + 1) [1, 2]`, comprehensions and `show (arrays.get 0 [1, 2])` used to stop with `SES-T0101` or `SES-T0201`, on TS and native.
  - Literals and standard functions keep their built-in types. The name written in source, such as `Maybe<Int>` in an annotation, still means your own type, and the two types never match each other.
  - This covers every built-in type name, types imported from another module, and `map`, `flatMap`, `>>=` and `do` over `Effect` values next to your own `type Effect<R, E, A>`. The generated TypeScript passes strict type checking.
  - `deriving` on a type whose fields use your own type through an alias, such as `alias Flag = Bool` next to `struct Bool`, no longer stops with `SES-T0201`.

## [0.62.215] - 2026-12-14

### Fixed

- Type parameters named after built-in primitive types (`Int`, `Float`, `Bool`, `String`, `Char`, `Unit`) no longer cause `reduce`, array/list comprehensions, or unary `!`/`-` in other functions of the same module to fail with `SES-T0101` or `SES-T0201` (#1783).
  - Standard instance selection now canonicalizes nested `std/prelude::<Primitive>` type references, `prelude_named_type_is` recognizes canonical prelude primitive names, and `primitive_type_is` / unary operator checking accept `ExternalNamed` primitive types while preserving scoped type parameter semantics within their declaring function.

## [0.62.213] - 2026-12-14

### Fixed

- The service names after `with` in an `effect fn` are now checked, on TS and native (#1775).
  - `with Clock` no longer crashes the compiler when a public function requires it and `Clock` is not imported by name.
  - `with c.Clock`, a name in a module, is one requirement. It used to be read as `c` and `Clock`, so a caller had to provide a field `c` as well.
  - An unknown name, such as `with Consol`, is `SES-N0001` at that name, with ``Did you mean `Console`?``. It used to compile, and `main` then failed with an error that did not name the cause.
  - A type that is not a standard service, such as `Int` or a struct of your own, is `SES-E0001`. A service of your own takes a field name, as in `with primary: Database`.
  - An imported or aliased name of a standard service, such as `import { Clock as Time }` and `with Time`, requires the standard field `clock`.
  - Functions in one module that write the same service in different ways, such as `with HttpClient` and `with h.HttpClient`, can now call each other.

## [0.62.212] - 2026-12-14

### Fixed

- Built-in `List` literals (`` `[...] ``) and `Array`/`List` comprehensions now retain their built-in collection owner when a local `type List<A>` or `type Array<A>` shadows the name, on both TS and native (#1779).
  - Generic call inference, evidence preservation, and collection element expectation now treat `std/prelude::List` the same as `std/prelude::Array`, and `Array`/`List` comprehensions accept `ExternalNamed` collection expectations.
  - TypeScript lowering now uses the freshened runtime alias for `ExternalNamed("std/prelude::List")` so generated code passes strict type checking when `List` is shadowed locally, and the native backend accepts canonical `std/prelude::List` display evidence.

## [0.62.211] - 2026-12-14

### Fixed

- Modules that import each other are now reported as `SES-N0103` at the import that closes the cycle, with every module of the cycle: `` `a` -> `b` -> `a` `` (#1774). The command line used to print an internal value of the compiler, `Cycle { modules: [ModuleIdentity { … } ] }`, without a file or line.
  - `run`, `build`, `test`, `benchmark`, `lint` and `doc` show the same diagnostic, on TS and native, and for a package as for a file in it. `--diagnostic-format json` carries it too.
- `seseragi doc` now reports a type error or an import mistake in the package as `seseragi run` does, with its file and line (#1774). It used to print an internal value of the compiler. This includes `--include-private` and `--test`.

## [0.62.208] - 2026-12-14

### Fixed

- A call that takes several `Effect` values now accepts them in any order, on TS and native (#1759). An `Effect` without services or failures used to stop the call with `SES-T0101` when it came before one that has them, as in `loud () |> effects.recover (\_ -> succeed 0)` or `effects.race (succeed 2) (loud ())`.
  - The call needs the services of all its arguments, and takes the one failure type that is not `Never`. This covers `effects.recover`, `effects.ensuring`, `effects.onCancel`, `effects.race`, `apply`, the same calls on `Stream`, and generic functions of your own.
  - Two different failure types, one service name with two types, different success types, and an `Effect` inside another type such as `Array` are still errors.
- `effects.race` over two `Effect` values of different types, such as `effects.race (typed ()) (succeed 2)`, now compiles on native. It used to stop with `SES-RUST-0001`.
- The generated TypeScript of these calls passes strict type checking. The `Stream` type of `@seseragi/runtime` now accepts a `Stream` that needs fewer services where more are available, as `Effect` does.

## [0.62.207] - 2026-12-14

### Fixed

- TypeScript runtime `Effect` combinators (`map`, `mapError`, `attempt`, and `recover`) now execute inside the `interpretBinds` continuation loop instead of nested recursive `async` wrappers (#1769).
  - Deeply stacked `map`, `mapError`, `attempt`, and `recover` chains no longer overflow the call stack with `RangeError: Maximum call stack size exceeded.`, while preserving coldness, repeatability, typed failures, defects with source locations, and cancellation.
  - Pure combinators no longer consume extra microtask turns around `atSource`, synchronous Effect throws route through `awaitWithCancellation`, and native `Effect` `map`, `mapError`, and `attempt` no longer add extra checkpoint turns, so `race` with `map`, `mapError`, `attempt`, or `recover` against `succeed` chains, `fail`, and `println` matches across TS and native.

## [0.62.206] - 2026-12-14

### Fixed

- `seseragi run` and `seseragi build` now report a mistake in an `import` as a diagnostic with its file and line, on TS as on native (#1767). TS used to print an internal value of the compiler, such as `Link { … MissingExport … }`.
  - This covers a name the module does not export, a private name, and a name imported twice.
  - A missing name says which module lacks it and suggests a close one: `` `./domain` has no export `twise` `` with ``Did you mean `twice`?``. Without a close name, it points to a standard module that exports it.
  - Importing a standard module that does not exist, such as `std/nothing`, is now `SES-N0104` at the module name on both targets.
  - The Playground shows the same diagnostics.

## [0.62.204] - 2026-12-14

### Fixed

- The actions of an `effect fn` now take their types from its contract (#1758). `flatMap (\n -> succeed (n + 1)) (seven ())` inside `effect fn next -> Int fails String` used to be a type error, because the callback was typed as an action that cannot fail. The same expression in a `fn` that returns an `Effect` already compiled.
  - The same holds for `>>=`, for the actions before the last one in a `do` block, for the branches of `if` and `match`, and for an `effect fn` inside another body.
  - The contract also fixes a type that the value leaves open, as in `succeed Nothing`, `fail Nothing` or `fromEither (Left "left")`.
- `println "a" >>= f` in an `effect fn` no longer produces TypeScript that fails a strict type check. The program ran correctly before.

## [0.62.203] - 2026-12-13

### Fixed

- In the editor, renaming a name used through a namespace import, such as `shown` in `domain.shown`, now changes only the name (#1763). It used to turn `import * as domain from "./domain"` into `import display as display`.
  - A spaced `domain . shown` keeps its `domain .`, the rename box shows `shown` instead of `domain.shown`, and a rename no longer starts on `domain`.
  - Find references and highlights no longer include `*` and `domain`.
  - A file that imports the same name both through a namespace and by name now has both uses and its import line renamed.
- Renaming a trait method now also renames it inside every `instance`. Go to definition on a method name inside an `instance` leads to the trait.

## [0.62.202] - 2026-12-13

### Fixed

- `effects.race` on native now starts both sides in the same scheduler turn in input order (using `ForkAll`), and native Console writes (`println`, `print`, `error`, `errorLine`) yield a runnable checkpoint turn after writing, matching the TS runtime and spec 5.11 (#1760).
  - Racing a side that performs `println` against a side with `succeed` chains now matches TS, while same-turn ties still prefer the left side and loser finalizers still complete before returning.
  - Clarified `docs/spec/10-library-surface.md` to state that `race` starts both sides in the same scheduler turn and I/O boundaries such as `println` act as checkpoints per section 5.11.

## [0.62.201] - 2026-12-13

### Fixed

- An error about a `where` trait named through a namespace, such as `where arrays.Nope<A>`, now points at the whole name `arrays.Nope` instead of only `arrays` (#1762).
  - This covers every place that takes a `where`: `fn`, `effect fn`, `trait`, `instance`, `impl`, methods, and operators. The type arguments stay outside the range, as in a type annotation.
  - In the editor, go to definition now works on `Render` in `where domain.Render<A>`.

## [0.62.200] - 2026-12-13

### Fixed

- A `do` block of `Effect` or `Stream` no longer needs a type annotation, wherever it is written, on TS and native (#1744). `let b = do { println "a"; println "b" }` at the top level used to fail where `b` was used, or to stop when the program started.
  - The block needs the services of all its actions and fails with their failure type, by the same rules as the body of an `effect fn`. Two different failure types in one block are an error.
  - The same holds inside an array, a tuple, the body of a `fn` or a lambda with annotated parameters, and as the argument of a generic function, as in `same (do { … })`.
- A `do` block inside an `effect fn` now reports an action that is not an `Effect`, such as `Just 1` before `println "b"`, and a missing final expression. Such a program used to compile and then stop with `current is not a function`, or `Rust ABI: expected Effect` on native.
  - An action whose value the block drops may have any success type. `acquireRelease (acquire ()) release` used to be rejected in a block that ends with `succeed ()`.
- A sum that cannot have the type its context needs, such as `y + 1 == "a"` after `y <- Nothing`, is now a type error on both targets. Native used to stop with `SES-RUST-0001`.
- A use of an `instance` that has an error of its own, such as `instance Add<Box, Box, _>`, no longer adds `SES-T0201` where the result is shown.

## [0.62.199] - 2026-12-13

### Fixed

- A polymorphic `let` inside an `effect fn` `do` block, such as `let bind = flatMap` or `let bind = \f -> \x -> x >>= f`, now instantiates its type constructor independently at each use site on both TS and native (#1757).
  - Using the same local `bind` on `Effect` values with different services or `Never` failures and on `Maybe` within one function no longer leaks an earlier failure type (`SES-E0001`) or rejects a later call (`SES-T0101`).
  - Combining two different non-`Never` failure types in one call (such as `String` and `Int`) remains rejected.

## [0.62.198] - 2026-12-13

### Fixed

- A failure type or a `where` trait that nothing declares is now reported once, where it is written, on TS and native (#1749).
  - With `effect fn f n: Int -> Int fails Nope`, a `do` that runs `x <- f 1` and then `println` no longer also reports `SES-E0001` (more than one error type). The same holds for `Effect<{}, Nope, Int>` and for an alias of `Nope`. Two declared failure types in one `do` are still `SES-E0001`.
  - With `fn f<A> x: A -> String where Nope<A>`, a call `f 1` no longer reports `SES-T0201` (`no Nope instance`). This covers `impl`, trait, and instance methods, `effect fn`, and qualified names such as `arrays.Nope`.
  - When a call misses an instance of a declared trait too, as `Show<A>` next to `Nope<A>`, that `SES-T0201` is still reported.
  - The `SES-N0001` for an undefined trait now labels the name `trait name`, instead of the declaration around it.

## [0.62.197] - 2026-12-13

### Fixed

- A `let` inside a function that holds `flatMap`, `apply` or a generic lambda can now take `Effect` arguments with different services or failures on native (#1750). `let bind = flatMap` followed by `bind (\n -> succeed (n + 1)) (seven ())`, where `seven` fails with `String`, used to stop with `SES-RUST-0001` (`local callable type parameter mismatch`), although TS ran it. `Stream` arguments work the same way.
  - Only the services and a failure of `Never` widen (spec 5.5, 5.6). Two different failures, such as `String` and `Int`, are still an error.

## [0.62.194] - 2026-12-13

### Fixed

- Standard `Never` bottom-type coercion (spec 2.2, 2.8, 3.3) now works in function returns, `let` annotations, call arguments, `if` branches, `match` arms, array/list literals, struct/record/tuple literals, and `??` fallbacks on both TS and native (#1751).
  - Unwrapping `Either<Never, Int>` with `Left x -> x` and combining a `Never` branch with another type in `if` or `match` now type-check cleanly.
  - Local `type Never` declarations, reverse coercion (`Int` to `Never`), invariant type arguments (`Array<Never>` to `Array<Int>`), and function parameter positions (`Never -> Int` to `Int -> Int`) remain rejected.

## [0.62.192] - 2026-12-13

### Fixed

- A generic call whose type arguments nothing fixes, as in `let p = pair 1` or `let k = map f`, is now the only error for that value, on TS and native (#1747).
  - `b <- k (succeed 5)` used to report only `This position requires an Effect value` at the use. It now reports `Generic callable value type could not be inferred` at the `let`, which is what to fix.
  - `show (p "a")` no longer adds `SES-T0201` (`no Show<A> instance matches the inferred call arguments`), whether the `let` is in the same block or at the top level. The same holds after a call such as `let m = none ()`, whose `SES-T0101` is `Generic call type arguments could not be inferred`.
  - A `<-` on a value that is not an Effect no longer hides the call errors of the other lines in the same `effect fn`. A line that uses the name it binds still adds nothing.
  - Errors that do not come from such a value are still reported. To fix the value, annotate it, as in `let p: String -> (Int, String) = pair 1`.

## [0.62.191] - 2026-12-13

### Fixed

- A `let` inside a function that holds a trait method or a generic lambda can now be used at `Effect` on native (#1738). `let ap = map` followed by `ap (\n -> n + 1) (succeed 4)` used to stop with `SES-RUST-0001` (`unproven local constructor identity or kind`), although TS ran it. `flatMap`, `apply` and `let ap = \f -> \x -> f <$> x` had the same problem.
  - The same holds for `Stream`, `Validation`, `NonEmptyList`, `MaybeT`, `EitherT`, `ReaderT`, `StateT` and `WriterT`.

## [0.62.189] - 2026-12-13

### Fixed

- Qualified `Trait.method` (spec 4.5) and `Type.method` (spec 1.5, 4.8) calls now resolve and type-check on both TS and native (#1745).
  - Standard traits (`Eq.eq`, `Ord.compare`, `Show.show`, `Functor.map`, `Applicative.pure`, `Monad.flatMap`, `Semigroup.append`, `Monoid.empty`), local traits (including disambiguating traits that share a method name), and imported or namespace-qualified traits (`Render.render`, `domain.Render.render`) work as calls and function values.
  - Inherent `impl` methods on structs, ADTs, and newtypes (`Foo.get f`, `Pair.swap p`, `domain.Counter.value c`) work as calls and function values, while private imported methods remain rejected.
  - Missing method names on a known trait or type (`Eq.nope`, `Foo.nope`) report that the trait or type has no such method instead of reporting the trait or type as undefined.

## [0.62.188] - 2026-12-13

### Fixed

- A `do` block whose `Monad` nothing fixes is now an error wherever it is written, on TS and native (#1739). Inside a top-level `let`, `let r = do { let z = 1; pure z }` used to compile, and the program then stopped with `_ is not defined`, or `SES-RUST-0001` on native. It now reports `SES-T0101` at `pure z`, as the body of a `fn` already did.
  - An error inside such a block is reported too. With `fn f n: Int -> Int = n`, `let z = f "x"` in the block points at `"x"`; the body of a `fn` used to report only the missing `Monad`.
  - A top-level `let` now also reports the other errors of its `do` block, which it used to accept: an action of another monad, such as `u <- Right 1` in a `Maybe<Int>` block, and a bind pattern that can fail, such as `Just u <- m`. `u <- Right 1` is also reported in a `Maybe` block passed as an argument in an `effect fn`.
  - To fix a missing `Monad`, annotate the `let`, as in `let r: Maybe<Int> = do { … }`, or end the block with a value that names the monad, such as `Just z`.

## [0.62.187] - 2026-12-13

### Fixed

- An `operator` or `instance` whose head or signature has an error is now reported once, on TS and native (#1740).
  - After `operator + self -> other: Box -> Nope = self` in `impl Box`, a use such as `Box { v: 1 } + Box { v: 2 }` no longer adds `SES-T0201` (`no Add instance matches the inferred call arguments`). Only the `SES-N0001` at `Nope` remains. The same holds for an `instance Add<Box, Box, Nope>`, and a later `show a` of the result adds nothing either.
  - A `_` written directly in an instance head, as in `instance Add<Box, Box, _>`, is now `SES-T0606` (`` `_` cannot stand for a value type ``), as anywhere else a value type belongs. `SES-T0101` about the instance head and about the method signature no longer follows it.
  - A use whose operand types have no instance at all, such as `1 + "x"`, still reports `SES-T0201`.

## [0.62.186] - 2026-12-13

### Fixed

- A type written after `:` in an expression, as in `(Nothing: Maybe<Int>)`, gets a single error again, with the help to write the type on a `let`. Since 0.62.181 it also said that `Maybe` is not defined (`SES-N0001`).

## [0.62.185] - 2026-12-13

### Fixed

- A name whose type nothing fixes, such as `y` after `y <- Nothing`, can now be used in a calculation, a `match` and a destructuring `let` on native too (#1732). `y + 1 > 2`, `match y { 1 -> p, _ -> q }` and `let (p, q) = (1, y)` used to stop with `SES-RUST-0001`.
  - An operand whose type is open takes it from the other operand or from the expected type. An `instance Add<Meters, Int, Meters>` of your own no longer decides that the `y` of `y + 1` is `Meters`.
  - Showing such a name in a template, as in `` `${y}` ``, is now `SES-T0201`, the same as `show y`. It used to stop with `SES-I0001` or `SES-RUST-0001`.
- Conditions that nest comparisons no longer double the checking time with each level.

## [0.62.184] - 2026-12-13

### Fixed

- The fields of `http.Response` can now be read, as the specification says, on TS and native (#1666). `response.body` and `response.head.status` used to fail with `SES-T0101` (`field access requires a record, received Response`).
  - `head` holds the `version`, `status` and `headers`, `body` holds the `Bytes`, and `trailers` holds the headers that follow a chunked body.
  - `responseStatus`, `responseHeaders` and `responseBody` keep working.

## [0.62.183] - 2026-12-13

### Fixed

- A `let` function that leaves its type constructor open can now be called, on TS and native (#1729). `let choose = \f -> \c -> \x -> if c then map f x else x` used to stop `choose (\n -> n + 1) True (Just 1)` with `SES-T0101` (`expected A<Int>, received Maybe<Int>`); it now gives `Just 2`.
  - The call takes the type constructor from its argument: `Maybe`, a list, or `Either<Int>`.
  - The same holds when the function uses `flatMap` instead of `map`, as in `choose (\n -> Just (n + 1)) True (Just 1)`.

## [0.62.182] - 2026-12-12

### Fixed

- The runtime diagnostic JSON (`seseragi run --diagnostic-format json`) now names the function a failure happened in (#1666). The `function` of a Seseragi frame was always `<expression>`; after `fn boom n: Int -> Int = 1 / n`, a division by zero now reports `boom`.
  - The name is the one the source gives to the innermost function: a local function, a lambda bound by `let`, a method, an operator such as `+`, or a top-level `let`. A lambda without a name reports the function around it.
  - The frames of a foreign Task use the same names. A method or a function named after a JavaScript reserved word no longer shows the generated name, such as `__ssrg$source$default`.
  - `function` is `null` when the source has no name for the frame, as the specification says. Placeholders such as `<module>` and `<foreign>` are no longer used.

## [0.62.181] - 2026-12-12

### Fixed

- One mistake in an `effect fn`, a `do` block, a trait method or an `impl` operator is now reported once, where it has to be fixed, on TS and native (#1730).
  - `x <- nope` with an undefined `nope` reports `SES-N0001`. It used to report only `This position requires an Effect value`. The same holds for `nope` as a `do` statement or as the body of an `effect fn`.
  - An error in the body of an `effect fn` no longer adds an error where its result is bound, or one about a success, failure or environment type that the source never wrote, such as `body succeeds with A`.
  - A `_` or a type with the wrong number of arguments in a trait method or an `operator` is reported once, without a signature, instance head or missing instance error beside it.
  - `x <- 1`, a body that does not have the declared type, and a method that differs from its trait elsewhere are still reported.
- An `operator` in an `impl` whose header does not parse is now a syntax error (`SES-P0001`). It used to be dropped without a message. `operator + self: Box -> other: Box -> Box` points at `self: Box`: the impl target gives `self` its type, so write `self` alone.

## [0.62.180] - 2026-12-12

### Fixed

- A name whose type nothing fixes, such as `y` after `y <- Nothing`, can now be compared, on TS and native (#1723). `pure (1 > y)` in such a `do` used to stop with the internal error `SES-I0001`, or `SES-RUST-0001` on native; it now gives `Nothing`.
  - `y` takes its type from the other operand. This covers `<`, `<=`, `>`, `>=`, `==` and `!=`, and a value that holds the name, as in `(y, 1) > ("a", 1)` and `Just y == Just 1`.
  - A comparison that leaves the type open is `SES-T0201`. This includes `y == y` and `y == Nothing`, which TS used to accept; `Nothing == Nothing` was already an error.
- `let z = y` for such a `y` now keeps `z` on native. Using it used to stop with `unsupported reference z`.

## [0.62.179] - 2026-12-12

### Fixed

- A type error is no longer reported again at each use of the value it affects, on TS and native (#1720). After `fn f x: Int -> Maybe = Just x` and `let a = f 1`, `show a` used to add `SES-T0201` (`no Show<A> instance`) to the `SES-T0601` at `Maybe`, although no `A` is written in the source. Now only the `SES-T0601` is reported.
  - This covers an unknown name, a type with the wrong number of arguments and a `_` in a value type. It follows the value through a `let`, a function result, a method result, a field, a destructuring pattern and a lambda parameter.
  - `map (\_: _ -> Score 0) (effects.fail "expected")` no longer adds `Generic call type arguments could not be inferred`, and a later lambda in a `|>` chain no longer adds `argument 2 expected B, received Int`.
  - A type that a namespace does not export, such as `arrays.Nope`, no longer adds a type mismatch (`SES-T0101`) for the value given to it.
  - An error about a known type, such as a struct without `Show`, and an error that does not depend on another one are still reported.

## [0.62.178] - 2026-12-12

### Fixed

- A lambda that annotates its parameter can now follow a value whose type is only partly known (#1722). `Left "x" >>= \n: Int -> Right (n + 1)` used to fail with `SES-T0101`, naming a type `A` that the source never wrote; it now gives `Left x`, on TS and native.
  - This covers `>>=`, `flatMap`, `map` and `<$>`, values chosen by `if`, `match` or a block, and empty arrays and lists such as `[] >>= \n: Int -> [n + 1]`.
  - An annotation that disagrees with a type the value fixes, as in `Right 1 >>= \n: String -> Right n`, is still `SES-T0101`.
- An argument type error inside an operand of `>>=` or `<$>` now reports the argument's own position. It could report "argument 2" for the first argument of a nested call.

## [0.62.177] - 2026-12-12

### Fixed

- A value whose type stays open, such as `w` after `let w = Nothing` or `Nothing` itself, now takes its type where it is used, on TS and native (#1721). It used to work only as a function argument.
  - As a `match` scrutinee, the arms fix it: `match w { Nothing -> 0; Just v -> v }` with an `Int` result used to fail with `SES-T0101` (`expected Int`, `actual A`) and now gives `0`. This also covers a top-level `let` and a name a tuple pattern binds, as in `let (w, _) = (Nothing, 1)`.
  - Beside `==` or another standard operator, the other side fixes it: `w == Just 1` and `Nothing == Just 1` used to fail with `expected Maybe<A>, received Maybe<Int>` and now give `False`.
  - As the argument a lambda's parameter type comes from, the result the call must have fixes it: `orZero (map (\v -> v) w)` with `orZero: Maybe<Int> -> Int` used to fail with `Lambda parameter type unresolved` and now gives `0`.
  - A use that leaves the type open is still an error. `w == Nothing` now reports the missing `Eq` instance (`SES-T0201`), as `Nothing == Nothing` does, instead of `expected Maybe<A>, received Maybe<A>`. `Just v -> v + 1` and `map (\v -> v + 1) w` stay errors too: an `Int` result of `v + 1` does not choose the type of `v`.
- A type error about a name a tuple pattern binds, such as `w` after `let (w, _) = (Nothing, 1)`, now writes its open type with a letter (`Maybe<A>`) instead of the checker's internal name (`Maybe<Let36T0>`).

## [0.62.176] - 2026-12-12

### Fixed

- A lambda after a `map` call now takes its parameter type from the mapped value (#1714). `reduce 0 (+) (arrays.filter (\x -> x > 2) (map (\x -> x + 1) input))` and the same chain written with `|>` used to fail because the outer lambda was checked before the inner `map` call fixed its element type.
- `map`, `<$>` and other functor operations over an `Effect` whose failure is still open, such as `map (\_: Unit -> Score 0) (effects.fail "expected")` in a function that returns `Effect<{}, String, Score>`, now keep the failure type from the expected type (#1714). They used to fill it with the success type and report a mismatch.
- A Stream opened with `mapError` and cancelled while its source was still opening now releases what the source opens late, such as an HTTP response that arrives after the request was cancelled. It used to leave that response undisposed.

### Changed

- Production bundles are smaller. A program that uses streams but no Signals no longer carries the Signal runtime, and a program whose failure is shown with a standard `Show` keeps only that dictionary instead of every one in `std/show`. The `collections` sample's minified bundle shrinks from about 52 KB to about 25 KB.

## [0.62.175] - 2026-12-12

### Fixed

- A `let` binding of a constructor value such as `Left "x"` now keeps the missing side of `Either` open for each use (#1712). The payload still fixes the left side to `String`. This also works when destructuring a tuple or reading a record field.

## [0.62.174] - 2026-12-12

### Fixed

- A bind in a monad `do` from a value whose payload nothing fixes now keeps every name a tuple or record pattern binds, on TS and native (#1715). `(a, b) <- Nothing` followed by `pure (a + b)` used to stop on native with `Rust backend: unsupported reference a`, and `(a, b) <- Left "x"` followed by `Right (a + b)` with `unproven concurrent argument/result kinds`; they now print `Nothing` and `Left x`, as on TS. Nested patterns such as `{ x, y: (p, _) } <- Nothing` work the same way.
  - The TS output now binds these names too. It used to name values that nothing bound, which worked only because such a value short-circuits the `do`.
- `value >>= \n -> body` now gives the same result as `do { n <- value; body }` when nothing fixes the payload of `value` (#1715). `Nothing >>= \n -> Just (n + 1)` used to fail on TS and native with `SES-T0101` (Lambda parameter type unresolved), and `Left "x" >>= \n -> Right (n + 1)` with a missing `Add` instance; they now print `Nothing` and `Left x`.
  - A bind whose payload is fixed, such as `(a, b) <- Just (1, 2)` or `Just 4 >>= \n -> Just (n + 1)`, is unchanged.

## [0.62.173] - 2026-12-12

### Fixed

- A `_` written where a value type belongs is now a compile error at the `_`, `SES-T0606`, on TS and native (#1706). Spec 2.10 allows `_` only to declare a type constructor parameter (`M<_>`) or to partly apply a type constructor (`Either<String, _>`, a struct literal's explicit type argument).
  - This covers `let` annotations, function parameters and results, struct fields, record fields, tuple elements, function types, aliases, ADT payloads, newtypes and lambda parameters, as in `let n: _ = 1`, `fn make -> _ = 1` or `struct Box { value: _ }`.
  - `let r: { a: Int, b: _ } = { a: "x", b: 1 }` used to compile and run, so `r.a` held a `String` although the annotation said `Int`. It now stops at the `_`.
  - The error is the only one for that `_`: a value given for it does not also report `SES-T0101`. The rest of the type is still checked, so `fn first t: (Int, _)` called as `first ("x", 1)` also reports `SES-T0101` for the `Int` part.

## [0.62.172] - 2026-12-12

### Fixed

- A `let` of a record keeps a type nothing fixes, as `let none = Nothing` does, on TS and native (#1697).
  - After `let row = { first: Nothing, second: 2 }`, `orZero row.first` with `orZero: Maybe<Int> -> Int` used to fail with `expected Maybe<Int>, received Maybe<A>`. A field read now fixes the record's open types from the type expected where it is used, so `row.first` can also be passed to a `Maybe<String>` parameter. Nested reads (`row.inner.first`), spreads (`{ ...row, third: 3 }`), `let first = row.first` and top-level records work the same way.
  - `let { first, second } = { first: Nothing, second: 2 }` gives each name the open type of its own field, as a tuple pattern does.
  - In the TypeScript output, a use of such a value writes the open types that the use does not fix, such as the type of a field it does not read, as `unknown`, so the output passes the strict type check.

## [0.62.171] - 2026-12-12

### Fixed

- A bind in a monad `do` from a value whose payload nothing fixes, such as `n <- Nothing`, `n <- Left "x"`, `x <- []` or `n <- maybeT.fromMaybe Nothing`, now compiles on native when a later statement uses the bound name (#1705). `pure (n + 1)` after `n <- Nothing` used to stop with `Rust backend: unsupported reference n`, and `Right (n + 1)` after `n <- Left "x"` with `unproven concurrent argument/result kinds`; they now print `Nothing` and `Left x`, as on TS.
  - The TS output now binds the name too. It used to name a value that nothing bound, which worked only because such a value short-circuits the `do`.
  - A bind whose payload is fixed, such as `n <- Just 2`, and `_ <- Nothing` are unchanged.

## [0.62.170] - 2026-12-12

### Fixed

- A top-level destructuring `let` now keeps a type nothing fixes, as a local one does, on TS and native (#1699).
  - `let (p, n) = (Nothing, 3)` at the top level used to give `p` the type `Maybe<Let88T0>`, so `orZero p` with `orZero: Maybe<Int> -> Int` failed with `expected Maybe<Int>, received Maybe<Let88T0>`. Each name a tuple pattern binds now keeps the open type of its own part, so `p` can also be passed to a `Maybe<String>` parameter. Nested patterns such as `let ((p, _), q) = ((Nothing, 2), Nothing)` and parts that are functions, such as `let (f, _) = (keep Nothing, 0)`, work the same way, and the TypeScript output passes the strict type check.
  - A top-level `let` of one name, such as `let topNone = Nothing`, behaves as before.

## [0.62.169] - 2026-12-12

### Fixed

- A type with the wrong number or kind of type arguments now reports only `SES-T0601` or `SES-T0604` wherever it is written, on TS and native (#1700). A value checked against it no longer adds `SES-T0101`, however many places use it.
  - This covers function parameters and results, `let` annotations, record fields, ADT constructor payloads and newtypes, as in `fn count xs: Array -> Int` called as `count [1]`, `fn make -> Array = [1]`, `let xs: Array = [1]` or `type Shape = | Box Array` built as `Box [1]`. #1684 did the same for struct fields and inherent `impl` targets.
  - Only the part with the wrong arguments is left unchecked. `fn pick t: (Int, Array)` called as `pick ("x", [1])` still reports `SES-T0101` for the `Int` part, and a type with every type argument, as in `Array<String>` given `[1]`, still reports a value of another type.

## [0.62.168] - 2026-12-12

### Fixed

- A `let` in a monad `do` (such as a `Maybe` or `Either` `do`) whose value keeps a type nothing fixes now compiles on native, as it already did on TS (#1698). `let none = Nothing` followed by `Just (orZero none)` used to stop with `Rust backend: local callable needs source parameters`; it now prints `Just 0`. A destructuring `let (p, n) = (Nothing, 4)` and a `let f = keep Nothing` that returns a function work the same way. A lambda `let` is still compiled as a local function.

## [0.62.167] - 2026-12-12

### Fixed

- A destructuring `let` and a `let` of a call that returns a function now keep a type nothing fixes, as `let none = Nothing` does, on TS and native (#1693).
  - `let (p, _) = (Nothing, 1)` used to give `p` the type `Maybe<A>` with the `A` of `Nothing`, so `orZero p` with `orZero: Maybe<Int> -> Int` failed with `expected Maybe<Int>, received Maybe<A>`. Each name a tuple pattern binds now keeps the open type of its own part, so `p` can also be passed to a `Maybe<String>` parameter. `let (p, _) = (wrap Nothing, 1)` and `let (p, n) = pair` for such a `pair` work the same way.
  - `let f = keep none`, where `keep<A>: Maybe<A> -> Int -> Maybe<A>`, used to fail the same way at `orZero (f 1)`. The TypeScript output introduces the open type around the call, so it passes the strict type check.
  - A call that leaves its own type argument open is still an ambiguous call (`SES-T0101`), as in `let g = pick 1` for `pick<A>: Int -> A -> A`.

## [0.62.166] - 2026-12-11

### Fixed

- An inherent `impl` whose target leaves out type arguments, as in `impl Box` for `struct Box<A>`, now fails with `SES-T0601` at the target, on TS and native (#1684). It used to compile, or failed later at a method's `self` with `SES-T0503`. `impl<A> Box<A>` and an instance head such as `instance Functor<Box>` are accepted as before.
- A struct field whose type has the wrong number of type arguments, as in `struct Box { items: Array }` or `Array<Maybe>`, now reports only `SES-T0601` or `SES-T0604` (#1684). A value given to that field, as in `Box { items: [1] }`, no longer adds `SES-T0101`, and the rest of the field type still checks the value and infers the struct's type arguments. The same holds for a method `self` checked against such an impl target, which no longer adds `SES-T0503`. A field with every type argument still reports a value of another type.

## [0.62.165] - 2026-12-11

### Fixed

- A local `let` whose value keeps a type nothing fixes can be used where a fixed type is expected, on TS and native (#1689).
  - `let w = wrap Nothing`, where `wrap<A>: Maybe<A> -> Maybe<A>`, used to have the type `Maybe<A>` with the `A` of `wrap`, so `orZero w` with `orZero: Maybe<Int> -> Int` failed with `expected Maybe<Int>, received Maybe<A>`. The binding now keeps the type open as `let w = Nothing` does, and each use fixes it, so `w` can also be passed to a `Maybe<String>` parameter.
  - In a module that declares its own type named `A`, `let none = Nothing` followed by `orZero none` used to fail with `expected Maybe<Int>, received Maybe<Int>`, because the open type of `Nothing` was read as that `A`.
  - A call that leaves its own type argument open is still an ambiguous call (`SES-T0101`), as in `let failed = effects.fail "no"`.

## [0.62.164] - 2026-12-11

### Fixed

- The TypeScript output of a call that leaves a type parameter unfixed now passes the strict type check (#1678). `_ <- maybeT.fromMaybe Nothing`, `_ <- eitherT.fromEither (Left "stop")`, `_ <- readerT.lift Nothing` and `_ <- wrap Nothing` for a generic `wrap` used to write the parameter's name into the call's type arguments and `as` annotations, so `tsc --strict` reported `TS2304: Cannot find name 'A'`. Such a name is now written as `unknown`. A type parameter in scope or a type of the module with the same name keeps its meaning. The programs already ran correctly on TS and native.

## [0.62.162] - 2026-12-11

### Fixed

- A std struct built through a namespace (`fs.FileMetadata { ... }`, `regex.RegexSpan { ... }`) now gets the same runtime type name in the generated TypeScript as an annotation of that type, so the output passes strict `tsc` instead of failing with `TS2304: Cannot find name 'fs$member$FileMetadata'` (#1626). The struct literal carries the imported type's identity, as the annotation does.

## [0.62.161] - 2026-12-11

### Fixed

- TypeScript release builds can omit the Iterator runtime when a program only uses the built-in collection dictionaries (#1654). The collection fast paths and custom dictionary overrides still work.

## [0.62.160] - 2026-12-11

### Changed

- The `target` prop of `std/web/html::a` is now a `LinkTarget` instead of a `String` (#1661). Pass `html.SameContext` to open the link in the current page or `html.NewContext` to open it in a new browsing context. Replace `target: "_blank"` with `target: html.NewContext`. `LinkTarget` has `Eq` and `Show`.
- A `NewContext` link renders `target="_blank"` and adds `noopener` to `rel` when `rel` does not already contain it, on both the TypeScript runtime and the native backend.
- Section 13.5 of the specification now describes `html.style` as it works: it takes a record of `String` fields, writes camelCase field names as kebab-case CSS properties, and turns an optional `variables` record into `--` custom properties.

## [0.62.159] - 2026-12-11

### Fixed

- The type inference gaps left after #1676 now follow the spec (#1666).
  - A `do` block in an argument position whose expected type the call has not fixed yet takes its monad from its first action (spec 4.13). `st.run 5 (do { step (); step () })` used to fail with `argument 1 expected M<(A, Int)>, received M<(A, Int)>`, and the value bound from `wt.listen (do { wt.tell ["b"]; pure 1 })` had no type, so `v + 1` failed with `no Add instance`.
  - The last statement of a transformer `do` block may be an `if`, as in `if x > 1 then et.fromEither (Left "too big") else pure (x * 10)` inside `EitherT<String, Effect<R, E, _>, Int>`. It used to fail with `Do monad constructor mismatch`. On the native target, `et.fromEither` with a base written as `Effect<R, E, _>` used to fail with `EitherT base Monad mismatch`, even outside a `do` block.
  - A later argument fixes the lambda of an applicative chain (spec 2.12): `(\x y -> x + y) <$> Just 2 <*> Just 3`, `Just (\x y -> x + y) <*> Just 2 <*> Just 3` and `succeed (\a b -> a + b) <*> succeed 2 <*> succeed 3` need no parameter annotations.
  - `pure` in the callback of `forEach` or `forEachUntil`, as in `forEach (\n -> do { println (show n); pure () }) xs`, is the Effect that succeeds with its value. It used to fail with `no Applicative instance`.
  - `provide` accepts a record with more services than the Effect needs (spec 5.5) also when the Effect is a call written in place whose lambda states the record it needs, as in `provide { console: "fake", other: 1 } (service (\env: { console: String } -> env.console))`. The wider record used to reach the lambda's parameter and fail.
  - `succeed` and `fail` imported from `std/effect` have the spec 9.8 types `succeed<R, E, A>: A -> Effect<R, E, A>` and `fail<R, E, A>: E -> Effect<R, E, A>`, as the Prelude ones do. `fn boom<E> e: E -> Effect<{}, E, Int> = fail e` used to fail with `body produces Effect<{}, E, Never>`. As with the Prelude `fail`, a binding that nothing gives a success type, such as `let failed = effects.fail "no"`, is now an ambiguous call (`SES-T0101`, spec 2.12). Give the type, as in `let failed: Effect<{}, String, Never> = effects.fail "no"`.

## [0.62.158] - 2026-12-11

### Fixed

- A type mismatch that shows two different types with the same name now writes each with its full name, so they can be told apart (#1683). A module that declares or imports its own `Never` used to get `expected Never, actual Never`; it now gets, for example, `expected single-file/main::Never, actual std/prelude::Never`. The same applies to `Unit`, `Bool` and other names a module can reuse. A module whose names each mean one type sees no change.
- In such a module, a function whose declared failure is its own `Never` no longer reports that failure as differing from the body's (#1683). Only the type that really differs is listed in `diff`.

## [0.62.157] - 2026-12-11

### Added

- `Path` and `Instant` now have `Eq`, as spec 10.10 and 10.14 state, on TS and native (#1627). Two paths are equal when their text is the same: `==` does not normalize them or ask the file system, so `a/./b` and `a/b` differ. Two instants are equal when they are the same point in time, whatever offset they were written with.
- `FileSystemError`, `FileMetadata`, `DirectoryEntry`, `FileTextError`, `Executable` and `ChildProcessError` now have `Eq`, as their `deriving` in spec 10.14 says. Comparing them used to report `SES-T0201`.

## [0.62.155] - 2026-12-11

### Changed

- The official VS Code extension now requires VS Code 1.91 or later (#1474). It uses `vscode-languageclient` 12, whose `minimatch` 11 has the fixes for GHSA-g3hv-75wg-m249 and GHSA-c859-jr93-m5j4. `bun audit` in `extensions/seseragi` reports no vulnerabilities.
- The "Seseragi Language Server" output channel is now a log channel, as `vscode-languageclient` 12 expects. Its lines carry a time and a level, and the level follows the log level set in VS Code.

## [0.62.154] - 2026-12-11

### Fixed

- The TypeScript output of an `Either` `do` block now passes the strict type check when its `Left` and `Right` values have different types (#1678). This includes `_ <- Left "stop"` followed by `Right 1`, and `x <- Right 5` followed by `_ <- Left "late"`. The runtime's `flatMap` for `Either` used to take the `Left` type from a `Right` value, so `tsc --strict` reported `Argument of type 'Left<string>' is not assignable to parameter of type 'Either<number, unknown>'`. The program already ran correctly.

## [0.62.153] - 2026-12-11

### Added

- `std/websocket` now exports the constructors of `WebSocketError`, as spec 10.15 describes, on TS and native (#1660): `InvalidWebSocketUrl`, `WebSocketConnectionFailed`, `WebSocketProtocolMismatch`, `WebSocketSendFailed`, `WebSocketBufferOverflow` and `WebSocketClosed`. Each holds the message as a `String`. A program can `match` on a WebSocket failure to tell the cases apart, and can build one itself. `websocket.errorMessage` still returns the message.

### Changed

- In the TS runtime, a `WebSocketError` value now has the `{ tag, value }` shape of other standard data types. Its message is in `value` instead of `message`.

## [0.62.152] - 2026-12-11

### Fixed

- A module that declares or imports its own type named `Never` can now bind an Effect that cannot fail, on TS and native (#1670). Before, the `Never` failure of a std operation such as `effects.succeed 1`, of an `effect fn` without `fails`, and of an open failure `E` that a generic call defaults to `Never` was read as the module's own `Never` type. Binding such an Effect next to `println` then stopped with `SES-E0001` "Effect compact failure conflict" (`operation can fail with Never`). The module's own `Never` stays an ordinary failure type.

## [0.62.151] - 2026-12-11

### Fixed

- A `do` statement whose value nothing uses, and whose type nothing fixes, now compiles for native (#1678). This covers `_ <- Nothing`, `x <- Nothing` with `x` unused, an expression statement `Nothing`, `_ <- []`, `_ <- Left "stop"`, and the same inside a transformer, as in `_ <- maybeT.fromMaybe Nothing`. Native used to stop with `SES-RUST-0001` (`unproven ... kinds` or `unproven local callable type`). Both targets now short-circuit the same way.
- In the TypeScript output, the parameter that receives such a bound value no longer has the constructor's own type parameter as its type, such as the `A` of `Maybe<A>`, which names no type there. It has `unknown`, as the element of `[]` does.
- A local `let` whose value is generic but not a function, as in `let none = Nothing` inside a block, now runs on TS (#1678). The generated TypeScript wrote a type parameter in front of a non-function type and failed to parse (`Seseragi Defect: undefined`). Native already ran it.

## [0.62.150] - 2026-12-11

### Added

- `std/stream` now converts between Signals and Streams, as spec 10.12 describes, on TS and native (#1660). These names used to fail with `SES-N0104` (Module export unresolved).
  - `SignalStart` chooses where the stream starts: `EmitCurrent` starts with the current value, `ChangesOnly` with the next change. It has `Eq` and `Show`.
  - `fromSignalBuffered start capacity signal` keeps every value. When the buffer is full, the transaction that changed the Signal waits until the consumer pulls.
  - `fromSignalDropping start strategy capacity signal` drops the oldest waiting value or the new one when the buffer is full, as `bufferDropping` does.
  - `fromSignalLatest start signal` keeps only the newest value that the consumer has not pulled yet.
  - `runIntoSignal target stream` sets each value on the `MutableSignal` in a transaction of its own and returns when the stream ends. If the stream fails, the target keeps the last value set.
  - Each stream subscribes when it opens and unsubscribes when it closes. A `MutableSignal` can be passed where a `Signal` is expected.
  - When a terminal such as `runForEach` or `runCollect` fails or is cancelled, it closes the stream before waiting for the Fibers it started, so a transaction waiting for a full buffer ends too.
- `std/effect` now exports `forEach`, the same function as the prelude's, as spec 10.11 lists.

### Fixed

- A Signal subscription made while a transaction is still notifying other observers no longer receives that transaction's change later, on TS and native. The value it started from already includes the change, so the observer used to see it twice.

## [0.62.149] - 2026-12-10

### Added

- The constructors of the Prelude's `StdinError` need no import, as spec 9.1 requires (#1666): `StdinUnavailable`, `StdinReadFailure`, `ConcurrentStdinRead`, `InvalidStdinUtf8`, `StdinLineTooLong` and `StdinPositionOverflow`. They are the same constructors that `std/stdin` exports, so values built either way compare equal. A local declaration or an explicit import of the same name still takes precedence.

### Fixed

- A `match` on a value of type `StdinError` now accepts its constructors (#1666). Before, every arm failed with `SES-T0101` (`constructor ... does not belong to the matched type`), even when the constructors were imported from `std/stdin` or written as `stdin.StdinUnavailable`. A `match` that leaves out a constructor now reports the missing one with `SES-T0301`.

## [0.62.148] - 2026-12-10

### Fixed

- Four type inference gaps found while trying the partly covered rows of `examples/spec/COVERAGE.md` now follow the spec (#1666).
  - `succeed` and `fail` work in an ordinary `fn` body and in any other expression position, with the spec 9.8 types `succeed<R, E, A>: A -> Effect<R, E, A>` and `fail<R, E, A>: E -> Effect<R, E, A>`. The expected type fixes the other type arguments. `fn one -> Task<Int> = succeed 1` used to fail with `Expression invalid`. A branch such as `if n < 0 then fail "negative" else succeed ()` takes the type the other branch fixes.
  - A `do` block without an expected type takes its monad from its first bind, or from its final expression, as spec 4.13 says. `let mx = do { a <- Just 1; pure (a + 1) }` used to fail with `Do result type not monadic`. Inside an effect function, the same block and one annotated as `Maybe<Int>` now run in `Maybe` instead of being read as an Effect.
  - The function given to `mapError` receives the failure type of its Effect, so `readLine () |> mapError (\e -> StdinFailed e)` no longer needs an annotation on `e`.
  - An Effect widens to a requirement that adds services to a generic one, as in `Effect<R & { clock: Clock }, E, A>` (spec 5.5). `flatMap (\t -> eff) (now ())` in a function with that result type used to fail with an argument type mismatch.

## [0.62.147] - 2026-12-10

### Added

- The Prelude now has the names that spec 9.1 lists but were missing (#1666). Each needs no import, and a local binding or an explicit import of the same name still takes precedence.
  - `identity`, `const`, `compose` and `flip`: `compose f g x` is `f (g x)`, and `flip f b a` is `f a b`. They work fully applied, partially applied (`const 0`, `flip sub 1`), with extra arguments (`identity add 2 3`) and as function values (`map identity xs`), on TS and native.
  - `todo : forall A. String -> A` fits any expected type, so the rest of the module still type-checks, and every reference to it stops the build with `SES-T0001`.
  - The types `Random`, `Entropy`, `Signal` and `MutableSignal` can be written without importing `std/random`, `std/entropy` or `std/signal`.
- `Byte` and `Bytes` now have the `Eq`, `Ord` and `Hash` instances of spec 10.8, on TS and native (#1666). `==`, `<`, `compare`, `Set` and `Map` keys and `where Ord<A>` constraints accept them; they used to fail with `SES-T0201`. Equality and order follow the content, with unsigned bytes compared from the first byte, so a shorter prefix comes first. `hash` of a `Byte` is its value, and `hash` of a `Bytes` is the same 32-bit FNV-1a value on both targets.

## [0.62.146] - 2026-12-10

### Fixed

- A type written with the wrong number of type arguments is now rejected with `SES-T0601` and the headline `Type was used with the wrong number of type arguments`, as spec 2.10 requires (#1672). This covers types written without their arguments (`Array`, `Maybe`, a user-defined `Tree`), with too few (`Either<Int>`, `Pair<Int>`) and with too many (`Array<Int, Int>`). Before, only type aliases were checked, so these annotations compiled and later surfaced as unrelated type mismatches such as `requires Array, received Array<Int>`. A partly applied constructor such as `Maybe` or `Either<String, _>` is still accepted where a type constructor is expected: an argument for an `F<_>` parameter or a constraint argument such as `Functor<F>`.
- Spec 12 describes `SES-T0601` as a wrong number of type arguments for any type, not only for a type alias.

## [0.62.145] - 2026-12-10

### Added

- `std/stream` now has the time operators `debounce` and `throttleFirst`, as spec 10.12 describes, on TS and native (#1660). They used to fail with `SES-N0104` (Module export unresolved).
  - `debounce duration stream` passes on the newest value once `duration` has passed without another one. When the source ends, the waiting value comes out at once.
  - `throttleFirst duration stream` passes a value on, then drops the values it pulls until `duration` has passed.
  - With a zero duration, both pass every value on in source order.
  - Both add `{ clock: Clock }` to the stream's requirements. Closing the stream, for example through `take`, stops the timer and the source.

## [0.62.144] - 2026-12-10

### Fixed

- Seven checks found while trying the partly covered rows of `examples/spec/COVERAGE.md` now follow the spec (#1666).
  - Chained comparisons such as `1 < 2 < 3` or `a == b == True` report `SES-P0102` with the headline `Comparison operators cannot be chained` and suggest joining them with `&&`. `1 == 1 == True` used to print `True`, and `1 < 2 < 3` stopped only with a type mismatch.
  - A `for` body is a block. Two statements on separate lines in it used to be joined into one function application and report the wrong number of arguments. They now report `A { } block ends with one expression`, as a `{ }` block elsewhere does. Two statements in `then { ... }` or `else { ... }` of an effect function now get the same guidance toward `do { ... }`.
  - The terminal output of `SES-E0001` (`This effect function can fail with more than one error type`) labels the highlighted operation with its own error type, lists the other operation with its line and column, and suggests one error type with `mapError` or `recover`. Its headline used to be `Effect compact failure conflict`, the highlighted operation carried the other operation's error type, and the second location was not shown.
  - Using a local type alias without its type arguments reports only `SES-T0601`. It used to add a second error that showed an internal type such as `typefn<T0>`.
  - A newtype that is itself, directly (`newtype Loop = Loop`), through an alias or through another newtype, is rejected with the new code `SES-T0605`, as spec 2.18 requires. Any other type around it, as in `newtype Chain = Maybe<Chain>`, still breaks the cycle.
  - An `impl` type parameter that does not appear in the impl target, as `B` in `impl<A, B> Box<A>`, is rejected with `SES-T0503`, as spec 2.16 requires.
  - A struct pattern written through a namespace import, as in `match p { users.Profile { name } -> name }`, resolves to the struct. It used to fail with `SES-N0104`.
- Spec 12 lists `SES-T0605` in the diagnostic code table.

## [0.62.143] - 2026-12-10

### Changed

- A generic call whose type arguments are fixed by neither its value arguments nor its expected type now follows one rule on process and native (#1649). An open Effect or Stream requirement `R` becomes `{}`, and an open failure `E` becomes `Never`: the least types those positions widen from. So `effects.attempt (stream.runCollect (stream.fromArray [1, 2, 3]))` now runs on native too; it used to stop with `SES-RUST-0001`. Any other open type argument, such as the element type of `queue.unbounded ()`, is now `SES-T0101` "Generic call type arguments could not be inferred" at that call. Add explicit type arguments or a type annotation. Before, the declared parameter name (`A`, `E`) stayed in the type and surfaced in unrelated later errors. Spec 2.12 and chapter 5 describe the rule.

### Fixed

- An HTML element without events now takes its Action from the surrounding page in more programs, whatever the program's action type is called. Before, some of these programs worked only when that type was also named `Action`, the name of the library's own type parameter, and failed with `A required trait instance is not available` or a type mismatch under any other name. The fixed cases are:
  - `let page = html.main { children: [...] }` with no annotation: the Action comes from the children through `IntoChildren`;
  - a child next to a lambda that reads an event field, such as `\event -> Changed event.value`, with or without a parameter annotation;
  - an array of children with one wrong element, such as `[html.h1 {...}, 42]`, which now reports only that element.

## [0.62.142] - 2026-12-10

### Added

- The `std/json` errors `JsonPathSegment`, `DecodeErrorKind`, `DecodeError`, `JsonParseError` and `JsonReadError` now have the `Eq` and `Show` instances that spec 10.9 derives, on TS and native (#1627). Comparing or showing them used to fail with `SES-T0201`.
  - `Show` quotes strings as the other standard errors do, and puts a negative index and a constructor payload in parentheses: `JsonSyntaxFailure (InvalidJsonSyntax { offset: 0, message: "expected null" })`, `DecodeError { path: [JsonField "items", JsonIndex (-1)], kind: ExpectedJsonType "number" }`. `DecodeError` is a struct, so `JsonDecodeFailure DecodeError { ... }` has no parentheses.
  - `Eq` compares a path element by element, and a record payload only by the fields its constructor declares, also inside `JsonReadError`.
- `FileType`, `FileSystemOperation` and `ProcessSignal` now have `Eq` and `Ord`, `WriteMode` has `Eq`, and `ProcessError` and `ChildExitStatus` have `Eq`, as spec 10.14 derives, on TS and native (#1627). `Ord` follows the order the constructors are declared in, so `RegularFile < OtherFileType` and `Interrupt < User2`.

### Fixed

- Native builds now support `debug` on a `ProcessSignal`, as TS does. It used to fail with `SES-RUST-0001` (unsupported dictionary `Debug<std/process::ProcessSignal>`).

## [0.62.140] - 2026-12-10

### Added

- `std/stream` now has `bufferDropping` and `bufferFailing`, with the `DropStrategy` (`DropOldest`, `DropLatest`) and `BufferOverflowError` (`BufferOverflow Int`) types, as spec 10.12 describes, on TS and native (#1660). They used to fail with `SES-N0104` (Module export unresolved).
  - `bufferDropping strategy capacity stream` never makes the source wait. When the buffer is full, `DropOldest` drops the oldest waiting value to make room for the new one, and `DropLatest` drops the new value.
  - `bufferFailing capacity stream` reports a failure of `stream` as `Left error`. A value that arrives at a full buffer fails the stream once with `Right (BufferOverflow capacity)`; the waiting values are discarded and the source is closed.
  - `DropStrategy` and `BufferOverflowError` have `Eq` and `Show`.

### Fixed

- `std/stream`'s `mapError` now maps a failure to open the source as well as a failure to pull from it, on TS and native. A stream whose source fails while opening, such as a file stream that cannot open its file, used to report the unmapped error despite its declared failure type.

## [0.62.139] - 2026-12-10

### Changed

- `examples/spec/COVERAGE.md` now marks two rows as done that the implementation had already caught up with. Comparison operators (`(<)`, `(<=)`, `(>)`, `(>=)`) and list cons `(:)` can be referenced and partially applied as functions, including with a user `Ord` instance from another module. Top-level and block `rec` groups run mutually recursive functions and effect functions. The rows now list the fixtures that check this. Constant stack for mutual recursion stays out of scope, because spec 2.9 does not promise it.

## [0.62.136] - 2026-12-10

### Fixed

- Traits and Html components now follow spec 4 and 13 in five places (#1661).
  - A constructor inside a tuple or record argument takes its type argument from another element. `Node (Leaf, 1, Leaf)` and `pair (Nothing, Just 3)` used to fail with `SES-T0101` (`expected Int, actual A`) unless the binding was annotated.
  - A user instance whose head is an anonymous record, a tuple or a function type, directly or through an alias, or paired only with type parameters as in `Tag<{ label: String }, B>`, is rejected with `SES-T0202` (`trait.instance-structural-head`), as spec 4.6 requires. An instance that pairs a named type with a structural argument, or that covers a newtype around a record, is still allowed.
  - Html children fix a component's `Action`: `html.div { children: buttons }` with `buttons: Array<Html<Msg>>` is an `Html<Msg>` without an expected type. It used to fail with `no IntoChildren instance matches the inferred call arguments`.
  - A namespace alias may name a trait in `where` and in an instance head, as in `where html.IntoChildren<C, Action>` or `instance domain.Render<Badge>`. Both used to fail with `SES-N0001`. A renamed import such as `IntoChildren as Kids` now selects the same Html children instances. A public function constrained as `where domain.Render<A>` keeps that constraint for callers in other modules, and an instance written as `instance domain.Render<Badge>` is checked against the trait's method contracts like one written through a named import.
  - Deriving a defined trait outside the derivable set reports `SES-T0201` with the headline `This trait cannot be derived` (`deriving.trait-not-derivable`) and lists the traits `deriving` accepts. It used to report `Name could not be resolved` for a trait that exists. A misspelled trait still reports `SES-N0001`.
- The spec 13.1 `card` example writes `html.div { children, }`, since `{ children }` is a block under spec 3.7.

## [0.62.135] - 2026-12-10

### Added

- `std/effect` now has `bracket`, `ensuring` and `onCancel`, and the `EffectExit` type with `EffectSucceeded`, `EffectFailed` and `EffectCancelled`, as spec 10.11 describes, on TS and native (#1660). They used to fail with `SES-N0104` (Module export unresolved).
  - `bracket acquire use release` runs `release` once when `acquire` succeeded, after `use` ends, and passes how `use` ended. It then returns the success, failure or cancellation of `use`.
  - `ensuring finalizer effect` runs `finalizer` after every end of `effect`; `onCancel finalizer effect` runs it only when `effect` is cancelled.
  - A defect in `use` reaches `release` as `EffectCancelled`, since `EffectExit` has no defect, and is raised again after the release. Spec 10.11 now states this, and that `onCancel` does not run on a defect.

## [0.62.134] - 2026-12-09

### Fixed

- `RoundingMode`, `IntDivisionError`, `IntPowerError`, `FloatParseError`, `FloatConversionError` and `TestFailure` now have the `Eq` and `Show` that the library surface derives, and `ChildOutputChannel` and `HttpVersion` have `Eq`, `Ord` and `Show`, on TS and native. Comparing or showing these values, or results that hold them such as `int.checkedDivide 0 1`, failed with `SES-T0201`.
  - `Show` prints the constructor and its payload as the other standard errors do, with strings quoted: `InvalidFloat { offset: 1 }`, `NegativeIntExponent (-2)`, `AssertionFailed { message: "x", expected: Just "1", actual: Nothing }`.
  - `Eq` compares a record payload by the fields its constructor declares.
  - `Ord` follows the declaration order: `ChildStdout < ChildStderr`, `HttpVersionUnknown < Http1_0 < Http1_1 < Http2 < Http3`.

## [0.62.132] - 2026-12-09

### Fixed

- An unannotated `let` bound to a standard operator reference now generalizes as spec 2.13 requires, as `\left right -> left < right` already did (#1657). `let lt = (<)` used to stop process with the defect `__ssrg$evidence$0.compare is not a function` and native with `unproven dictionary-only method factory` (or `unproven global method factory value` at the top level), because the binding took its `Ord` dictionary before its operands while each call passed it after them. `let add = (+)` and `let eq = (==)` used to be fixed to `Int` by their first use, so `add 1.5 2.0` or `eq "a" "a"` failed with `SES-T0101`. All comparison, equality and arithmetic operators now work at several types in block, function and top-level bindings, in partial application and when passed to a higher-order function. A generalized binding compares only once both operands arrive; an annotated binding such as `let lt: Int -> Int -> Bool = (<)` still runs `compare`'s first stage when given its first operand.

## [0.62.131] - 2026-12-09

### Fixed

- An instance of a trait imported from another module now carries the parent dictionaries of that trait (#1651), on process and native. The type checker used to look up a trait's parents only among traits declared in the same module, so an instance of an imported child trait had no parent members, and calling a parent method through the child constraint failed at run time with a Defect (`__ssrg$evidence$0.name is not a function` on process, `Rust ABI: missing field` on native). The parents are now read from the imported trait's module interface. An instance whose parent instance is missing is rejected with `SES-T0201` at the instance.

## [0.62.128] - 2026-12-09

### Added

- The native target supports source traits with parents (#1650), such as `trait Greeter<A> where Named<A>`. As on the TypeScript target, an instance's dictionary carries the members of its parent dictionaries, so a function constrained by the child trait can call parent methods and pass its dictionary on to a function that needs only a parent. Parents may be source or standard traits, may be reached through other parents, and may take different arguments from the child. A source trait named `Monad` also drives `do` on native. Native used to stop with `unproven canonical Ord supertrait`. Typed HIR and Core IR list each source trait's direct parents in `traitSupertraits`. An instance written in another module than its imported trait still misses its parents on both targets (#1651).

## [0.62.127] - 2026-12-09

### Fixed

- `html.custom` and `html.attribute` can now be applied to their first argument alone, such as `wrap (html.custom tag)`, on process and native (#1645). Process used to stop with the defect `HTML tag props must be a record` (or `make is not a function` for `attribute`), because the runtime function takes both arguments at once; native stopped with `unproven HTML source application`, or with `local callable standard trait identity mismatch` through a `let` alias such as `let element = html.custom`. A partial now waits for the remaining argument.

## [0.62.126] - 2026-12-09

### Fixed

- The native target now compiles `std/web/html`'s `customTag` and `custom`, called directly or bound to a `let`, and renders them as process does (#1641). `customTag` accepts the same names as the TypeScript runtime: a lowercase letter first, then lowercase letters, digits and `-`, with at least one `-`; any other name gives `InvalidTagName`. Native used to stop with `unproven HTML argument/result type`. Passing only the tag to `html.custom` is still unsupported (#1645).

## [0.62.125] - 2026-12-09

### Fixed

- On the native target, `std/http/server::serveOnce` waits for the first response to be written before cleaning up its connection (#1647). A normal request could previously fail with `HttpProtocolFailure` if the server closed the connection before the response was written.

## [0.62.123] - 2026-12-09

### Added

- Native foreign bridges lend callbacks to `task` functions too (#1108), the form `.d.ts` conversion generates for a `during-call` callback. A task function's handler runs on a provider worker thread; each callback invocation it makes waits for the program, which runs the callback on its own thread when the scheduler polls the task. Once the handler returns, later invocations are aborted without running the program. A defect in a callback becomes the task's defect. Chapter 7 of the spec describes the rules.

## [0.62.122] - 2026-12-09

### Fixed

- The native target now compiles a `std/web/html` element function bound to a `let` without a type annotation, such as `let box = html.div` or `let styled = html.style`, and calls through that alias render as on process. Native used to stop with `unproven HTML argument/result type`. The method-less `IntoChildren` and `StyleRecord` instances are passed as empty dictionaries, as the TypeScript target does. `html.custom` and `html.customTag` are still unsupported on native, called or aliased (#1641).

## [0.62.121] - 2026-12-09

### Added

- Native foreign bridges take callbacks (#1108). A function parameter of a `pure` foreign function is a callback the program lends to the bridge for that call: its place in the input holds its number, and the bridge calls it through `Call::callback` with `[number, arguments]`. The program runs a callback only when the bridge calls it on the calling thread before the call returns, as the TypeScript host calls it before returning; a later or cross-thread invocation is aborted without running the program. A defect in a callback becomes the defect of its call. A `task` foreign function that takes a callback is still refused at its declaration. Chapter 7 of the spec describes the rules.

## [0.62.119] - 2026-12-09

### Added

- Native foreign bridges carry host objects (#1108). A value of an `opaque type` without type parameters crosses a bridge as a `seseragi_provider_abi::Value::Handle`: the program holds the bridge's `HandleToken`, passes the same token back when the value is an argument, and drops it once nothing refers to the value, so the bridge can free what it holds. Constructors, methods, and properties of a `foreign` block are bridge operations like functions, with the receiver as the first argument. An opaque type crosses only the bridge of the block that declares it. Chapter 7 of the spec describes the rules.

## [0.62.118] - 2026-12-09

### Fixed

- `std/effect`'s `timeout`, `timeoutFail`, `retry`, `repeat` and `fork`, `std/semaphore`'s `withPermit` and `std/websocket`'s `connect` can now be used as values on the native target, such as `let limited = effects.timeout` called later through the alias, as on process. Native used to stop with `Effect control requires value-kind source/result`, `concurrent canonical callable contract mismatch` or `unproven native std/http reference contract`. The TypeScript output of such a `let` now also passes strict `tsc`; it used to name the let's type parameters outside their scope (`TS2304`).

## [0.62.117] - 2026-12-09

### Fixed

- The native target now compiles a constrained standard function aliased in a `let` without a type annotation, such as `let single = map.singleton` or `let same = test.equal`, at the top level and inside a function, as process does. A `let` that generalizes a lambda calling one, such as `let tagged = \key -> map.singleton key "a"`, also compiles. Native used to stop with `dictionary parameter constraint mismatch`, `unproven local callable trait identity` or `std/test requires proven type arguments`. All of the 58 affected functions in `std/array`, `std/list`, `std/map`, `std/set`, `std/maybe`, `std/either`, `std/effect`, `std/json`, `std/test`, `std/transformer/*` and others now build. Aliasing a `std/web/html` element function is still unsupported on native (#1635).

## [0.62.116] - 2026-12-09

### Added

- Native foreign bridges (#1107). A package can name a Rust crate under `[foreign.native]` in `seseragi.toml` and map each `foreign` specifier to a function of that crate that returns a `seseragi_provider_abi::Provider`. On the native target, the program then calls the top-level `foreign` functions through that bridge: a `pure` function's call returns its value, and a `task` function's failure becomes the same `Js.Error` the TypeScript target produces. Arguments and results may be Unit, Bool, Int, Float, String, Bytes, and Arrays of them. A bridge that lacks a used function stops the program before `main` with exit code 2, and the bridge crate's files are part of the lock's content digest. Chapters 7 and 11 of the spec describe the bridge.

## [0.62.115] - 2026-12-09

### Changed

- On the native target, a module with a `foreign` block is no longer refused as a whole (#1107). Foreign members run natively only through a native bridge; a member the program uses without one is refused at its own declaration, naming its specifier, and members nothing uses need no bridge, so their module builds and runs natively. Chapter 7 of the spec states the rule. There is no way to supply a bridge yet.

## [0.62.114] - 2026-12-09

### Fixed

- The 23 standard error types that the library surface derives `Eq` for and that hold only tags, `Int`, `String` and records of them now have `Eq`, on TS and native: `IntParseError`, `ByteError`, `BytesSliceError`, `Utf8DecodeError`, `DateTimeError`, `DurationError`, `TimeZoneError`, `RandomConfigError`, `EntropyConfigError`, `EntropyError`, `ScheduleError`, `ParallelismError`, `QueueCreateError`, `QueueClosed`, `SemaphoreCreateError`, `BufferCapacityError`, `StdinConfigError`, `StdinError`, `PathError`, `FileSystemErrorKind`, `ChildProcessConfigError`, `HttpBuildError` and `HttpError`. Comparing them with `==`, or comparing results that hold them such as `int.parse "x" == int.parse "x"`, failed with `SES-T0201`.
- On native, `Eq` for standard error types compares a record payload by the fields its constructor declares. A wider record passed to the constructor through width subtyping no longer makes equal errors unequal.
- The standard instance audit now reads every `deriving` in `docs/spec/10-library-surface.md`: each derived instance must be implemented or listed as missing with its tracking issue. The instances still missing are listed there.

## [0.62.111] - 2026-12-08

### Fixed

- The native target now provides the standard instances of the `std/regex` records: `Show`, `Debug` and `Eq` for `RegexOptions`, `RegexSpan`, `RegexCapture` and `RegexMatch`, and `Ord` for `RegexSpan`. They print and compare as on process (`show` writes the matched text as is, `debug` quotes it), so a test that compares or prints a `regex.find` result now runs on native, including through generic functions, collections and derived records. Native used to stop with `unsupported dictionary Show<std/regex::RegexMatch>` or `unsupported canonical Eq provider`.

## [0.62.109] - 2026-12-08

### Fixed

- The native target now builds the `std/fs` `FileSystemOperation` constructors (`ReadFile`, `WriteFile`, `OpenDirectory`, `ReadMetadata`, `CreateDirectory`, `RemovePath`, `MovePath`, `CanonicalizePath`, `CreateTemporary`) as values, as it already did for `WriteMode` and `FileType`, instead of stopping with `unsupported reference std/fs::ReadFile`. A program that builds a `FileSystemError` to test its error handling now runs on native as it does on process.

## [0.62.108] - 2026-12-08

### Changed

- Optimized the native runtime scheduler and `std/queue`/`std/semaphore` (`runtime_scheduler.rs`, `runtime_clock.rs`, `runtime_queue.rs`) for programs with many blocked Fibers: a turn now polls file, HTTP, WebSocket, timer, stdin, child-process and signal completion only for the tasks that wait on the host (still in task order), instead of every task; tasks are boxed so a turn moves a pointer instead of the whole task; and a cancelled Queue or Semaphore waiter is no longer searched for in the FIFO, but carries a per-wait ticket, leaves when it reaches the front, and is compacted away once cancelled waiters make up half of the FIFO, while `acquire` checks only the front (`25016.16 ms -> 233.65 ms`, `-99.1% / 107.07x`; 8,000 bounded `offer` waiters with 2,000 cancellations `12532.52 ms -> 38.82 ms` / `322.84x`, 8,000 `acquire` waiters with 2,000 cancellations `12230.59 ms -> 38.87 ms` / `314.65x`, 40,000 `offer`/`take` plus `tryOffer`/`tryTake` `236.24 ms -> 155.24 ms` / `1.52x`).

## [0.62.107] - 2026-12-08

### Changed

- Optimized native records and dictionaries (`runtime_record.rs`, `runtime.rs`, Rust backend record emission): `V::Record` and `V::Dict` now hold their fields in a name-sorted vector (`Fields`) keyed by `Cow<'static, str>` instead of a `BTreeMap<String, V>`, so a record literal allocates one vector sized to its fields and no field-name strings, fills it in name order, and field lookup is a binary search. Field order (`show`, JSON, equality) is unchanged (Apple M4 `--release`, median CPU time of 11 alternating runs: building and reading a 2-field struct 3,000,000 times `0.67 s -> 0.44 s`, `-34%`; updating a 6-field struct with a spread 2,000,000 times `1.48 s -> 0.85 s`, `-43%`).

## [0.62.106] - 2026-12-08

### Fixed

- Reading a field that a struct does not have now reports `struct.field-unresolved` and names the struct, as in struct `Point` has no field `z`, as constructing the struct with that field does, instead of saying the record type has no such field. The suggestion of a close field name and its fix stay.

## [0.62.105] - 2026-12-08

### Fixed

- Native programs can apply the Signal Functor and Applicative (`<$>`, `<*>`) to the `MutableSignal` that `signals.make` returns, as TS does; the Signals that `map` and `apply` read are read as the `Signal` a `MutableSignal` also is, as the Signal functions already did, while the argument of `pure` keeps its type. It stopped the build with `local callable constraint type mismatch`, which broke the Tour lessons `signals-combine` and `signals-handler-boundary` on native.

## [0.62.104] - 2026-12-07

### Changed

- Optimized TS runtime Prelude collections (`runtime/ts/src/collection.ts`, `array.ts`, `list.ts`, `range.ts`): added tree-shake-safe symbol markers (`arrayReducibleMarker`, `listIterableMarker`, `listReducibleMarker`, `rangeIterableMarker`) and direct-walk fast paths in `any`, `all`, `reduceUntil`, `forEach`, and `join` for built-in `Array`, `List`, and `Range` dictionaries (preserving custom `Reducible`/`Iterable` overrides), and eliminated redundant `assertInt` calls on bounded `Range.reduce`/`collect` increments (`24.82 ms -> 8.02 ms`, `-67.7% / 3.09x`; `any`/`all` `12.69 ms -> 0.62 ms` / `20.47x`, `reduceUntil` `8.79 ms -> 4.70 ms` / `1.87x`, `join` `2.18 ms -> 1.34 ms` / `1.63x`).

## [0.62.103] - 2026-12-07

### Changed

- Optimized native runtime Prelude collections (`runtime_prelude_collections.rs`, `runtime_iterable.rs`) and Sequence/List operations (`runtime_sequence.rs`, `runtime_list.rs`): replaced per-element `NativeIterator` cursor allocations in all 6 built-in `Reducible` providers (`Array`, `List`, `NonEmptyList`, `Range`, `Map`, `Set`) with direct traversal, added built-in dictionary fast paths in `std/prelude::any`, `std/prelude::all`, and `std/prelude::join` (verifying `fn` pointer identity so custom `Reducible`/`Iterable` overrides remain unaffected), and optimized `std/array::concat`, `std/array::init`, `std/array::toList`, `std/list::append`, and `std/list::dropWhile`/`std/array::dropWhile` (`196.72 ms -> 16.49 ms`, `-91.6% / 11.93x`; `reduce` `70.35 ms -> 8.04 ms` / `8.75x`, `any`/`all` `95.34 ms -> 1.05 ms` / `90.80x`, `join` `23.08 ms -> 0.19 ms` / `121.47x`).

## [0.62.102] - 2026-12-07

### Changed

- Optimized TS runtime `std/http/multipart` and `std/bytes` (`runtime/ts/src/multipart.ts`, `bytes.ts`): hoisted the compiled MIME-type regex and `CRLF_BYTES` constant, replaced `Array.from(...).some(...)` in `validateDispositionValue` with a `charCodeAt` scan, eliminated redundant copies of immutable `Bytes`, `TextEncoder.encode` outputs, and parts arrays in `appendText`/`appendBytes`/`appendBody`/`body`, replaced `Array.from(...).join("")` in `randomBoundary` with a hex lookup loop, shared `EMPTY_BYTES`, replaced callback-based `Array.from(values, asByte)` in `Bytes.toArray`/`toInts` with direct loops, and added empty/singleton fast paths in `Bytes.append`/`concat` (`449.55 ms -> 52.16 ms`, `-88.4% / 8.62x`; `multipart` `38.50 ms -> 24.01 ms` / `1.60x`, `bytes` `410.40 ms -> 27.51 ms` / `14.92x`).

## [0.62.101] - 2026-12-07

### Changed

- Optimized TS runtime `std/queue` and `std/semaphore` (`runtime/ts/src/queue.ts`, `semaphore.ts`): replaced O(N) `Array.prototype.shift()` on `Queue` buffers with an amortized O(1) head-indexed FIFO (reset on empty, lazy compaction, immediate reference clearing), replaced O(N) `shift()`/`unshift()`/`indexOf()`/`splice()` waiter arrays in `Queue` (`takers`/`offerers`) and `Semaphore` (`waiters`) with O(1) intrusive doubly-linked lists, and made non-blocking `Queue.offer`/`take` return synchronously without allocating a `Promise` (`71.55 ms -> 35.24 ms`, `-50.7% / 2.03x`; burst `27.31 ms -> 6.41 ms` / `4.26x`, bounded waiters `35.03 ms -> 8.23 ms` / `4.26x`, semaphore `10.81 ms -> 8.09 ms` / `1.34x`).

## [0.62.100] - 2026-12-07

### Changed

- Optimized native runtime `std/bigint` (`runtime_big_int_value.rs`, `runtime_big_int_arithmetic.rs`): replaced bit-by-bit restoring division in `quotient_remainder` with a native `u128` fast path, linear single-limb division, and Knuth Algorithm D (base `2^32`) for multi-limb divisors; unified `add`/`subtract` to eliminate cloning `right.limbs` on every subtraction; added `u128` fast paths for small `add`/`subtract`/`multiply`, minimal `from_i64` limb allocation, and `power` short-circuits; and added `u128` and direct bit-level radix 2/8/16 paths in `from_digits` and `format_uncached` while keeping `decimal` formatting lazy (`22.87 ms -> 8.63 ms`, `-62.3% / 2.65x`; division `8.97 ms -> 0.68 ms` / `13.19x`, parse `4.71 ms -> 2.03 ms` / `2.32x`, format `7.36 ms -> 4.42 ms` / `1.67x`).

## [0.62.99] - 2026-12-07

### Changed

- Optimized TS runtime `std/int`, `std/bigint`, and `std/float` (`runtime/ts/src/int.ts`, `big-int.ts`, `float.ts`): eliminated per-call `BigInt` allocations in `Int.divide`, `Int.remainder`, `Int.checkedDivide`, `Int.checkedRemainder`, `Int.checkedAdd`/`Subtract`/`Multiply`, `Int.saturatingAdd`/`Subtract`/`Multiply`, `Int.boundedPower`, and `Int.parseInteger` while preserving exact safe-integer and overflow semantics; optimized `BigInt.parse`/`parseRadix` with small-integer, native decimal/hex/octal/binary, and chunked general-radix paths, hoisted `MIN_INT_BIGINT`/`MAX_INT_BIGINT` in `BigInt.toInt`, and switched `BigInt.exactPower` to native `**`; replaced per-character string allocations and `TextEncoder` error offsets in `Float.parse` with `charCodeAt` scanning and inlined `Float.clampNumber` comparisons (`502.75 ms -> 117.09 ms`, `-76.7% / 4.29x`; `std/int` `216.34 ms -> 42.68 ms`, `std/bigint` `230.95 ms -> 34.05 ms`, `std/float` `53.87 ms -> 40.30 ms`).

## [0.62.98] - 2026-12-07

### Changed

- Optimized native runtime `std/map` and `std/set` (`runtime_map.rs`, `runtime_set.rs`, `runtime_json.rs`): shared bottom-up `native_map_index_from_sorted` radix-tree construction in `runtime_map.rs`, rewrote `native_map_select` (used by `Map.filter`, `Set.filter`, `Set.intersection`, and `Set.difference`) and `Map.mapValues` to build `order` and `buckets` bottom-up in O(n) without per-entry persistent tree rebuilds or `BTreeMap` allocations, and added an O(1) size short-circuit in `Set.isSubsetOf` for empty sets and built-in primitive `Eq`/`Hash` dictionaries (`93.37 ms -> 52.64 ms`, `-43.6% / 1.77x`; map `37.51 ms -> 21.02 ms`, set `55.79 ms -> 31.63 ms`).

## [0.62.97] - 2026-12-07

### Changed

- Optimized TS runtime `std/map` and `std/set` (`runtime/ts/src/map.ts`, `set.ts`, `collection.ts`, `array.ts`) traversal, batch construction, and subset checks: replaced the `ordered` generator and `Array.from` in `keys`/`values`/`entries`/`reduce`/`mapKeysWith`/`mergeWith`/`mapEq` with direct linked-order loops and pre-sized arrays, added a tree-shake-safe `arrayIterableMarker` fast path and batch `buildMapFromUniqueEntries` builder for `Map.fromEntries` and `Set.fromIterable` with primitive `Eq`, and replaced `Set.isSubsetOf` iterator allocation with O(1) size checks and allocation-free `maps.everyKey` (`173.24 ms -> 95.05 ms`, `-45.1% / 1.82x`; Set `94.34 ms -> 31.05 ms`, `-67.1% / 3.04x`).

## [0.62.96] - 2026-12-07

### Changed

- Optimized native runtime `std/http` (`runtime_http.rs`, `runtime_http_url.rs`) URL parsing, header validation, and header operations: shared existing frozen `V::Tuple` header entries instead of cloning every header string on `appendHeader`/`setHeader`/`removeHeader`/`headerValues`, added ASCII fast paths in `native_http_validate_header`/`customMethod`/`removeHeader`/`headerValues`, uppercased percent escapes in place and moved `href` directly into `V::string`, avoided unnecessary `String`/`Vec` allocations in `native_url_parse`/`native_url_host`/`native_url_ends_in_number`/`native_url_encode`, and added a zero-allocation fast path in `native_url_push_path` (`485.72 ms -> 188.51 ms`, `-61.2% / 2.58x`; `parseUrl` `96.80 ms -> 48.70 ms`, headers `389.18 ms -> 139.33 ms`).

## [0.62.95] - 2026-12-07

### Changed

- Optimized TS runtime `std/http` (`runtime/ts/src/http-client.ts`) URL parsing, header validation, and header operations: replaced `[...value].findIndex(...)` and token regexes with a 128-byte ASCII token lookup table and `charCodeAt` scans in `validateHeaderNameAndValue`/`customMethod`/`parseUrl`, added a fast path in `uppercasePercentEscapes` for URLs without `%`, avoided re-normalizing and re-freezing already-frozen header entries on every `appendHeader`/`setHeader`/`removeHeader`, and replaced multi-pass `filter`/`map`/`splice` chains with single-pass loops (`231.85 ms -> 150.69 ms`, `-35.0% / 1.54x`).

## [0.62.94] - 2026-12-07

### Changed

- Optimized native runtime `std/json` (`runtime_json.rs`, `runtime_json_decoders.rs`, `runtime_json_container_codecs.rs`, `runtime_json_derived_adts.rs`) parsing, stringifying, decoders, and derived codecs: replaced linear linked-list scans in `native_json_field_value` with O(1) hash-bucket lookups, eliminated per-call `BTreeSet` and `String` codec allocations in `record`/`Record`/`Either`/`derived_adt` decoders using `native_map_index_size` strictness checks, hoisted child `encodeJson`/`decodeJson` methods in `native_json_container_dictionary`, built `native_json_object` radix trees bottom-up without intermediate node copies, added an integer fast path in `NativeJsonParser::number` and hybrid duplicate-key detection for small objects, and walked `NativeMap` in reverse via `map.last`/`previous` without cloning in `native_json_stringify_ref` (`45.20 ms -> 35.91 ms`, `-20.6% / 1.26x`; decode `16.28 ms -> 11.67 ms`, `-28.3% / 1.40x`).

## [0.62.93] - 2026-12-07

### Changed

- Optimized TS runtime `std/json` (`runtime/ts/src/json.ts`) parsing, decoders, and derived codecs: replaced O(N) `maps.entries(...).find(...)` lookups in `field`, `optionalField`, `record`, `recordJsonDecode`, `derivedStructJsonDecode`, and `derivedAdtJsonDecode` with O(1) `maps.get` + `maps.size` strictness checks and precomputed field sets / ADT tag maps, hoisted helper decoders out of `maybeJsonDecode`/`eitherJsonDecode`/`listJsonDecode`/`mapJsonDecode`/`setJsonDecode`, inserted parsed/encoded object fields directly into persistent `Map` without intermediate entry arrays or `Set` allocations, and added a safe-integer fast path in `Parser.number` (`110.05 ms -> 35.14 ms`, `-68.1% / 3.13x`; decode `81.61 ms -> 9.72 ms`, `-88.1% / 8.40x`).

## [0.62.92] - 2026-12-07

### Changed

- Optimized native runtime `std/sse` (`crates/seseragi-native-runtime/src/runtime_sse.rs`) event encoding and streaming decoding: wrote `native_sse_encode` and `keepAlive` directly into a pre-sized `Vec<u8>` without intermediate `Vec<String>`/`format!`/`join`, borrowed `ResponseBodyChunk` bytes without cloning, added a zero-copy UTF-8 streaming fast path in `NativeSseParser::push` / `drain_str` that records the first colon during the line scan and avoids per-line `Vec<u8>`/`String` allocations and UTF-8 re-validation, and stored event `data` in a single `String` moved directly into emitted events (`94.22 ms -> 30.09 ms`, `-68.1% / 3.13x`).

## [0.62.91] - 2026-12-07

### Changed

- Optimized TS runtime `std/http/sse` (`runtime/ts/src/sse.ts`) event encoding and streaming decoding: replaced per-line `this.#text.slice(...)` + `TextEncoder.encode(framedLine).length` in `EventStreamParser.#drain` with a single-cursor scan and allocation-free `utf8ByteLengthRange`, replaced `Array.shift()` with a head cursor, matched field names without intermediate line/value slices, replaced `retry` regex with an ASCII digit check, and added a zero-array fast path for single-line `encode` (`101.1 ms -> 57.3 ms`, `-43.3% / 1.76x`).

## [0.62.90] - 2026-12-06

### Changed

- Optimized native runtime `std/path` (`runtime_path.rs`) parsing, rendering, normalization, joining, and decomposition: reused `Shared<String>` in `parse`/`render`, added single-pass byte validation for NUL/backslash, replaced `native_path_parts` (`prefix: String` + `Vec<&str>`) in `isAbsolute`/`join`/`parent`/`fileName`/`extension` with O(1) prefix and reverse-slash scans, eliminated double `String` copies in `append`/`normalize`, and added a zero-allocation fast path for already-normalized paths (`2704.3 ms -> 1756.6 ms`, `-35.0% / 1.54x`).

## [0.62.89] - 2026-12-06

### Changed

- Optimized TS runtime `std/path` (`runtime/ts/src/path.ts`) parsing, normalization, joining, and decomposition: replaced `Object.create(null)` + `Object.defineProperty` + `WeakMap` storage with a frozen `PathBox` private-field class and cached `.`/`/` singletons, replaced regexes and `.split("/")` in `validate`/`isAbsolute`/`appendPath`/`parent`/`fileName`/`extension` with `charCodeAt`/`indexOf`/`lastIndexOf` scans, and added a zero-allocation fast path for already-normalized paths in `normalize` (`393.3 ms -> 78.4 ms`, `-80.1% / 5.02x`).

## [0.62.88] - 2026-12-06

### Fixed

- Removed the value import from `@seseragi/runtime/sequence` to `@seseragi/runtime/equality` by attaching the fast-path `<=` comparator via a shared symbol on the built-in `Ord` dictionaries (`intOrd`, `boolOrd`, `charOrd`, `stringOrd`). This preserves the `stableSort`/`stableSortBy` fast path while allowing production bundles that do not sort (`console`, `reachability`, `web-starter`, `flow-app`) to tree-shake `@seseragi/runtime/sequence` again.

## [0.62.87] - 2026-12-06

### Fixed

- A native `MaybeT` whose base Monad is written as a partly applied constructor with `_`, such as `MaybeT<StateT<S, M, _>, A>` or `MaybeT<Effect<R, E, _>, A>`, now builds with `fromMaybe`, `lift`, and `<$>`; the base Monad, Functor, and transformer dictionaries read the base as that constructor, as the type positions already did. These stopped with `unproven local callable type`, while TS ran them.

## [0.62.86] - 2026-12-06

### Changed

- Optimized native runtime `std/time` (`runtime_time.rs`, `runtime_big_int_value.rs`, `runtime_timezones.rs`) date/time parsing, formatting, and `Instant`/`NativeBigInt` conversions: added direct `NativeBigInt::from_i128`/`to_i128` (eliminating string roundtrips), allocation-free internal `LocalDate`/`LocalTime` parsing for `parseLocalDateTime`/`parseOffsetDateTime`, direct ASCII byte parsing for standard dates/times, and single-buffer ASCII formatting via `V::string` without intermediate `format!` or `LocalDateTime` wrappers (`2595.4 ms -> 1196.0 ms`, `-53.9% / 2.17x`).

## [0.62.85] - 2026-12-06

### Fixed

- A native `do` block of an `Effect` whose last statement never succeeds, such as `effects.fail`, now builds; it stopped with `do result type mismatch` because the last statement's success type `Never` did not equal the block's declared success type. TS already ran it.
- `seseragi run --target native` now starts a package in its directory and passes it as the application root (`SESERAGI_APPLICATION_ROOT`), as the TS targets do, so `std/process.currentDirectory` and the default directory of child processes agree between the targets.

## [0.62.84] - 2026-12-06

### Fixed

- Native programs can construct the Prelude `Sum` and `Product` wrappers (spec 9.5). Their `Semigroup` and `Monoid` instances already ran on native, but a reference to either constructor stopped the build with `unsupported reference`. The constructors now work as calls and as function values, as on TS, including with user types that provide `Add` / `Zero` or `Mul` / `One`.

## [0.62.83] - 2026-12-06

### Fixed

- Reading a field of an opaque struct imported from another module now reports `struct.representation-private`, as constructing or matching it does, instead of saying the record type has no such field. Using an imported opaque newtype's or ADT's constructor still fails to resolve, now with a hint that the constructor is private to its defining module instead of a suggestion to use a similar name (spec 6.4).

## [0.62.82] - 2026-12-06

### Added

- Added native runtime, Rust backend, and CLI support for the `seseragi/postgres` adapter and external Rust `seseragi/postgres::Postgres` providers (spec 15.57–15.62, 16). Native programs can now open pools (`openPool`, `closePool`), bind values (`textValue`, `intValue`, `floatValue`, `boolValue`, `bytesValue`, `nullValue`, `emptyValues`), decode rows with composable `Decoder`s (`string`, `int`, `float`, `bool`, `bytes`), execute `query`, `transaction` (`transactionQuery`) with automatic rollback on typed failure/defect/cancellation, and pull rows through `openCursor`/`fetch`/`closeCursor` with ordered cursor-before-pool cleanup and `DriverFailure`/`RowDecodeFailure` error mapping.

## [0.62.81] - 2026-12-06

### Added

- Added native runtime, Rust backend, and CLI support for the `seseragi/sqlite` adapter and external Rust `seseragi/sqlite::Sqlite` providers (spec 15.57–15.62, 17). Native programs can now open in-memory and file databases (`openMemory`, `openFile`), bind values (`textValue`, `intValue`, `floatValue`, `boolValue`, `bytesValue`, `nullValue`, `emptyValues`), decode rows with composable `Decoder`s (`string`, `int`, `float`, `bool`, `bytes`), run `query`, `execute`, and `transaction` (`transactionQuery`, `transactionExecute`, `transactionThen`) with automatic rollback on typed failure/defect/cancellation and idempotent scope-exit close, and distinguish `BusyFailure`, `DriverFailure`, `RowDecodeFailure`, and provider-boundary defects.

## [0.62.80] - 2026-12-06

### Documentation

- `examples/spec/COVERAGE.md` no longer lists as unconnected what TS and native already run: struct construction with explicit type arguments, opaque structs whose representation other modules cannot construct or match, impl members, the generalized scheme of a constrained `let` value, user `Add` instances on newtypes and structs, `deriving Eq`, and the Effect `forEachUntil`. Each row names the fixture or test that checks it, and the new `rust-backend/constrained-operators` fixture compares a constrained `let` value, user operators, and derived `Eq` on strict TS and native. The provider row now says that `std/http::HttpClient` is the only service external providers cannot implement yet.

## [0.62.79] - 2026-12-06

### Changed

- Optimized TS runtime `std/time` (`runtime/ts/src/time.ts`) parsing, formatting, calendar conversion, and time zone offset lookup with `charCodeAt`-based direct ISO parsing (eliminating regexes and intermediate slices), allocation-free `validDate`/`localTime` checks, `number`-domain `daysFromCivil`/`civilFromDays` fast paths for years within `±200,000`, `TWO_DIGITS` lookup and numeric nanosecond trimming, direct `formatOffsetDateTime` without intermediate `LocalDateTime` wrappers, and direct epoch-second lookup in `zoneOffsetAtInstant` for bundled years (`1800..=2499`).

## [0.62.78] - 2026-12-05

### Added

- Native programs can run `std/http/server` servers through a Rust `std/http/server::HttpServer` provider of the root package's direct dependency (spec 15.57-15.59). `listen` lends the request handler to the provider as a callback: the provider owns the listener and writes the responses, and each request it hands over runs in the built-in host's dispatcher and request scope, so a handler defect still answers 500 and closing the server still cancels and waits for its requests in the same order (spec 15.53). A request the provider gives up before its end, such as when its client went away, cancels its handler. A whole response is handed over after the request's scope closed, and a `streamResponse` body one chunk at a time, each acknowledged once the provider wrote it. `close` and the release at the end of the server's scope call the provider's `close` once, after the requests ended; a request handed over after that ends unanswered. A server the provider started after its `listen` was cancelled takes no request and is closed. Invalid options are an input defect, as on the TypeScript bridge, and a request the codec rejects ends unanswered with a diagnostic while the server keeps serving.
- Native programs can run `std/websocket/server` servers through a Rust `std/websocket/server::WebSocketServer` provider. `listen` lends the connection handler to the provider, which owns the listener and the opening handshakes and hands over each accepted connection's handle and subprotocol. The handler runs in the built-in host's dispatcher, and the connection's `messages`, `sendText`, `sendBytes`, `closeConnection`, and `selectedProtocol` call the provider's `receive`, `send`, and `closeConnection` as a WebSocketClient provider's connections do. The provider learns whether the handler completed and closes the connection with 1000 or 1011, as the TypeScript host does; `closeServer` runs once and closes the open connections with 1001 while their handlers end.

## [0.62.77] - 2026-12-05

### Added

- `seseragi-provider-abi` 1.3.0: a runtime can lend an application callback, such as a server's request handler, to a Rust provider's resource call, and the handler gets it from `Call::callback` (spec 15.59). The provider invokes the `Callback` from any thread without running Seseragi code there, waits for the `Invocation`'s reply (a value, or `Aborted` when the application's work was cancelled, the resource is closing, or the work failed), then pulls the values that follow the reply, such as the chunks of a streaming body, until the end. Each pull tells the runtime that the provider delivered the reply or the value before it. Dropping or cancelling an invocation before its end cancels the application's work, and the runtime revokes the callback at the resource's release, after which an invocation is `Aborted` at once. `Value` stays closed, and provider crates keep depending on `seseragi-provider-abi = "1"`.

## [0.62.76] - 2026-12-04

### Fixed

- A native `std/websocket` `messages` Stream now detaches its receiver when a pull is cancelled or fails, not only when the Stream ends normally, so a later `messages` Stream on the same connection receives instead of failing with "already has an active receiver". The receiver is a resource of the Stream's scope, as the TypeScript client closes its subscription.
- An external Rust `std/fs::FileSystem` provider's release defect after a failure or a cancellation is now the outcome as a cleanup defect, in place of the failure or the cancellation (spec 15.27, 15.29); it was only printed.

## [0.62.75] - 2026-12-04

### Added

- Native programs can run `std/websocket` client connections through a Rust `std/websocket::WebSocketClient` provider of the root package's direct dependency (spec 15.57-15.59). As in the TypeScript client, `connect` acquires the connection handle and reads its subprotocol with `protocol`; `sendText` and `sendBytes` call `send`; `closeConnection` and the release at the end of the connection's scope call `closeConnection` once; a send after the close fails with `WebSocketClosed`. A `messages` Stream is a `receive` subscription that belongs to the Stream's scope, so a cancelled or failed pull still unsubscribes. The subscription gets demand for the receive buffer plus one and one more per delivered event, so a pull that finds more events than the buffer fails the Stream with `WebSocketBufferOverflow` and closes the connection with 1008, as with the built-in host. A failure or a defect discards the events not delivered yet. The registration, demand, unsubscribe, and close callbacks run off the scheduler's thread, so a provider that blocks in them does not stop other Fibers. A connection the provider opens after its `connect` was cancelled is closed. `ConnectRequest` crosses as a record of `url`, `protocols`, and `receiveBuffer`, and `WebSocketEvent` and `WebSocketError` as a `Variant` per constructor. Connections a WebSocket server accepts stay on the built-in host.
- `seseragi-provider-abi` 1.2.0: a bridge `Subscription` gains `set_waker`, which runs after each event and at the end, so a runtime can poll a subscription without blocking, and its `unsubscribe` takes `&self`, so the subscription can be shared with the thread that calls the provider (spec 15.59). Provider crates keep depending on `seseragi-provider-abi = "1"`.

## [0.62.74] - 2026-12-04

### Added

- Native programs can call `std/time::databaseVersion` and `std/time::loadTimeZone` through a Rust `std/time::TimeZones` provider of the root package's direct dependency (spec 15.57, 15.58). A `TimeZone` crosses as a record of its `id` and tzdb `version`; as in the TypeScript runtime its rules come from the toolchain's bundled data by ID, so an ID that data does not have is a provider-boundary defect. `TimeZoneError` crosses as a `Variant` per constructor.

## [0.62.73] - 2026-12-04

### Added

- An external Rust `std/fs::FileSystem` provider now also runs `list`, `withTemporaryDirectory`, and `withTemporaryFile` in native programs, so it runs every `std/fs` function. As for `readChunks`, the resource, stream, and cleanup composition stays the built-in host's, and only the directory steps (`openDirectory`, `readDirectory`, `closeDirectory`) and the temporary steps (`createTemporary`, `temporaryPath`, `cleanupTemporary`) go to the provider. `ProviderDirectoryRead` crosses as a `done` or `entry` `Variant` (spec 15.57). A temporary's handle is bound to its resource before its path is read, so `cleanupTemporary` runs even when `temporaryPath` fails, and a cleanup failure names the temporary's path as with the built-in host. A directory or temporary that the provider opens after its acquisition was cancelled is released with `closeDirectory` or `cleanupTemporary`.

## [0.62.72] - 2026-12-04

### Added

- An external Rust `std/fs::FileSystem` provider now also runs `readChunks` and `writeChunks` in native programs. The resource acquisition and release, the stream pulls, and the cleanup stay those of the built-in host; only the file steps go to the provider (`openRead` / `openWrite`, `read` with the buffer capacity as its limit, `write`, `flush`, `close`), and the provider's handle is bound to the stream's file resource until its close, after a failure or a cancellation too. `list`, `withTemporaryDirectory`, and `withTemporaryFile` with an external provider still stop at build with `SES-RUST-0001`.

## [0.62.71] - 2026-12-04

### Added

- An external Rust `std/fs::FileSystem` provider now also runs `createDirectory`, `createDirectories`, `removeFile`, `removeDirectory`, `move`, and `writeAtomic` in native programs, each as its one Contract operation with the normalized path. A failure carries the same `FileSystemError` as the TypeScript `std/fs`: `move` reports the source as `path` and the destination as `otherPath`. `list`, `readChunks`, `writeChunks`, `withTemporaryDirectory`, and `withTemporaryFile` with an external provider still stop at build with `SES-RUST-0001`.

## [0.62.70] - 2026-12-04

### Added

- Native programs can run `std/fs` through a Rust `std/fs::FileSystem` provider of the root package's direct dependency (spec 15.57-15.59): `exists`, `metadata`, `symlinkMetadata`, `canonicalize`, `readBytes`, `readTextUtf8`, `writeBytes`, and `writeTextUtf8` run, as in the TypeScript `std/fs`, as the Contract's operations in turn on a worker thread (`openRead`, `read` until empty bytes, `close`; `openWrite`, `write`, `flush`, `close`). The runtime lends each handle back to the provider for later operations, releases it after a failure or a cancellation too, and releases a resource that succeeded after cancellation. A provider's `FileError` code becomes the `FileSystemError` kind by the built-in host's rules. A program that uses another `std/fs` function with an external FileSystem provider stops at build with `SES-RUST-0001`.
- `seseragi-provider-abi` 1.1.0: the bridge gains `lend`, the reference to a handle the runtime passes back to the provider that returned it (spec 15.59). Provider crates keep depending on `seseragi-provider-abi = "1"`.

## [0.62.69] - 2026-12-04

### Added

- Native programs can call `runCaptured` and `runInherited` of a Rust `std/child-process::ChildProcesses` provider of the root package's direct dependency (spec 15.57, 15.58). The command crosses as the `CommandRequest` record (executable, arguments, directory — the application root when `inDirectory` is not set, as with the built-in host — environment, termination grace, output buffer), `Path` as its portable text checked like `std/path::parse` on return, and `ChildExitStatus`, `ChildProcessError`, `Executable`, `ChildOutputChannel` and `ProcessSignal` as a `Variant` per constructor. A value outside these codecs is a provider-boundary defect. A program that selects an external ChildProcesses provider and uses `runStreaming` stops at build with `SES-RUST-0001`, since subscriptions do not cross the native ABI yet.

## [0.62.68] - 2026-12-04

### Added

- Native programs can call a Rust provider of the root package's direct dependency for `std/entropy::Entropy` and `std/random::Random` too (spec 15.57, 15.58): a provider selected in `[providers]` is linked, registered before `main`, checked against the Contract (a missing operation the program uses exits with code 2), and called through the ABI bridge for every operation. `EntropyError` and `RandomRangeError` cross the boundary as a `Variant` per constructor; `choose` and `shuffle` call `chooseIndex` and `shuffleIndices` with the number of values, and an index outside the values or a sequence that is not a permutation is a provider-boundary defect, as is a byte string of the wrong length, a `unitFloat` outside `[0, 1)`, or an `Int` outside the safe-integer range. One provider crate can implement several services and is linked once.

## [0.62.67] - 2026-12-04

### Added

- A native program's Rust provider crate can use crates.io crates it vendors (spec 15.61): the crate ships `vendor/<name>-<version>/` as `cargo vendor` writes it and a `Cargo.lock` that pins them. Before Cargo runs, the build rejects with `SES-K0206` a git or path dependency, a `Cargo.lock` source other than crates.io, a crate missing from `vendor/`, a file or package checksum that does not match, and a vendored file that `.cargo-checksum.json` does not list; it then merges the selected providers' vendored crates into one source replacement for the offline build, starts the build from the providers' `Cargo.lock` so Cargo keeps their resolutions (a build that resolves a provider's package to a dependency its lock does not name stops with `SES-K0206`), keys the Cargo target by the vendored content so a changed vendor is rebuilt, and rejects the same crate name and version vendored with different content by two providers, naming both digests.

## [0.62.66] - 2026-12-04

### Added

- Native programs can call a Rust provider of the root package's direct dependency (spec 15.56–15.62), for `std/clock::Clock` so far: its `provider.json` is a native candidate, `seseragi lock update` records it, the build checks that its crate depends only on `seseragi-provider-abi` 1.x and links it with the toolchain's copy of that crate, and the program registers the provider before `main`, checks it against the Contract (a mismatch exits with code 2), and calls `now` and `sleep` through the ABI bridge on a worker while other Fibers keep running. `Duration` and `Instant` cross the boundary as a record of `seconds` and `nanoseconds`. The bridge's `PendingCall::set_waker` wakes the runtime when a call progresses.

### Changed

- A TypeScript provider artifact in a package is no longer a native build error; it is not a native candidate (spec 15.54).
- A package's content digest in `seseragi.lock` now covers the crate directory of each Rust provider artifact (`entry.crate`, without Cargo's `target/`), so a change to a provider's Rust source makes the lock stale (`SES-K0102`, spec 15.61).

## [0.62.65] - 2026-12-03

### Added

- The native runtime can wait for an operation that progresses outside its scheduler, such as a call to a native provider (spec 15.58): `native_external_effect` builds a cold effect from a start function, and the scheduler keeps other Fibers running while it polls the started `NativeExternalTask`, wakes on `NativeWaker::wake` from any thread, passes cancellation to the task once, and resumes only when the task reports its settled outcome. A start that fails or panics ends the effect with a defect.

## [0.62.64] - 2026-12-03

### Added

- Added the `seseragi-provider-abi` crate (version 1.0.0, the Rust Provider Runtime ABI v1 of spec 15.57–15.59): the closed `Value` enum with safe-integer `Int` and bit-preserving `Float`, `Outcome`, `ProviderError`, `Provider` registration with a Contract check, `Call` with a once-only cancellation hook and `Completer`, opaque `HandleToken`, and `Sink` / `Registration` for subscriptions, plus a `bridge` module that prepares a call so the runtime can cancel it while a worker blocks in the handler, keeps a call observable until the provider settles (late resource handles and late defects), turns panics (with their payloads), `ProviderError`, dropped completers, and duplicate completions into defects, and runs subscriptions within the consumer's demand, with a failure or defect taking priority over undelivered values. Generated native programs do not call providers through it yet.

## [0.62.63] - 2026-12-03

### Changed

- Native build metadata now records a provider receipt for every service `main` selects, in the spec 15.62 form: target `native-process`, backend family `rust` with `abiMajor`, the provider, the selection origin (`explicit`, `command-line`, `toolchain-default`, or `unique`), the service, its Contract version and digest, the provider's operations, and the requirement traces. The Clock receipt moves to the same form (target `native-process` instead of `native`, backend `rust` instead of `rust-native-clock-v1` / `rust-native-sleep-v1`).

## [0.62.62] - 2026-12-03

### Changed

- `seseragi lock update` now records a package's native provider selection (target `native-process`, backend `rust`) in `seseragi.lock`, and native builds reject a lock whose native selection differs with `SES-K0102`, as the TypeScript targets do (spec 15.62). The lock holds the root manifest's selections and the toolchain defaults; a build's `--provider` override is not part of it.

## [0.62.61] - 2026-12-03

### Changed

- Native builds now select providers through a native toolchain catalog (spec 15.55): the built-in hosts are `seseragi/runtime-native#…` providers (`backend.family = "rust"`, target `native-process`) and the toolchain defaults, and the root manifest's `[providers]` and `--provider service=identity` go through the same selection rules and `SES-K0201`–`SES-K0208` diagnostics as the TypeScript targets. A selection naming no native catalog provider, such as a TypeScript provider, is `provider.selection-unavailable`; a `--provider` that disagrees with the manifest is rejected. Provider manifests accept the Rust `entry` (`crate`, `export`). The built-in hosts behave as before.

## [0.62.60] - 2026-12-03

### Added

- Specified native providers (spec 15.54–15.62): the Rust Provider Runtime ABI v1 (`seseragi/provider-abi/rust`) with a stable logical `Value` enum, `Outcome` results, one-time completion, bridge defects for `ProviderError` and panics, cancellation, handles, and subscriptions; Rust provider manifests (`backend.family = "rust"`, `entry.crate` / `entry.export`, target `native-process`); the native toolchain catalog with built-in hosts as `seseragi/runtime-native#…` defaults; offline `path` builds with vendored crates; and native lock and receipt fields. Added the closed artifact `provider-rust-abi-schema-1/core/abi.json` and its conformance check.

## [0.62.59] - 2026-12-02

### Changed

- Optimized native runtime `std/decimal` (`crates/seseragi-native-runtime/src/runtime_decimal.rs`, `runtime_decimal_arithmetic.rs`) with `i128`/`u128` fast paths for decimal addition, subtraction, multiplication, and trailing-zero normalization, zero-allocation comparison for equal and `i128`-bounded scales, direct `usize`-scale formatting, exponent-free parsing fast paths, and `V::string` ownership transfer in `native_decimal_display`.

## [0.62.58] - 2026-12-02

### Changed

- Optimized TS runtime `std/decimal` (`runtime/ts/src/decimal.ts`) with a cached `POW10` table (`0..=38`), same-scale and single-side-scale arithmetic fast paths in `add`/`subtract`, numeric comparison fast paths in `compareDecimal` (avoiding `.toString()` and `.padEnd()` for equal and nearby scales), a reused `FLOAT64_VIEW` in `fromFloat`, `charCodeAt`-based decimal parsing without intermediate syntax objects, chunked trailing-zero normalization reusing `ZERO`, and allocation-free `gcd`.

## [0.62.57] - 2026-12-02

### Changed

- Optimized native runtime `std/web/html` SSR rendering (`crates/seseragi-native-runtime/src/runtime_html.rs`) with direct byte-slice HTML escaping (`native_html_escape_into`), lazy `BTreeSet` allocation only when custom attributes exist, zero-allocation attribute formatting directly into the output buffer, remaining-key early exit skipping redundant `BTreeMap::get` lookups, direct fallback rendering for `button`/`input` default types, and single-buffer `renderDocument` with `V::string` ownership transfer.

## [0.62.56] - 2026-12-02

### Changed

- Optimized TS runtime HTML SSR and DOM rendering (`runtime/ts/src/html.ts`) with single-pass `charCodeAt` HTML text/attribute escaping (returning unmodified strings directly when no escaping is needed), shared tree output buffers replacing per-node `children.map(...).join("")`, hoisted event/SVG attribute metadata arrays, lazy `usedNames` `Set` and `markers` allocation, and `switch (tagName)` dispatch.

## [0.62.55] - 2026-12-02

### Changed

- Optimized native runtime `std/text/unicode` normalization and scalar property queries (`crates/seseragi-native-runtime/src/runtime_unicode.rs`) with a zero-copy pure-ASCII fast path for `normalize` and `isNormalized`, code point range guards for decomposition, combining class (`0x0300..=0x1e94a`), and composition (`second < 0x0300`), in-place canonical ordering and composition, `V::string` ownership transfer, and removal of unused `GENERAL_CATEGORY` binary searches in `simpleCaseFold`, `isAlphabetic`, and `isWhitespace`.

## [0.62.54] - 2026-12-02

### Changed

- Optimized TS runtime Unicode normalization (`runtime/ts/src/unicode-normalization.ts`) and property lookups (`runtime/ts/src/unicode-properties.ts`) with a pure-ASCII identity fast path, `charCodeAt` surrogate-pair decoding, `combiningClass` range guard (`0x300..0x1e94a`), in-place canonical ordering (insertion sort for short runs, 256-bucket linear sort for long runs), in-place composition, and a lazy numeric-key `COMPOSITIONS` lookup map eliminating per-pair template string allocations.

## [0.62.53] - 2026-12-02

### Changed

- Optimized native runtime `std/text/grapheme` (`crates/seseragi-native-runtime/src/runtime_grapheme.rs`) UAX #29 extended grapheme cluster boundary scanning with a direct byte-level pure-ASCII fast path, inline ASCII scalar classification and printable-ASCII short-circuiting for mixed Unicode text, range guards for `INDIC_CONJUNCT_BREAK` and `EXTENDED_PICTOGRAPHIC`, direct callback traversal, and pre-allocated output buffers.

## [0.62.52] - 2026-12-02

### Changed

- On the TS target, `std/grapheme` (`runtime/ts/src/grapheme.ts`) now scans UTF-16 code units with `charCodeAt` + surrogate-pair decoding, fast-paths ASCII code points without Unicode table lookups, eliminates per-character `[...].includes(...)` temporary arrays in UAX #29 break checks, and avoids generator and `{ index, byte }` object allocations in `length`, `clusters`, `byteBoundaries`, `at`, and `slice` (#1524, #1353).

## [0.62.51] - 2026-12-02

### Changed

- On the native target, `std/array` and `std/list` ordering operations (`sort`, `sortBy`, `groupBy`) now fast-path cached primitive `Ord` dictionaries (`Int`, `String`, `Bool`, `Char`, `Unit`) directly without per-comparison curried closures or `Ordering` ADT allocations, sort `Vec<V>` directly for `sort` without duplicating values into `(value, key)` pairs, copy merge tails with `clone_from_slice`, and avoid per-element vector/closure allocations in `groupBy` (#1522, #816).

## [0.62.50] - 2026-12-02

### Changed

- On the TS target, `equality.ts`, `sequence.ts`, and `list.ts` now compare BMP non-surrogate string prefixes via `charCodeAt` in `compareStringScalars`, fast-path standard primitive `Ord` dictionaries (`intOrd`, `boolOrd`, `stringOrd`, `charOrd`) in `stableSort` and `stableSortBy` without per-comparison curried closures, sort parallel `(values, keys)` arrays directly in `stableSortBy` without `{ value, key }` wrapper objects or a trailing `.map()`, and avoid throwaway reversed `Cons` lists in `fromIterable`, `reduceRight`, `takeWhile`, `zipWith`, and `unzip` (#1520, #1353).

## [0.62.49] - 2026-12-02

### Changed

- On the native target, `std/regex` (`runtime_regex_engine.rs`, `runtime_regex.rs`) now specializes epsilon-closure `seen` tracking into a `Vec<u32>` generation table for counter-free patterns, a `Copy`-tuple `HashSet` for single-counter patterns, and a reusable `HashSet` for multi-counter patterns; reuses `stack`/`consuming`/`seeds` buffers across positions and matches; skips UTF-8 boundary array allocation for ASCII inputs; and pre-sizes output buffers with `V::string` (reusing the input `V::Text` when unmatched) in `replaceAll`, `replaceAllWith`, and `escape` (#1518, #816).

## [0.62.48] - 2026-12-02

### Changed

- On the TS target, `std/regex` (`runtime/ts/src/regex.ts`) now scans input scalars into a flat `Int32Array` (skipping UTF-16/UTF-8 boundary tables for ASCII inputs), uses a reusable `Uint32Array` generation table instead of per-position `Set<string>` and `threadStateKey` allocations for counter-free patterns, reuses internal `stack`/`consuming`/`seeds` buffers, removes redundant `Object.freeze` and empty-array allocations on private execution threads while keeping public return values frozen, and avoids constructing `publicMatch` objects or binary-searching byte boundaries in `split` and `replaceAll` (#1516, #1353).

## [0.62.47] - 2026-12-02

### Changed

- On the native target, `std/int::format`, `std/int::formatRadix`, `std/float::format`, `Show<Float>`, `Debug<Float>`, and JSON number formatting now format digits through stack buffers without intermediate `Vec`/`String`/`"0".repeat` allocations, wrap owned strings with `V::string`, and write directly into shared `Show`/`Debug`/`JSON` output buffers via `native_float_format_into` and `native_number_text_into` (#1514, #816).

## [0.62.46] - 2026-12-02

### Changed

- On the TS target, `hash.ts`, `persistent-index.ts`, and `map.ts` now fold safe-integer hashes without `BigInt` allocations, scan strings with `charCodeAt` + surrogate-pair decoding in `hashScalarSequence`, cache folded hash seeds per `Map` state, use 32-bit bitwise shifts in `persistent-index.ts` for 32-bit keys, inline single-entry hash buckets as numbers, fast-path standard primitive `Eq` dictionaries with direct `===`, avoid `Just` allocation in `containsKey`, and avoid redundant `Object.freeze` / object spread on private `Map` state and entry records (#1512, #1353).

## [0.62.45] - 2026-12-02

### Changed

- On the native target, `Map`, `Set`, and `JsonObject` now store single-entry hash buckets inline as `V::Int` (promoting to `V::Array` only on hash collision and demoting back on removal), dispatch cached primitive `Eq`/`Hash` dictionaries (`Int`, `String`, `Bool`, `Char`, `Unit`) directly without dictionary lookups or curried closures, skip `Eq` dictionary lookups on empty buckets, use an ASCII fast path in `std/string::Hash`, pre-size `keys`/`values`/`entries` buffers, and avoid per-element vector allocations in `Set` binary operations (#1510, #816).

## [0.62.44] - 2026-12-02

### Changed

- On the TS target, `std/bytes` Base64 and Hex codecs (`bytes-base64.ts`, `bytes-hex.ts`) now encode directly into pre-sized ASCII `Uint8Array` buffers decoded via a shared `TextDecoder`, decode directly via 128-byte `Int8Array` lookup tables without an upfront `utf8Length` scalar pass or intermediate `sextets` array (falling back to the UTF-8-aware validation path on invalid or non-ASCII inputs to preserve exact error variants and offsets), and avoid redundant `Uint8Array` copies when wrapping freshly decoded buffers (#1507, #1353).

## [0.62.43] - 2026-12-02

### Changed

- On the native target, `std/bytes` Base64 and Hex codecs (`base64.encode`, `base64.decode`, `hex.encode`, `hex.decode`) now use pre-sized output buffers, 256-byte const lookup tables, direct 4-byte Base64 block decoding without intermediate sextet allocations, and owned `V::string` wrapping while preserving exact error variants and offsets (#1505, #816).

## [0.62.42] - 2026-12-02

### Changed

- On the TS target, `std/json`'s `parse` and `stringify` now share a single `TextEncoder`, track parser paths in a mutable stack materialized only on `DuplicateJsonField`, scan whitespace/numbers/strings/escapes with `charCodeAt` and chunk slices instead of per-character RegExp and concatenation, and avoid intermediate `.map(...).join(",")` arrays (#1503, #1353).

## [0.62.41] - 2026-12-02

### Changed

- On the native target, `std/json`'s `parse` and `stringify` now construct duplicate-field error paths lazily from parser frames instead of allocating `JsonIndex`/`JsonField` nodes on every element and field, build `JsonObject` maps directly from validated unique entries without repeated `std/map::insert` dictionary dispatches, scan strings in byte slices, and wrap owned strings via `V::string` (#1501, #816).

## [0.62.40] - 2026-12-01

### Changed

- On the TS target, `std/text` casing (`toLower`, `toUpper`, `caseFold`) now uses a host-ICU-independent ASCII fast path, returns unchanged inputs directly, skips the Final_Sigma two-pass context scan when `Σ` (`U+03A3`) is absent, and avoids per-character string and array allocations; `stringFromPoints` also avoids intermediate chunk arrays for strings up to 1024 code points (#1499, #1353).

## [0.62.39] - 2026-12-01

### Changed

- On the native target, `std/text` casing (`toLower`, `toUpper`, `caseFold`) now uses ASCII fast paths and skips the Final_Sigma two-pass vector allocation when the input does not contain `Σ` (`U+03A3`), and `std/text` operations (`concat`, `join`, `replace`, `replaceAll`, `decodeUtf8Lossy`, `split`, `trim`, `trimStart`, `trimEnd`, `sliceScalars`, `lengthScalars`) now wrap owned strings via `V::string`, pre-size output buffers, and reuse the input `V::Text` node when the result is unchanged (#1496, #816).

## [0.62.38] - 2026-12-01

### Changed

- On the TS target, `copySubstring` now detaches short substrings (up to 256 UTF-16 code units) directly via `String.fromCharCode` instead of a UTF-8 encode/decode round-trip while keeping full detachment across chained slices, and `std/text`'s `lengthScalars`, `split`, `lines`, `words`, `trim`, `trimStart`, and `trimEnd` now scan UTF-16 code units directly with an ASCII whitespace fast path and backward end-trimming while retaining KMP matching for long separators (> 64 code units) (#1492, #1353).

## [0.62.37] - 2026-12-01

### Changed

- On the native target, standard `Show` and `Debug` dictionaries for primitives (`String`, `Int`, `Byte`, `Float`, `Char`, `Bool`, `Unit`, `BigInt`, `Decimal`) and containers (`Array`, `Tuple`, `List`) now write directly into a shared output `String` buffer and wrap it without extra cloning, avoiding per-element `String` and managed `V::Text` allocations while preserving the 128-level depth bound, evaluation order, defect unwinding, and cycle-collector edges (#1490, #816).

## [0.62.36] - 2026-12-01

### Changed

- On the TS target, `Show` and `Debug` dictionaries for primitives (`String`, `Int`, `BigInt`, `Float`, `Bool`, `Unit`, `Char`) and standard sequence containers (`Array`, `List`, `NonEmptyList`) now render compact output directly without allocating intermediate `RenderDocument` trees while preserving `displayDepthLimit` and `multiline`/`auto` document layouts (#1486, #1353).
- On the TS target, `std/text`'s `lengthBytes`, `contains`, `replace`, and `replaceAll` now avoid per-scalar string allocations and KMP setup for short needles (up to 64 UTF-16 code units) while retaining linear-time KMP matching for longer needles and substring detachment when shrinking large inputs (#1486, #1353).

## [0.62.35] - 2026-12-01

### Fixed

- On the TS target, a `std/websocket` client connection now closes on hosts whose WebSocket follows the WHATWG `close()`, such as Node and browsers, when its receive buffer overflows or the process shuts down (#1482). The provider closed with 1008 and 1001, which those hosts refuse with `InvalidAccessError`, so the connection stayed open; it now closes without a code there. Bun still receives 1008 and 1001.

## [0.62.34] - 2026-12-01

### Fixed

- On the TS target, writing `http.ResponseHead` in a type annotation, such as `fn head -> http.ResponseHead = …`, no longer stops the compiler with an internal error (`MissingTypeOutputSpecifier`) (#1480). A test now checks that every type a standard module exports has a runtime type to name in TypeScript output.

## [0.62.33] - 2026-12-01

### Added

- `std/websocket/server` now works on the native target (#1090). `listen` runs the handler of each connection in a Fiber of the server and closes the server when its scope ends, and `closeServer` stops accepting, closes the connections still open with 1001 "server shutdown" and waits for their handlers. The end of the scope that called `listen` closes the server the same way; only a cancelled program also cancels the handlers. Behaviour follows the TS target's Bun host: another path is refused with 404, a server with protocols refuses a request offering none of them with 400, a request that is not a WebSocket upgrade gets 426, and the protocol chosen is the server's first one the client offered. A handler that ends closes its connection with 1000 "handler completed", or 1011 "handler failed" when it did not succeed. A connection the server closed reports the close it sent, an unmasked client frame closes the connection with 1002 and reaches the handler as 1006, and a port in use fails with "Failed to start server. Is port N in use?".

## [0.62.32] - 2026-11-30

### Security

- The official VS Code extension is now packaged with `@vscode/vsce` 4, which no longer depends on `glob`, so the development dependencies no longer include GHSA-3g3m-2fjr-6pw4 (#1474). The VSIX contains the same files as before. Packaging needs Node 22 or later, and every CI job that packages a VSIX pins Node 24.22.1.

## [0.62.31] - 2026-11-30

### Security

- The official VS Code extension's development dependencies now resolve `qs` 6.17.1, which fixes GHSA-6pq8-jhm2-2vcw (#1474). Only the `qs` entry changes in the lock; `qs` is used by `@vscode/vsce` and is not part of the packaged VSIX.

## [0.62.30] - 2026-11-30

### Security

- The official VS Code extension's packaging tool `@vscode/vsce` now resolves `@azure/identity` 4.14.1, which uses the fixed `@azure/msal-node` 7, so the development dependencies no longer include GHSA-xcx6-jx8p-x3h5 (#971). Only the identity and MSAL packages and what they newly need change in the lock; the packaged VSIX contents do not depend on them.

## [0.62.29] - 2026-11-30

### Added

- The `std/websocket` client now works on the native target (#1089). `connect` opens a ws connection over the native HTTP connection layer and closes it with 1000 when its scope ends, and `messages`, `sendText`, `sendBytes`, `closeConnection`, `selectedProtocol`, `foldEvent` and the close and error accessors compile and run natively. Behaviour follows the TS target's Bun host: fragmented messages are joined and pings answered, a send waits only while more than 64 KiB is buffered, what arrives is handed to the program only while it waits, messages after `closeConnection` are dropped, a server close is answered with the same code and reason, a connection lost without a close ends with 1006, protocol violations fail with "WebSocket transport failed", and the receive buffer fails with `WebSocketBufferOverflow` and closes with 1008. wss needs TLS, which the native target does not support yet.

### Fixed

- On the TS target, a `std/websocket` `messages` Stream that fails, from a transport failure or a receive buffer overflow, now fails with its `WebSocketError` instead of ending the program with `Seseragi Defect: [object Object]`. Connections of `std/websocket/server` are covered too.

## [0.62.28] - 2026-11-30

### Fixed

- On the native target, a `do` block passed straight to an Effect control such as `effects.attempt`, `effects.recover` or `effects.mapError` no longer fails to compile with "Effect control canonical result mismatch" (#1471). The block's type now includes the requirements and failure of every statement, not only of its last one, so it matches the TS target.

## [0.62.27] - 2026-11-30

### Added

- `std/sse` now works on the native target (#1088). Every function compiles and runs natively: building and encoding events, `keepAlive`, decode limits, `withLastEventId`, `events` over an HTTP event stream, and `response` as a streaming `std/http/server` response. The parser matches the TS target's: a leading BOM is dropped once, a UTF-8 character split across chunks is held until it is complete, an invalid byte fails with `SseInvalidUtf8`, the decode limit counts the bytes of an event's lines and of the line still being read, and an incomplete final event is discarded at the end of the body. Failures from the HTTP stream stay in `Left` and parser failures are in `Right`, as on TS.
- On the native target, user code can build `std/http` `HttpEvent` values (`InformationalResponse`, `ResponseStarted`, `ResponseBodyChunk` and `ResponseTrailers`), as it already could on the TS target.

## [0.62.26] - 2026-11-30

### Added

- `std/http/server` now works on the native target (#1087). `listen`, `serveOnce` and `close` serve HTTP/1.1 from a built-in host, and every request and response function compiles and runs natively. As on the TS target, each request runs its handler in its own scope inside the server's scope: a whole response is written after the request's resources are released, a `streamResponse` body is written chunk by chunk before they are, closing the server cancels the requests still running and waits for their finalizers, and `serveOnce` answers the first request, then waits for it before closing. Request headers are listed as the TS target's Bun host lists them, and a request body over 8 MiB is refused with 413. A handler that ends in a Defect is answered with 500 and reported on stderr.

### Fixed

- The records that `std/http/server`'s `requestHeaders` and `header` return, and the headers that `std/sse`'s `response` takes, can now be used as `HttpHeader` records. Before, `entry.name` on a header from `requestHeaders`, or passing that Array where `Array<server.HttpHeader>` was written, failed to type-check.

## [0.62.25] - 2026-11-30

### Fixed

- On the TS target, partially applying a standard function that a provider implements, such as `http.withRequestHeader "x-a" "1"` or `multipart.appendText "name" "value"`, no longer ends in a Defect (#1464). The call now returns a function that waits for the remaining arguments, as on the native target, and a bare reference such as `let step: String -> String -> Request -> … = http.withRequestHeader` is curried. This covers the multi-argument functions of `std/http`, `std/http/server`, `std/http/multipart`, `std/sse`, `std/websocket`, `std/fs`, `std/path`, `std/random`, `std/web/navigation`, `std/web/storage` and `std/web/file`. Calls with every argument are unchanged.

## [0.62.24] - 2026-11-30

### Added

- The native target now runs `std/effect`'s `parallel`, `forEachParallel` and `traverseParallel`, and builds `Parallelism` values with `parallelism` and `unboundedParallelism` (#1070). As on the TS target, at most the given number of Fibers run at a time and start in input order, the results keep the input order, and a failure (the lowest input index when several end in the same turn) cancels the Fibers still running and waits for their finalizers. Each batch of Fibers starts in one scheduler turn, as on TS.

## [0.62.23] - 2026-11-29

### Added

- `std/http/multipart` now works on the native target (#1086). `empty`, `appendText`, `appendBytes`, `appendBody`, `contentType` and `body` compile and run natively, with the same boundary shape, part headers, separators and build errors as the TS target. A part's Body is opened only when the stream reaches it and is closed when the part ends.

## [0.62.22] - 2026-11-29

### Fixed

- Generated TypeScript no longer declares a `$ssrg$source` constant that nothing uses. Since 0.62.19, a self-recursive tail call that runs as a loop step has no source frame of its own; the frame is now removed from the TypeScript IR too, so `runtime_sources` lists only the frames the output declares and uses.
- A field that a `std/web/svg` tag does not declare, written in the record literal passed to that tag, such as `svg.rect { widht: 3.0 }`, now gets the `SES-L0101` warning with a spelling suggestion, as HTML tags already do (#1442). Before, such a field was dropped without any diagnostic. A record passed on through a variable or parameter is still accepted by width subtyping.

### Added

- SVG props now include `style`, which the renderers already wrote, `strokeDasharray` on every tag, and `fontSize`, `fontWeight` and `letterSpacing` on `svg.text` (#1442). The TS and native renderers write them as `stroke-dasharray`, `font-size`, `font-weight` and `letter-spacing`, so the labels and dashed lines that the `html-components` and `project-flow-app` examples already declared are now drawn.

## [0.62.21] - 2026-11-29

### Fixed

- Formatting the output of `seseragi format` again no longer changes it (#1458). A long one-line trait or instance body is laid out member by member, as a later run reads it, so a member is no longer broken between `match left` and its `{`. A long line is also split after a `;` that separates the items of a `do { }` block, and the line after it takes one level per delimiter still open. A `;` of an inline match nested in a split block no longer splits it, two closing type-argument angles (`Marker<Array<String>> {`) are no longer broken as an operator, and a conditional inside an inline match arm no longer breaks at `then` or `else`.

## [0.62.20] - 2026-11-29

### Fixed

- `seseragi format` no longer produces output that fails to parse (#1457). A comma between `where` constraints (`where Show<A>, Show<B>`) no longer makes the enclosing block, trait body or instance body look like a record, so its items keep their own lines instead of being joined into one. A long inline match body (`{ A -> ...; B -> ... }`) is no longer broken inside an arm, where a newline would start a new arm; it breaks only after its `;` separators.

## [0.62.19] - 2026-11-28

### Changed

- Generated TypeScript self-tail-recursive loops now reuse dedicated slot variables and a unique sentinel object (`===`) instead of allocating a computed-property marker object and argument tuple on every iteration, and omit the redundant outer `$ssrg$atSource` wrapper on direct non-effect self-tail steps while keeping inner operand source locations intact (#1455, #1353). Pure infallible runtime calls for `List` cons (`:`) and `Array` indexing (`values[i]`) also omit `$ssrg$atSource` wrappers.

## [0.62.18] - 2026-11-28

### Changed

- Updated `apps/playground/INFORMATION_ARCHITECTURE.md` to match the Playground and Tour v2 information architecture, including the three entry points (`Playground`, `Tour`, and `Search (⌘K)`), initial Playground states (`weather-advice`, `?example=<id>`, restored workspaces, `?source=`, and `New file`), the five-layer action model, pane ownership, shared settings, and responsive mobile layout (#1358, #1359).

## [0.62.17] - 2026-11-28

### Changed

- `seseragi format` now packs long callable signatures onto lines up to `line_width` instead of breaking before every top-level `->` once the signature overflows, and applies the same wrapping rule to bodyless `fn` declarations in `trait` and `foreign` blocks (#1448).

## [0.62.16] - 2026-11-28

### Fixed

- `seseragi format` now indents the arms of a `match` one level past the `match` keyword when the match starts on a wrapped line, such as after an arm's `->`, a lambda's `->`, an `else`, or a binding's `=` that broke for width (#1447). Before, the arms printed at the level of `match` itself, so a nested match looked like part of the outer one. The same applies to blocks, records and lists opened on a wrapped line: their contents sit one level past the line where they start, and the closer sits at that line's level. The affected samples and Tour lessons are reformatted.

## [0.62.15] - 2026-11-28

### Fixed

- The parser now reports `SES-P0001` (`parser.invalid-declaration-name`) at the alias position when a reserved keyword (such as `effect`, `type`, or `from`) or an invalid identifier is used as a namespace or named `import` alias, instead of silently dropping the alias and failing later in expressions (#1446).

## [0.62.14] - 2026-11-28

### Changed

- `seseragi format` keeps a chain of `&&` and `||` on one line when it fits there, instead of breaking before every operand once the enclosing line is too long (#1449). This applies to the right side of a binding after it moves to its own line, and to the condition of an `if`. A chain that does not fit still breaks before every operator. Pipelines, custom operators such as `>>=` and `<$>`, and the variants of a type keep one step per line once they break.

## [0.62.13] - 2026-11-28

### Fixed

- The standard library registry and parity conformance artifacts now include `std/time::durationBetween`, which #1431 added only to the reference artifact (#1443). Pull request CI now compares the standard library surfaces too, so a standard library change without its regenerated artifacts fails on the pull request instead of in the release gate. `docs/SCOPED_CHECKS.md` lists the same check and how to regenerate these artifacts.

## [0.62.12] - 2026-11-28

### Fixed

- Type checking now compares the payload type of one-way `MutableSignal<A>` to `Signal<A>` coercions via `SemanticTypeKey` instead of raw display `TypedType` equality, so a `MutableSignal` constructed from an imported module's constructor coerces cleanly when passed to `signals.map` (including functions returning `html.Html`), while reverse coercions and distinct same-named imported types remain rejected (#1429). Removed the workaround `let` annotation from `examples/samples/feature-composition`.

## [0.62.11] - 2026-11-28

### Changed

- In generated TypeScript, `==` and `!=` on `Int`, `Bool`, `String`, `Char` and `Unit`, and `<`, `<=`, `>` and `>=` on `Int`, now compile to JavaScript operators instead of calls through the standard `Eq` and `Ord` dictionaries (#1428). Results, evaluation order and defect locations are unchanged. User-defined and derived instances, and the order of `String` and `Char`, still go through their dictionaries. The left operand of `===` and `!==` carries a type assertion, such as `((x) as boolean) === false`, so strict TypeScript accepts comparisons of literals and narrowed values.

## [0.62.10] - 2026-11-27

### Changed

- The Playground example `feature-composition` is now a kitchen timer and recipe (#1379). Servings, the step checklist and the timer each own their Signal and are composed into one page; a step starts the timer through an action handed over by the page. The timer runs in a Fiber of its own and advances by the time measured with `std/clock` and `time.durationBetween`, so a browser that throttles a background tab does not make it run late. The example is split into modules with unit tests.
- `showcase-review.json` accepts `"approval": { "status": "pending" }` for a rebuilt Showcase that a person has not reviewed yet. A pending Showcase keeps no review evidence or audit screenshots; it becomes `approved` after the human review in `docs/SHOWCASE_QUALITY.md`.

## [0.62.9] - 2026-11-27

### Added

- `std/time` has `durationBetween earlier later`, which returns the `Duration` from one `Instant` to a later one (#1431). When `later` is before `earlier`, it returns `NegativeDuration` with the signed nanosecond difference; a difference outside the `Duration` range, or a negative one that does not fit in `Int`, returns `DurationOutsideRange`. The TypeScript runtime, native and the Playground return the same results. The spec now states that the standard Clock providers read `now` from the host's monotonic clock, so two `now` readings in one program never measure a negative duration.

## [0.62.8] - 2026-11-27

### Fixed

- HTML and SVG rendering on both the TS and native targets now rejects custom attributes whose names collide case-insensitively with typed props or internal renderer attributes on the same element, matching the `13-web-ui` specification (#1402).
- `html.parseWebUrl` and URL-valued `html.attribute` checks on the native target now validate internationalized domain names with the shared WHATWG/IDNA host rules and IDNA round-trip verification for Punycode labels, preserving the original URL spelling to match the TS target (#1402).

## [0.62.7] - 2026-11-27

### Added

- Tour: added an `Open in Playground` button in the code panel header that opens the current lesson or edited source in the Playground's free-writing mode via `?source=`, and added chapter-end links to 1–2 related Playground examples on the final lesson of each chapter (#1350).

## [0.62.6] - 2026-11-27

### Fixed

- On the TypeScript runtime, when `Stream.zip` or `Stream.merge` stops one side, a pull still pending on that side no longer resumes while its source is closing (#1336). The side is now cleaned up in the same order as on native: the pending pull is cancelled, the resources it acquired are released, the source is closed, and the resources acquired while opening a stream are released last, including a stream opened during a pull such as the inner stream of `flatMap`. Nested `zip`, `merge` and `buffer` follow the same order. The source closes in the context it was opened with, which is still live, so its close can run Effects; a failure from an `onCancel` cleanup that the stopped pull registered is reported instead of discarded. `StreamCursor.next` takes the pull's context as an optional argument.

## [0.62.5] - 2026-11-27

### Added

- Playground and Tour: added a `JA` / `EN` language switch in the top bar with URL path routing (`/`, `/tour/`, `/en/`, `/en/tour/`), English UI messages, `Japanese only` badges and untranslated notices with `lang="ja"` for untranslated content, and a one-time `English is available.` banner for non-Japanese browsers without automatic redirects (#1360).

## [0.62.4] - 2026-11-25

### Fixed

- On narrow and compact landscape screens in the Tour, clicking a Walkthrough line range button, `Show answer`, or `間違いの例をエディターで開く` now switches from the Lesson panel to the Code panel before focusing the editor (#1413).

## [0.62.3] - 2026-11-25

### Fixed

- Playground: the note "開いたときに自動で実行しました" now disappears when you switch to another example, open an example that does not run on its own, or clear the output. Opening `/?example=<id>` directly no longer runs the first example (weather-advice) before switching to the requested one (#1414).

## [0.62.2] - 2026-11-24

### Fixed

- Checked type-function dictionaries from public and structural type aliases are now accepted in program WASM builds, while unapplied type functions in public export signatures remain rejected with a positioned diagnostic (#863).
- Instance coherence now compares type-function sections structurally with slot-scope checks and full constructor arity, allowing provably disjoint type-function heads (such as `Int -> A` vs `A -> Int` or `Flip` vs `Pair`) while staying conservative when an applied higher-kinded variable could change an eta-reduced arity (#863).

## [0.62.1] - 2026-11-24

### Added

- Type aliases in `instance` heads now normalize requirement merges (`R & { ... }`) in `Effect` and `Stream` environment positions, reduce partially applied higher-kinded aliases (including opaque and higher-kinded nominal constructors) with kind-checked supplied arguments, and compare registered partial type-function heads for duplicates and coherence (#854).

## [0.62.0] - 2026-11-22

### Changed

- Minor version bump to mark the Playground v2 generational change introduced in `0.61.190` (redesigned Playground, Tour, Deep Dive, Search `⌘K`, Run timing, and network permission prompt). Existing Seseragi programs require no migration.

### Fixed

- A template string that starts with `[` and closes on the same line is an error at that `[`. The message explains that this spelling is a List literal, and shows how to embed the opening bracket, as in `${"["}${tag}]`. List literals and list patterns keep their existing spelling, including `[1, 2]`, `[]`, and `[head, ...tail]`.

## [0.61.190] - 2026-11-19

### Changed

- The Playground is rebuilt on the v2 design (#1358). The top bar keeps the `Playground` / `Tour` switch always visible and adds Search (`⌘K`), a theme switch (System, Light, Dark; the default follows the operating system) and More. Run sits on the flow between the code card and the output card, and the output card shows the outcome as a chip such as `✓ 18 ms` or `1 error`. The bottom bar shows the analysis state, `Saved in this browser`, Docs and GitHub.
- On a narrow screen the output is a sheet that peeks from the bottom and opens to 70% of the screen after Run, and Run floats at the bottom right. The editor and inputs stay at 16px so iOS does not zoom when they get focus.
- Search (`⌘K`) finds examples, Tour lessons, the API reference and settings in one list, with a scope switch and keyboard navigation. The Explorer, file tabs, dialogs, Guide and Input use the same v2 look, so no screen mixes the old and new designs.
- The Tour and the Deep Dive articles are rebuilt on the v2 design (#1359). The Tour uses the Playground's code, Run and output parts, shows the course map as Contents, and switches between Lesson and Code on a phone.
- The first visit opens the `天気のアドバイス` example, runs it once and points at the line to change. Below the output, Try next chips rewrite the code with a suggested change and run it. Turning Hints off in Settings stops the hint, the chips and the first run. Code restored from an earlier visit is not run automatically.
- A Run that would reach the network, such as a fetch or an external image, asks once per example before it does (#1371). The answer is remembered in this browser and can be changed in Settings. Until it is allowed, the Preview blocks those requests and the output says why.
- The run time on the output chip is the time `main` itself took. Tapping the chip opens Run timing, which lists the time of each step: Compile, starting the sandbox and the Worker, TypeScript, `main`, cleanup and messaging.
- A link clicked inside the Playground or Tour Preview now opens in a new tab (#1375). The Preview frame keeps its sandbox; a clicked `http:` or `https:` link is passed to the page around it, which checks the URL and opens it with `noopener` and `noreferrer`. A link to the Playground itself (`/` or `/tour/`) opens in the same tab. Relative and `#` links are still handled by the program, and links the program clicks by itself or already handled, and schemes such as `javascript:`, are not opened. Because a browser may block a new tab opened this way without saying so, the output briefly shows the link so it can be opened by hand.
- Every editor feature keeps working in its new place: the Explorer and file tabs, Guide, Format, Input, Console and Preview, full screen, diagnostics and hover, Interop and Convert bindings, and the API reference and Settings.
- The Discover examples are rewritten around real problems (#1374): `fizzbuzz`, `fibonacci-sequence`, `collections`, `newtypes`, `either-and-monad`, `stdin-greeting` and `project-greeting`, plus the new `expression-calculator` and `json-decode`. Each one solves one problem in its own words and has Try next chips.
- The Web Showcases are replaced or refreshed: `form-todo` is now a concert hall seat booking (#1378), `project-flow-app` is a travel planner with a route map, a schedule and a shared bill (#1380), and `seseragi-landing-page` highlights its code and has a refreshed page (#1377).

## [0.61.189] - 2026-11-19

### Fixed

- On the native target, HTML and SVG nodes stay trees until `renderToString` or `renderDocument` writes them, as on the TS target. A subtree used in several places is shared instead of copied, so building a large page that is never written stays small. A value a renderer checks, such as an attribute whose type a wider record left unchecked, fails when the page is written with the TS message, not when the node is built.
- `html.attribute` works on the native target, with the same name rules, reserved names and URL checks as on TS. Duplicate custom attribute names fail when the page is written.
- On the native target, an SVG or HTML child or attribute that is `()` is left out, a `Char` is text and a `Byte` is a number, as on TS.

## [0.61.188] - 2026-11-19

### Fixed

- The native target renders static `std/web/svg` scenes: `svg`, `g`, `rect`, `path`, `circle`, `line`, `polyline`, `polygon`, `text` and `toHtml`. They print the same HTML text as the TS target, with the same attribute order, number spelling and escaping, so the `html-components` sample, which draws its book covers with SVG, now runs natively too. A field the scene types do not define, such as `fontSize`, is left out on both targets. The binding targets such as `viewBoxTarget`, event handlers and `elementRef` need a browser DOM and are still refused when compiling for native.

## [0.61.187] - 2026-11-18

### Changed

- Three Playground Web samples are rebuilt (#1376). The trail planner (`interactive-app`) now uses Signal and `dom.run` instead of the Elm-style `dom.app`, keeps each trail's text and colors in one struct, marks the chosen trail with `aria-pressed`, and draws an SVG elevation profile instead of an external photo. `html-components` becomes a reading-notes shelf built from a struct array with one function component, named styles, and SVG book covers. None of the three loads an external image any more.
- `seseragi new web` creates the refreshed starter: named style functions, a struct update in `update`, a large count, and a hint on what to edit next, without the external photo. The labels `Count: N` and `Count one more` are unchanged.
- The Playground sample catalog now requires a minimal Signal and `dom.run` Web sample instead of a `dom.app` one.

## [0.61.186] - 2026-11-18

### Added

- `std/http` works on the native target (#1085): methods, statuses, URLs, headers, requests, body limits, responses, `errorMessage`, `sendBytes`, `sendEmpty` and `exchange`. The client speaks HTTP/1.1 on worker threads and matches the TS client on Content-Length and chunked bodies, 1xx responses, body limits, request Content-Length checks and the typed errors. `exchange` sends its request body chunk by chunk from its own Fiber while it reads the response, stops the body at a final response, and returns a body failure as `Left` and an HTTP failure as `Right`. Cancelling or closing an exchange closes its connection.
- On native, `https` URLs fail with `HttpTlsFailure` (#1340), and compressed response bodies fail with `HttpProtocolFailure` instead of being decompressed. A program WASM build refuses `std/http`, and a native build refuses a `seseragi.toml` that selects another HttpClient provider.

## [0.61.185] - 2026-11-18

### Changed

- Native programs do less work in three common patterns. Output, evaluation order, Defect positions and when values are released stay the same.
  - `show` and `debug` on an Array, Maybe, Range or List whose element types are all standard, such as `show [1, 2]`, build their display dictionary once per program instead of at every call. The TS target shares these dictionaries the same way, as it already did for tuples. A dictionary that involves a type parameter or a user instance is still built at each call.
  - `match values[i] { Just v -> ...; Nothing -> ... }` reads the element directly instead of building a `Just` and taking it apart. A branch that binds the whole `Maybe` still gets one.
  - A closure that captures up to three values takes one allocation instead of two, and copying or dropping a value does less work.

## [0.61.184] - 2026-11-18

### Fixed

- On Bun and Node, an `exchange` whose request body keeps producing chunks, including empty chunks, finishes when the server sends a final response before the body ends. The sender yields while it skips empty chunks, so the response is read and the request body is cancelled. A browser schedules that pause with a timer, so the same upload still finishes where `setImmediate` is absent.

## [0.61.183] - 2026-11-18

### Added

- The Playground, the Tour and the Deep Dive pages ship the foundation of the v2 design (#1350): design tokens for color, type, spacing, shape, shadow and motion in light and dark, the shared components that the new screens are built from, and a theme that follows the operating system unless a saved choice says otherwise. The saved choice is applied before the page is drawn, so it does not flash. The current screens look and work the same until they are rebuilt on these parts.
- Geist, Geist Mono and Noto Sans JP are served with the Playground instead of from a font service. Each font is split by character range, and a page loads only the ranges it uses. Their SIL Open Font License 1.1 texts are published under `fonts/`.

## [0.61.182] - 2026-11-18

### Changed

- A sample's `stdout.txt` is optional. The Playground no longer refuses a sample that is not interactive and has no expected output; when a sample has one, its output is still compared.
- `bun run check:sample` runs only the samples changed from the base branch and checks that each exits with 0 (and matches its `stdout.txt` when there is one). The sample metadata, the Discover catalog and the Playground manifest moved to `bun run check:sample-catalog`, and the Tour moved to `bun run check:tour`. The repository-wide check and the release gate still run every sample and build every Web sample.

## [0.61.181] - 2026-11-17

### Added

- Homebrew installs the CLI and the language server on macOS (Apple silicon and Intel) and Linux (x64): `brew install KentaroMorishita/seseragi/seseragi`, and `brew upgrade seseragi` updates it. Use the full name for the first install so Homebrew trusts the tap. Each release updates the formula in `KentaroMorishita/homebrew-seseragi` from the published checksums, after installing it on each of those systems.

### Changed

- `seseragi upgrade` recognizes a CLI installed with Homebrew and prints `brew upgrade seseragi` instead of replacing its files. Homebrew links the CLI from a `bin` that also holds `seseragi-lsp`, so `seseragi upgrade` used to treat it as an install-script location.

## [0.61.180] - 2026-11-17

### Fixed

- A requirement row `R & { clock: Clock }` keeps one `clock` field when `R` already requires `Clock`. The unresolved shorthand `with Clock` is the standard service `std/clock::Clock`. `effects.timeout`, `effects.timeoutFail`, `effects.retry`, and `effects.repeat` show that field once, including in a type error. A type parameter or local type that is only spelled `Clock` stays distinct, and two fields that share a name but have different types are still an error.

## [0.61.179] - 2026-11-17

### Fixed

- `seseragi test --target native` and `seseragi bench --target native` time out a case only when no Fiber can take a turn, as on the TS target, where a test's timer fires only after every runnable step has run. A body that never waits used to fail when its Effect steps took longer than its timeout, so a test with a zero or very short timeout failed now and then on a busy machine.

## [0.61.178] - 2026-11-17

### Fixed

- A local function with its own `where` can use the enclosing function's constraints, such as `show seed` inside `fn pair<B> value: B -> String where Show<B>` declared in `fn both<A> seed: A -> String where Show<A>`. It used to report `SES-T0201` ("no Show<A> instance matches") on every target, while the same body without its own `where` already worked. This also holds for calls to other constrained functions, operators, enclosing lambdas, `rec` groups, nested local functions, local `effect fn` and local functions inside instance methods. Writing the enclosing constraint again in the local `where` still works.

## [0.61.177] - 2026-11-17

### Fixed

- `streams.zip` stops as soon as one side ends or fails, on both the TS and the native target, and cancels the pull still waiting on the other side. It used to wait for that pull first, so a side that never produced another value, such as `streams.fromEffect (queues.take queue)` on an empty queue, kept `zip` from finishing after the other side had ended. Before stopping, `zip` also looks at the other side's outcome from the same scheduler turn: a failure wins over an end, and the left failure wins over the right one. Work that resumes after `yieldNow` belongs to a later turn.
- On the TS target, closing a `zip` or `merge` that is already closing now waits for the first close to finish. An outer `zip` used to finish before an inner one had closed its source, and lost a failure raised while closing it.

## [0.61.176] - 2026-11-17

### Fixed

- The native target accepts a generalized `let` whose type-parameter names match an enclosing function, such as `let p = tag` inside `fn outer<A>` when `tag` is declared as `fn tag<A> ... where Show<A>`. It prints the same text as the TS target. It used to stop with `SES-RUST-0001` ("unproven overlapping local type parameter scope"). A type parameter written by the programmer that shadows an enclosing one is still rejected as `SES-N0002`.

## [0.61.175] - 2026-11-17

### Added

- The native target runs `effects.service`, `effects.provide` and `effects.provideSome`. `provide` and `provideSome` replace the environment only while their inner Effect runs, a forked Fiber starts in its parent's environment, and a finalizer runs in the environment of its acquisition, as on the TS target. Programs, `seseragi test --target native` and native benchmarks start with the same services as on TS. Program WASM still refuses these operations.

### Fixed

- A Schedule made with `effects.schedule` runs. Its decide used to be called with both arguments at once on the TS target, so every retry or repeat with a user-made Schedule stopped with a Defect, and the native target refused to compile one.
- `ScheduleDecision` has no type parameter, as spec §10.11 states. Code that wrote `ScheduleDecision<A>` needs to drop the type argument.
- On the native target, `effects.attempt` around `effects.timeout` or `effects.timeoutFail` compiles when the source Effect already needs `Clock`.
- `seseragi test --target native` no longer times out a test before its body has started. On a busy machine, a test with a zero or very short timeout could fail even though its body finishes at once; on the TS target such a body always runs first.

## [0.61.174] - 2026-11-17

### Added

- The native target runs `std/queue` (`bounded`, `unbounded`, `offer`, `take`, `tryOffer`, `tryTake`, `size`, `close`) and `std/semaphore` (`make`, `acquire`, `release`, `withPermit`, `available`) and prints what the TS target prints. Waiting offers, takes and acquires resume in arrival order. A cancelled waiter leaves the queue without taking a value. `close` fails waiting takers, rejects later offers and still lets takers drain the values already queued. `withPermit` returns its permit on success, failure and cancellation. Program WASM still rejects these modules with `SES-RUST-0001`.
- The native target runs the rest of `std/stream`: `empty`, `fromIterable`, `zip`, `merge`, `bufferCapacity` and `buffer`. `zip` stops at the shorter source, `merge` emits values from both sources, and `buffer` keeps the order. When one source ends, fails or the consumer stops early, the other source is closed before the result is returned.

### Fixed

- The native target accepts an argument whose failure type is `Never` where a Stream operation expects another failure type, as in `streams.fromEffect (quiet ())` for a `Stream<{}, String, Int>`. It used to stop with `SES-RUST-0001` ("local callable type parameter mismatch").
- Generated TypeScript for a Stream that needs no environment, such as `streams.fromArray [1]` or `streams.empty` stored as `Stream<{}, Never, Int>`, and for a stored partial application such as `let fromList: List<Int> -> Stream<{}, Never, Int> = streams.fromIterable`, now type-checks under `strict`. The program behaved the same before; only `tsc` reported an error.

## [0.61.173] - 2026-11-16

### Added

- `seseragi upgrade --check` says whether a newer release exists, and `seseragi upgrade` installs it with the same install script as a first install, checking checksums. A CLI that the install script did not place, or one on Windows, is not replaced; the install command to run is printed instead.
- The language server answers inlay hints, document highlights, folding ranges, selection ranges, Go to Type Definition and Go to Implementations. Inlay hints show the inferred type of an unannotated `let`, lambda parameter or `do` bind, and the inferred `with` and `fails` of an `effect fn`, in the same text as hover. `seseragi.inlayHints.bindingTypes` and `seseragi.inlayHints.effectRows` turn each kind off. Folding and selection keep working while the file has errors. Go to Implementations jumps from a trait to its instances, and from a trait method call to the method of the instance its argument selects.

### Changed

- A standalone `.ssrg` file that uses `Clock`, `Random`, `HttpClient` or another service with a toolchain default provider now runs and builds without a package, on the TS and native targets. `examples/spec/lessons/29-temporal-effects.ssrg` runs as a single file. It used to stop with "requires a resolved provider ... use a package with provider configuration", or `SES-RUST-0001` asking for `--provider` on the native target. A service with no default provider now reports the `[providers]` setting to write in `seseragi.toml`. Spec §15.13 states this rule.

## [0.61.172] - 2026-11-16

### Fixed

- On the native target and in program WASM, `effects.yieldNow ()` resumes the calling Fiber only after every other runnable Fiber has reached a wait such as `deferred.await`, as on the TS target. A forked child that runs a few steps before printing used to be cut off, so `effects.interrupt` right after `yieldNow` could stop it before its output appeared on native but not on TS. A Fiber that never waits still lets the yielded Fiber resume after a bounded number of steps.

## [0.61.171] - 2026-11-15

### Changed

- `Show` and `Debug` put parentheses around a constructor payload that is itself a constructor application, a negative number or a Range, so the output reads back as the same value: `Just (Just Nothing)`, `Just (-5)`, `Circle (-1.0)`, `Left (InvalidIntDigit { offset: 1, radix: 10 })`, `Just (1..5)`. They used to print `Just Just Nothing` and `Just -5`, which read as a different expression. The outermost value, collection and tuple elements, record and struct fields, and struct values stay bare, so `show (Just 1)` is still `Just 1` and `show [Just 1, -5]` is unchanged. The TS and native targets print the same text. Text from a user-written instance is placed as it is. Programs that compare or parse this output need updating. Spec §4.9 and §9.11 state the rule.

## [0.61.170] - 2026-11-14

### Added

- `seseragi run <path> -- <arguments...>` passes every argument after `--` to the program, which reads them with `process.arguments ()`. This works for the process and native targets, and nothing after `--` is read as a seseragi option, not even `--help`. Spec §12.19 states this rule. `seseragi new cli` suggests `seseragi run . -- Alice`.

### Fixed

- A constructor argument whose other type argument only a later argument decides now type-checks, as in `test.equal (Right "ok") (parse input)` or `same (Left 1) (flip text)`. It used to report `SES-T0101` against the later argument, such as "expected Either<E, Int>, received Either<String, Int>". The `seseragi new cli` test now writes its expected values directly.

- `effects.timeout`, `effects.timeoutFail`, `effects.retry` and `effects.repeat` keep the requirements of the Effect they wrap and add `clock`, as spec §10 states. They used to keep only `clock`, so `effects.attempt (effects.timeout …)` around an Effect that needs `Console` reported a requirement mismatch, and the native target stopped with a canonical result mismatch.

## [0.61.169] - 2026-11-13

### Added

- `seseragi help`, `seseragi help <command>` and `--help` / `-h` on every command. `seseragi --help` lists the commands with a one-line summary; each command's page lists its arguments, options with their defaults, and examples. A mistyped command names the closest one, such as "did you mean `format`?".
- `seseragi format` takes several files, directories and packages, and with no path formats the package that contains the current directory. Directories skip `dist`, `node_modules`, `.seseragi`, `.git`, `.gitignore` entries and links. A file with a syntax error is reported and the others are still formatted. `--check` lists every file that needs formatting. `seseragi format -` reads standard input and writes the result to standard output.
- `seseragi new cli <path>` creates a command-line tool that reads its arguments, prints a greeting, and exits with status 1 on an empty name. It runs, tests and builds with `--target native` as created. Its files are `examples/templates/cli`. `seseragi new` without arguments lists the templates. `docs/GETTING_STARTED_CLI.md` walks through it.

## [0.61.168] - 2026-11-13

### Fixed

- The native target builds an empty collection whose element type nothing decides, such as `arrays.length []`, `lists.length (lists.empty ())`, `maps.size (maps.empty ())` or `sets.size (sets.empty ())`, and prints what the TS target prints. It used to stop with `SES-RUST-0001` ("unproven ... kind").
- On the native target, recursion that runs out of stack reports `Seseragi Defect: Maximum call stack size exceeded.` with a source position and exits with status 70, like the TS target, also inside a Fiber. It used to abort the process with status 134. The position is the declaration of the function that ran out of stack. Programs now run on a larger stack, so recursion about 10000 calls deep that used to abort finishes. Direct self tail calls still run in constant stack.

## [0.61.167] - 2026-11-13

### Added

- `seseragi new` creates `tests/app.ssrg`, a test that checks the starter's `update` without a screen, and its `seseragi.toml` sets `[test] target = "node"`, so `seseragi test` runs in a new project right away. The "Next:" hint lists `seseragi test`.

### Fixed

- `seseragi build` no longer refuses an output directory that holds only the API document from `seseragi doc`. It replaces the whole directory, so the document is gone after a build; run `seseragi doc` again. Spec §12 states this rule.
- The native target (`seseragi run|build|test --target native`) reports a type error the same way as the TS target, as `path:line:column: error[CODE]` with the source line, and reports code the target cannot compile (`SES-RUST-*`) at the declaration that needs it instead of as a bare `seseragi:` line.

## [0.61.166] - 2026-11-12

### Changed

- The spec examples are easier to read in Japanese. The lesson comments under `examples/spec/lessons`, the `examples/spec` READMEs and the coverage table explain each idea in plain words instead of untranslated terms. The coverage table now names each feature in Japanese and states what each status means; its fixture lists are unchanged.
- Spec §12.13 states the proven lint rules (`SES-L0301` to `SES-L0307`) and the advisory review policy in Japanese, like the rest of the chapter. The rules are unchanged.

## [0.61.165] - 2026-11-12

### Added

- `std/stream` exports `chunk size stream`, as spec §10.12 defines it, on the TS and native targets. It groups adjacent values into Arrays of `size`, keeps a shorter final group, and pulls only the values each group needs. A size that is not positive returns `Left (NonPositiveSize size)` before the stream starts. An upstream failure ends the stream without emitting the partial group; spec §10.12 now says so.
- The CLI and the LSP install with one command: `curl -fsSL https://github.com/KentaroMorishita/seseragi/releases/latest/download/install.sh | sh` on macOS and Linux, or `install.ps1` from the same place in PowerShell on Windows. The script checks the archive's checksum, refuses to install on a mismatch, and places both tools in `~/.seseragi/bin`. Running it again updates to the latest release; `SESERAGI_VERSION` picks a version. Every GitHub Release now carries both scripts, and the release workflow runs them on each platform before publishing.

### Fixed

- The formatter keeps explicit type arguments that start with a record type, such as `effects.defer<{}, E, Int>`, as an application. It used to space `<` and `>` as comparisons and break the source.
- The spec lessons and Playground examples under `examples/spec` are in the current formatter's layout, and `check:sample` checks that they stay so.

## [0.61.164] - 2026-11-12

### Added

- An unresolved name or module export suggests the closest name usable at that spot, such as ``Did you mean `println`?`` for `prinln` or `True` for `true`. The suggestion is also a fix, which the LSP offers as a quick fix. A missing export names its module, and when no export is close, another module that exports the name. The label now names the unresolved name instead of the declaration around it.
- A form written the way another language spells it says what to write in Seseragi, at the token that gives it away: a match guard with `if` (`when`), an or-pattern `1 | 2`, a variant with several payload types (a tuple), statements in an `effect fn` body `{ }` (`do { }`), an annotated expression `(value: Type)` (a `let` annotation) and `++` (`append` or a template). `if`, the variant payloads and the `{ }` body also carry a fix.

## [0.61.163] - 2026-11-12

0.61.162 was not released on its own; its changes ship in this version.

### Fixed

- A module-level `rec { fn ...; effect fn ... }` group parses, checks, runs and formats. Top-level functions were already mutually recursive without it, so the group only groups them: it takes no modifiers and its members are module-private. Spec §2.9 is reworded to say so; the rule is unchanged.
- An unannotated lambda wrapped in a constructor or a collection, as in `Just (\x -> x * 2) <*> Just 4`, takes its parameter type from the other side of the call instead of failing to infer.
- A `do` block over a transformer of a partly applied Effect, such as `MaybeT<Effect<R, E, _>, A>` in Lesson 20, now builds and runs on the native target too.

## [0.61.162] - 2026-11-11

### Fixed

- A self tail call in an `effect fn`, through `if`, `match` or a `let` block, no longer overflows the stack on deep recursion on the TS and native targets. The call is deferred to the Effect runtime instead of growing the stack.
- An unresolved type name is reported once, without the type errors that follow from it. When the name is exported by a module imported under a namespace, the label shows how to reach it, such as ``write `ui.MutableSignal` ``. Diagnostics are listed in source order.
- An argument that fails to resolve or check no longer also reports a missing `Show` or `Eq` instance for the call that takes it, as in `println`, `show` or a template string. Comparing `Float` with `==` or `<` says to use `ieeeEq` or `totalCompare` from `std/float`.

## [0.61.161] - 2026-11-11

### Fixed

- An impl method whose `self` or other parameter has no type annotation is reported at its declaration with `parser.function-annotations-required`. It used to be dropped silently, so callers failed with "no such field".
- `pure` in an `effect fn` body with no other expected type is the Effect, as in `do { x <- pure 1; ... }`.
- A `do` block over `Effect` or `Stream` takes statements that need fewer services or fail with `Never`, such as `effects.succeed` inside a `fn` that returns `Effect<{console: Console}, E, A>`, on the TS and native targets.
- A `do` block over a transformer of a partly applied Effect, such as `MaybeT<Effect<R, E, _>, A>` in Lesson 20, accepts the constructor written either way and no longer fails with "Do monad constructor mismatch" on the TS target. Native support is tracked separately.

## [0.61.160] - 2026-11-11

### Added

- Program WASM runs Effects that require Console (`with Console`). Such an export uses the host Effect ABI, and its plan takes the environment in `run({ console })`, in the same shape as on the TS target, so the runtime's `liveConsole` can be passed as is. WASM stops at each Console operation and the loader calls the given Console; `ConsoleError` crosses as `{kind, message}`. A Console call while acquiring a resource or inside its release is not interrupted by cancellation. Effects that require any other provider are refused before the build, as is Console used only by functions that no selected export's Effect requires.
- `seseragi dev` swaps a rebuilt program module in place when only its `program.wasm` changed, keeping the page and its UI state. The generated loader's `exports` then call the new instance. The old instance keeps running the callbacks and Effect plans it returned, and is disposed once none of them, no run and no host request remain. Any other change, or a failed swap, reloads the page as before.

### Changed

- A program WASM loader checks the module's embedded contract without the exports' source spans, which it now reads from the module. Editing only a function body no longer changes the generated loader or the Web bundle that includes it.

## [0.61.159] - 2026-11-10

### Added

- Program WASM accepts host functions with several source arguments, such as `request: (String -> String -> Effect<{}, E, R>)`; the host receives the arguments and then the `{signal}` context. It also accepts synchronous host functions, such as `measure: (String -> Int)`, which WASM calls in place through the `seseragi` import of the host function ABI, now `seseragi-program-wasm-host-effect-v3`. A synchronous host function that throws, returns a Promise or calls back into its own instance retires the instance with a `ProgramWasmDefect` naming the reason; other instances are unaffected.

### Fixed

- A constructor application passed before the argument that fixes its type, as in `deferreds.complete (Right 7) gate` or `take (Right 7) gate`, now type-checks. It used to keep its open type argument and fail with SES-T0101 or a wrong missing-instance error.
- A program WASM export at type arguments whose trait instance does not exist is reported at the exported function's declaration, naming the export, instead of at a binding that is in no file.

## [0.61.158] - 2026-11-10

### Added

- `seseragi build` and `seseragi dev` build a package's program WASM library through the new `wasm` project target, without `experimental`. Set `run.target = "wasm"` (or pass `--target wasm`) and select the functions of `run.entry` with `run.exports`, written as in `web.programs.<name>.exports`. `build` writes the same files as `experimental build-wasm` to `--out-dir`, taking the profile from `--profile` and then the manifest; `dev` rebuilds into `.seseragi/dev-wasm` as sources change; `run` refuses the target before compiling, since a library has no `main`. The LSP checks the selected exports like a `web.programs` entry.

### Changed

- A program WASM build gives the same `program.wasm` bytes for the same inputs. The compiler no longer embeds the name of its temporary build directory.

## [0.61.157] - 2026-11-10

### Added

- Program WASM runs Float power (`**` and `std/float.power`). The special values follow the ECMAScript table bit for bit, as on the TS target. Other results come from the same implementation as native on every host and stay within one ulp of the correctly rounded value; ECMAScript leaves them approximate, and JavaScriptCore can be far further off.
- Program WASM passes `FiberExit` in the TS target's shape, so an Effect export can return what `await` and `poll` report for a Fiber.

### Fixed

- A program WASM instance no longer keeps every host value it was given until it is disposed. A host value stays only while a returned callback, an Effect plan or a running Effect can still use it, and `ownership().hostValues` reports how many it holds.
- Program WASM accepts a data type nested in itself by hand any number of times, such as twenty levels of `Box<Box<...>>`. Only a type that uses itself with growing type arguments, which has no finite set of codecs, is refused.

## [0.61.156] - 2026-11-10

### Added

- Program WASM runs the pure standard APIs with the same results as the TS target: Map, Set, ranges, comprehensions, sorting, grouping, iterators and `reduceUntil`; Int checked and saturating arithmetic, Int and Float text conversion, and Float to Int rounding; the exact math functions (`sqrt` and the constants); the standard Show, Debug, Eq, Ord and Hash dictionaries and `deriving`; Functor, Applicative, Monad and Traversable for Array, List, Maybe, Either, NonEmptyList and Validation, including user instances and inherited supertraits; Monoid and Reducible folds such as `sum`, `combine` and `reduce`; Bytes, hex and base64, UTF-8 conversion and `sliceScalars`; `chunksOf`, `windows` and the standard error types; and JSON parsing, printing and derived codecs. The manifest and loader `capabilities` list each runtime area a program uses.
- Program WASM still refuses, at build time and with a position, the APIs whose results could differ from the TS target: Regex, Float `pow` and the math functions that round differently from JS `Math`, the Unicode and grapheme tables (the TS target follows the JS engine's Unicode version), and Effect, Stream, monad transformers and `forEach`.

## [0.61.155] - 2026-11-07

### Added

- Program WASM passes ADTs and structs over type parameters, such as `Box<A>` or a recursive `Tree<A>`. Values of a type parameter inside them come back as the same host values, and the declarations declare these types generic over the same parameters (`export type Box<A> = ...`).
- The providerless program WASM Effect ABI exports generic Effect functions. Their type parameters' values are held and returned as the same host values, as a success, a typed failure or through a returned callback. The host Effect ABI still refuses functions with type parameters.
- Program WASM exports constrained generic functions at fixed type arguments: `--export label<Int>`, and `labelColor=label<Color>` to export one function at several types. `web.programs.<name>.exports` takes the same forms. The type checker selects each trait instance as for a call in the source, and a type without the instance is the checker's diagnostic. Export names follow the source identifier rules, including Unicode names and a trailing `'`, and the added bindings never collide with the entry module's own names.

## [0.61.154] - 2026-11-07

### Added

- The providerless program WASM Effect ABI runs Fibers and Deferreds: `fork`, `await`, `poll`, `join`, `interrupt` and `yieldNow`, and the `std/deferred` operations. The root Effect runs as the root Fiber of the native scheduler, so cancelling it cancels its child Fibers and waits for their finalizers. A Deferred holds only closed data, and neither a Fiber nor a Deferred crosses the boundary.

### Changed

- The providerless program WASM Effect ABI is now `seseragi-program-wasm-effect-v3`. When every Fiber waits and nothing can wake one, a poll reports that the run is stalled; the loader stops polling and keeps the result pending until the host cancels the Effect or disposes the instance, as a TS Effect awaiting a Deferred nobody completes stays pending. A loader rejects a WASM built for the earlier ABI.
- A program WASM run still turns process signals, child processes, files, stdin and Clock sleeps into Defects, so it never reads a host clock. The host Effect ABI keeps one pending host request per run and refuses Fibers and Deferreds.

## [0.61.153] - 2026-11-07

### Added

- Program WASM passes newtypes and opaque types in the TS target's shape: a newtype as its tagged variant (its payload alone in the release profile, which erases the wrapper as the TS target does), an opaque ADT as its variants, and an opaque struct as its fields. `seseragi experimental build-wasm` takes `--profile`, and a web package builds its programs with its own profile. The declared type of an opaque struct is only a brand, so the host can keep and return it but cannot read or build it.
- Program WASM passes BigInt as a JS `bigint` and Decimal as the TS target's frozen `{coefficient, scale}`, and runs BigInt and Decimal operations with the same results as the TS target. Only the canonical Decimal form crosses the boundary, and both declared types are branded.
- The program WASM Effect ABIs run `Ref.update` and `Ref.modify` on private cells. The transform follows the same rules as other Effect bodies, so Int arithmetic in it is still refused.

## [0.61.152] - 2026-11-07

### Added

- Native runs `race`: both Effects run as Fibers, the first success or failure wins, and the loser is cancelled and its finalizers finish first. A tie in one scheduler turn picks the left side.
- Native runs `timeout` and `timeoutFail`, which race the source against a Clock sleep; the source wins a tie, including with a zero Duration.
- Native runs `schedule`, `recurs`, `spaced`, `whileInput`, `retry` and `repeat`. A retry ends at the first success, a repeat at the first failure, and a Defect is never retried. These operations need the native Clock selection, like `clock.sleep`.

## [0.61.151] - 2026-11-07

### Fixed

- Concurrent native builds that share a runtime build no longer fail to link with a missing runtime library. Cargo rewrites its copy of the library on every build, so programs now link a copy that is replaced atomically and only when its content changes.

## [0.61.150] - 2026-11-07

### Added

- Program WASM exports generic functions without trait constraints. A value of a type parameter crosses as the host value itself and comes back unchanged, as in the TS target, and the generated declarations bind each type parameter at the call that first receives it.
- A program WASM Defect is reported at its source location, in the same `file:line:column: Seseragi Defect: message` form as the TS target and native, with `kind: "defect"` and `location` on the `ProgramWasmDefect`. A trap without a Defect has `kind: "trap"`. Effect exports report the location of a typed failure (`location`) and of each Defect message (`locations`).

### Changed

- The program WASM Effect ABIs are now `seseragi-program-wasm-effect-v2` and `seseragi-program-wasm-host-effect-v2`, because their outcomes carry source locations. A loader rejects a WASM built for the earlier ABI instead of misreading it.

### Fixed

- Program WASM reports a type that nests itself with other type arguments as an unsupported public codec instead of overflowing the stack, and passes empty Arrays and Lists of a struct that contains itself.

## [0.61.149] - 2026-11-07

### Fixed

- Native builds select rustflags and the linker like Cargo when `build.rustflags` sets a `--cfg` that a `target.'cfg(..)'` table tests. The first `rustc --print cfg` now uses the rustflags chosen without the cfg tables, so a `cfg(not(..))` table no longer replaces the build rustflags.

### Changed

- Pull requests compare the committed compiler artifacts in `examples/spec/artifacts` (tokens, trees, diagnostics, interfaces, typed HIR, Core IR and TypeScript IR) with the current compiler. `seseragi-conformance` takes `--only=KIND,...` to run selected check kinds.

## [0.61.148] - 2026-11-07

### Added

- Program WASM public functions pass Arrays, Lists, closed records, structs and ADTs (including generic and recursive ADTs), Float and Char, in the same shape as the TS target. The generated declarations name each ADT, and inputs outside the checked shape are rejected before they reach WASM.
- Program WASM runs Int division, remainder, power and descending comparison, `std/text` String operations, `std/array` operations, the Array and List sequence operations, and the `std/maybe` and `std/either` operations that take no dictionary, with the same results as TS. A failing operation is a Defect, as in TS, and retires the instance.
- The program WASM manifest and loader list the standard runtime areas a program uses (`capabilities`).

## [0.61.147] - 2026-11-06

This release also ships the changes listed under 0.61.142 through 0.61.146, which were not published as separate releases.

### Fixed

- The TypeScript IR conformance artifact for the transformers example records the source location of its partial application (`partialOrigins`), which the compiler has emitted since 0.61.144.

## [0.61.146] - 2026-11-06

### Changed

- Native builds compile the runtime crate once and share it among programs that use the same build output directory, Rust version, build profile and Cargo settings. A new program compiles only its own code, and each generated project needs much less disk space. Shared runtime builds are kept in the `runtime/` directory of the native build output (`.seseragi/native-target/`, `$CARGO_TARGET_DIR/seseragi-native/` or the user cache on Windows).

## [0.61.145] - 2026-11-06

This release also ships the changes listed under 0.61.142, 0.61.143 and 0.61.144, which were not published as separate releases.

### Fixed

- On macOS, native executables no longer embed the package's absolute location: the linker's object file paths are relative to the Cargo target directory.

## [0.61.144] - 2026-11-06

### Fixed

- Type conversion, derived instances, comprehensions, Core lowering and TS output also report broken compiler facts as an internal compiler error (`SES-I0001`) at the failing declaration or expression instead of stopping the compiler.

## [0.61.143] - 2026-11-06

### Fixed

- When TS lowering of an expression, trait dictionary or instance is missing trait evidence or meets an unexpected shape, the compiler reports an internal compiler error (`SES-I0001`) at the failing expression instead of stopping. The Playground returns the same diagnostic instead of aborting.

## [0.61.142] - 2026-11-03

### Added

- The native target builds programs as Cargo projects with a cached runtime crate, and prepares the pinned Rust toolchain (1.97.1) automatically. `SESERAGI_NATIVE_TOOLCHAIN` overrides it and `SESERAGI_NATIVE_CACHE` sets the cache location.
- Native support for process arguments, environment and current directory; process signals with graceful shutdown; and child processes.
- Native file system support: exists, metadata, canonicalize, byte and chunk reads and writes, directory operations, moves, removal and temporary files; chunked, line and stream stdin reads.
- Native text and byte APIs: `std/text` length, scalar, trim, replaceAll, case conversion, UTF-8 encoding, Unicode normalization and classification, graphemes, `std/bytes`, and Base64, Base64URL and Hex conversions.
- Native `std/regex` compile, match, search, findAll, split and replace.
- Native time and randomness: `Clock.now` and the remaining Duration APIs, date and time creation, parsing and formatting, timezones with the bundled tzdb, `std/random` with the same sequences and seeds as TS, and `std/entropy`.
- Native `std/non-empty-list`, `std/transformer/maybe`, `std/transformer/either`, ReaderT, StateT and WriterT, Effect `attempt`, `fromMaybe` and `forEachUntil`, and `std/log`.
- `seseragi test --target native` and `seseragi benchmark --target native` run `std/test` suites and `std/benchmark` on the native target.
- Standard error types have the same Show and Eq instances on native and TS.
- The language server warns about features that are unavailable on the native and WASM targets.

### Fixed

- TS string literals are emitted with JSON escapes, so a NUL followed by a digit stays valid.
- Bindings named after TS reserved words, including `arguments`, are renamed safely, and the implicit unit argument can no longer shadow a global `unit`.
- Saved unary runtime effect functions, saved bare function references such as `logs.log`, a saved prelude `readLine`, and saved or partially applied non-empty-list functions keep working as function values on TS.
- Type parameter identity is kept through alias expansion, and the standard `Unit` identity through signatures and aliases.
- StateT `put` and `get` are inferred inside `do` blocks, queue element types are inferred from later uses, and re-exported queue functions stay callable.
- Local no-argument functions are returned as `Unit -> T`, structs can be constructed through a namespace such as `regex.RegexSpan`, and alias field origins resolve without a direct import.
- Empty list annotations import their element types in generated TS.
- TS standard functions accept their Unit argument; Duration projection overflow is an Int overflow defect; write close failures are reported as WriteFile errors; Node keeps running after a handled stderr write failure; and `main` failing with DurationError or BenchmarkFailure selects the right Show instance.
- `seseragi dev` rejects `process` target packages before binding a port.

## [0.61.141] - 2026-11-02

### Added

- TS programs report runtime defects with the original `.ssrg` file, line and column, using the same package-relative paths as the native target. Self-recursive tail calls stay stack-safe.
- A crash inside lowering is reported as an internal compiler error diagnostic (`SES-I0001`) instead of aborting the compiler.

### Changed

- The project crate's standard module definitions are split into one file per module.

## [0.61.140] - 2026-11-02

### Fixed

- Storing an `std/web/html` helper such as `html.style` without a type annotation no longer crashes the TS compiler; methodless standard instances lower to an empty dictionary.
- The TS `NonEmptyList` Ord dictionary now carries its Eq parent, so `==` works inside functions constrained only by `Ord`.
- Calls to constrained generic functions emit their inferred type arguments, so generated TS passes `tsc --strict` without callable casts.
- Saved `runCollect` and partially applied Stream functions such as `map` run correctly on the TS target.
- A type error inside a template interpolation `${...}` is reported as itself instead of `no Show<unknown> instance`, and no extra Show error follows.
- Native Decimal arithmetic reports host-limit overflow as a defect instead of aborting the process.

## [0.61.139] - 2026-11-02

### Fixed

- The Playground replaces its compiler worker after an internal compiler crash and reports it as an internal error, so later compiles never run on a stopped WASM instance. Ordinary compile errors keep the worker.

## [0.61.138] - 2026-11-01

### Added

- Build `std/web/html` natively: `style`, `img` and the remaining elements, attributes and SSR helpers the official samples use, with CSS declaration order and escaping matching the TS target. All 45 runnable HTML samples now produce the same output on both targets.

## [0.61.137] - 2026-11-01

### Added

- Native programs report runtime defects and unhandled failures that reach `main` with the original `.ssrg` file, line and column, and render unhandled user errors with their Show instance, matching the TS target's messages and exit codes.

## [0.61.136] - 2026-11-01

### Added

- `seseragi run`, `build` and `dev` accept `--target native`: `run` builds and starts the native executable, `build` writes `dist/program` (or `--out-dir`), and `dev` rebuilds into `.seseragi/dev` on every change. The entry function is resolved as the module's own symbol and reported with its position when missing.
- Partially apply, store and return constrained functions over higher-kinded types (Functor, Monad and similar) on the native target, including local and `do`-bound aliases.

### Fixed

- Programs that use no collections no longer bundle the unused standard Reducible dictionaries and persistent-index helpers into production builds.

## [0.61.135] - 2026-11-01

### Added

- Add the standard instances the native target was missing compared with the TS target: `==` for Array, List, Map, Set, Maybe and Either; Eq, Ord, Hash and the collection traits for NonEmptyList; Ord for Bool, String and Unit; Tuple comparison operators; and the `std/effect` Applicative.

### Fixed

- Reading an optional record field now produces TypeScript typed as `Maybe<T>`, so matching on it passes `tsc --strict`; record fields named like Object prototype members (such as `toString`) no longer break the generated types.

## [0.61.134] - 2026-11-01

### Added

- Pass the standard Show, Debug, Semigroup and Monoid dictionaries natively as values, so generic code with these constraints works with standard types.
- Build `std/stream` natively as lazy streams: elements are produced on demand, effects run in order, and large streams keep memory bounded.
- Build `std/validation` natively: `Valid` and `Invalid` construction, pattern matching and the standard instances.
- Match optional record fields with `{ id? }` and `{ id?: pattern }` patterns on both targets; the field binds as a `Maybe` and coverage checking accounts for absent fields.

### Fixed

- Array and List element types are now inferred from every element, so `Html<Action>` arrays and other generic elements type-check regardless of element order.

## [0.61.133] - 2026-11-01

### Added

- Build `std/signal` natively: `make`, `update`, `:=`, `*`, `map`, `combine`, `distinct`, `switchMap`, transactions and subscriptions, with the same notification order as the TS target and subscriptions released when their scope closes.
- Build Array and List comprehensions natively over any Iterable source, with guards, refutable patterns that skip non-matching elements, and bounded memory on large inputs.
- Build `do` natively for Either, Maybe, Array, List and user-defined monads; Nothing and Left stop the remaining steps.
- Pass the standard Functor, Applicative and Monad dictionaries natively, so generic code with these constraints, `<$>`, `<*>` and `>>=` works with standard types.
- Match fixed-length and rest Array patterns natively, including nested patterns and guards that fall through to the next arm.
- Add differential tests that generate programs and compare TS and native output for Int edge cases, Float formatting, Unicode text, ordering and Map/Set insertion order.

## [0.61.132] - 2026-10-31

### Fixed

- Partially applied Prelude collection functions now compile to typed curried TypeScript functions instead of failing the generated type check.
- Standard `Reducible` dictionaries on the TS target now expose their parent `Iterable`, so generic code that needs both constraints works with Array, List and Range.
- Polymorphic top-level values such as `let absent = Nothing` can be used at several types on the TS target; the generated TypeScript loads and type-checks.

### Changed

- The probe harnesses moved from `scripts/` to `scripts/probes/`.

## [0.61.131] - 2026-10-31

### Added

- Build record spread natively: later fields win, each spread source is evaluated once in order, and optional fields are copied only when present.
- Read optional record fields natively as `Just value` or `Nothing`, without flattening a field whose value is itself a `Maybe`.
- Build `..` and `..=` over Int natively as lazy Iterable and Reducible values with Show and Debug.
- Run Prelude `reduce`, `product`, `combine`, `any`, `all`, `unfold`, `next`, `readLine` and `fromEither` natively; `any` and `all` stop pulling once the result is decided.
- Build polymorphic top-level values natively, initialized once and used at every type.
- Build derived Eq, Ord, Hash, Show and Debug natively for ADTs, structs, newtypes and records, including members of standard error types such as `StdinError`.

## [0.61.130] - 2026-10-31

### Added

- Build recursive and mutually recursive local functions natively, including ones that capture surrounding variables; self tail calls run as loops.

## [0.61.129] - 2026-10-31

### Added

- Run Prelude `sum`, `forEach` and `join` natively through the selected Reducible, Iterable, Zero and Add instances, so effectful `for` loops over collections build natively.

## [0.61.128] - 2026-10-31

### Fixed

- Build inherent methods of generic structs and ADTs natively, including methods with their own type parameters, instead of failing with an invalid canonical symbol owner.

## [0.61.127] - 2026-10-30

### Added

- Run native Maybe and Either standard functions (mapLeft, mapRight, bimap, fold, swap, sequence, traverse) over Array, List and user-defined Traversable instances, preserving callback order and the first Left.

### Fixed

- Infer type arguments when a higher-kinded expected type is only partially known, without breaking Applicative chains such as `pure f <*> a <*> b`.
- Keep generated TypeScript strict-valid when Either-returning callbacks or saved partial applications are passed to constrained generic functions.
- Reference the host `globalThis.Error` in generated guards so a user-defined `Error` type cannot shadow it.

## [0.61.126] - 2026-10-30

### Added

- Run the remaining native Array operations, List filterMap/flatMap, stable Array/List sorting and grouping, general Iterable collection constructors and early-stopping reductions. Preserve immutable input, tie and insertion order, selected dictionaries, duplicate keys, strict source stages and scoped cleanup.
- Run persistent native Iterator unfold/next without evaluating a step eagerly or consuming the original cursor. Preserve saved generic functions, opaque package boundaries, bounded iteration state and reference tracing.

### Fixed

- Preserve checked Array element types in empty/append calls and resolve qualified opaque elements in public aliases through their selected import owners.
- Keep the declared source arity and runtime imports when saving, partially applying or returning Iterator functions in generated TypeScript.

## [0.61.125] - 2026-10-30

### Added

- Run native BigInt radix parsing/formatting, safe Int conversion, exact arithmetic, checked division/remainder/power and the standard Eq/Ord/Hash/Zero/One/Show/Debug dictionaries. Preserve canonical binary32 limbs, signed public hashes, truncation toward zero and dividend-signed remainders through saved generic methods, opaque packages and immutable Map/Set keys.
- Run native Decimal Context, precision and rounding getters, exact Add/Sub/Mul, Zero/One/Debug, checked exact or precision-based division and quantize. Preserve arbitrary coefficient/scale precision, six rounding modes, typed zero/nonterminating errors, saved partial stages, cold effects and scoped cleanup.
- Convert native Decimal to exact safe Int or nearest finite Float, and round exact Float bit values through an explicit Decimal Context. Preserve exact maximum-Float boundaries, signed underflow, nonfinite conversion errors and source evaluation before numeric failures.

### Fixed

- Preserve canonical owners when imported standard numeric aliases select operator instances, and infer arithmetic section operands from their checked supplied arguments while reusing the first argument analysis.
- Provide compile-time recursion headroom in generated Rust crates so long Effect sequences compile, retaining every source statement and its output.
- Verify previously admitted cbrt and BigInt hash sources as successful empty-PATH native emission while retaining the remaining unsupported target refusals.

## [0.61.124] - 2026-10-30

### Added

- Run native Decimal Eq, Ord and Hash dictionaries through saved, generic and imported methods, including Map/Set keys and all comparison operators. Keep normalized arbitrary-precision coefficients and scales, the public signed 32-bit limb hash, zero/sign ordering and virtual digit alignment without expanding huge scales. Preserve inherited Eq, opaque provider keys, cold partials, reference cycles and scoped cleanup. New program WASM Decimal admission remains outside this slice.
- Run native Array/List concat and text startsWith/endsWith through checked saved and generic source stages, preserving input order, Unicode boundaries, cold callbacks and scoped cleanup.
- Run native Set filter/map/union/intersection/difference/isSubsetOf/toList and Map filter/mapValues/upsert/mergeWith/mapKeysWith. Keep insertion order, first key representatives, immutable snapshots and selected output-key dictionaries. Preserve callback and Hash/Eq order, source seeds, reference cycles and cleanup after failures or defects. New program WASM collection admission remains outside this slice.
- Run typed JSON natively with primitive codec dictionaries, saved generic methods, encodeString/decodeString and the field, optionalField, index, array, record, oneOf, map and flatMap decoder combinators. Preserve exact Decimal and safe Int semantics, distinct syntax/domain errors and root-to-leaf paths.
- Compose native Array, List, Maybe, Either, Tuple, Map, Set and closed-record JSON codecs, including optional field absence, selected Eq/Hash dictionaries, duplicate-key representatives and insertion order.
- Derive native JSON codecs for named structs, transparent newtypes and tagged ADTs across generic, recursive, opaque and imported package boundaries. Construct child dictionaries lazily, preserve cold replay and scope finalizers, trace captured reference cycles and bound recursive codec/decoder frames. New program WASM admission remains outside this slice.
- Run native Int radix parsing, decimal/radix formatting and safe bounds, preserving canonical decimal spelling, first-error byte positions and saved source stages.
- Run native checked and saturating Int arithmetic, bounded integer powers, typed division/power errors and numeric helpers. Preserve exact safe-integer results, partial application and scoped cleanup after invalid clamp bounds.
- Run native Math constants and the remaining elementary functions, including atan2 and scaled hypot. Preserve signed zero, NaN/Infinity, portable finite tolerances and first-class binary functions across opaque package boundaries.

### Fixed

- Order Decimal zero before every positive value, including fractions below one and values with unbounded negative exponents. Keep negative zero and equivalent spellings equal, and retain the existing nonzero comparison order.
- Infer the element type of leading empty nested Array/List arguments from their later siblings before checking a generic call.
- Preserve checked later callback types when the first argument is also a callback, and insert dictionaries at the declared source boundary before applying a returned function. Validate imported native partials against declaration owners, remaining arguments, result types and dictionary identities.
- Expose DecodeError as its specified public struct and retain typed generic JSON dictionaries and checked source type arguments in generated TypeScript. Preserve inferred type arguments before the first curried stage of imported callable aliases over Prelude sums.
- Restore JSON fields such as __proto__ as ordinary own data properties while preserving object prototypes, optional absence and strict error ordering.
- Keep nested record types and following fields inside struct declarations, including their checked construction types and UTF-8 diagnostic ranges.
- Keep release-profile newtype construction from record, array and tuple literals strict-type-correct through the existing private-representation bridge, after checking the source payload and nominal boundary.
- Retain checked source function types for returned curried runtime references so raw generated TypeScript remains strict-type-correct without an outer annotation.

### Changed

- Cancel superseded Rust backend and portable DTS pull-request workflows automatically while retaining separate manual integration and canonical artifact runs.

## [0.61.118] - 2026-10-30

### Added

- Generate native Array and List `findIndex`, `takeWhile`, `dropWhile`, `last`, `init`, `zip`, `zipWith`, `unzip`, `chunksOf`, `windows` and `reduceRight` with checked canonical types, generic saved functions and source stages. Preserve short-circuit callback order, left/right zip elements, right folds, empty and singleton values and immutable inputs.
- Return canonical `NonPositiveSize` errors for nonpositive chunk/window sizes and expose the checked constructor. Keep strict results free of excluded Array edges or List prefixes/suffixes, captured callbacks, cold replay and scoped cleanup. New program WASM admission and SizeError Eq/Show dictionaries remain outside this slice.

## [0.61.117] - 2026-10-30

### Added

- Parse and stringify native JSON through the public Json, JsonPathSegment and JsonParseError constructors. Preserve exact Decimal numbers, insertion-order Map objects, UTF-8 syntax offsets, decoded duplicate field paths and Unicode surrogate validation. Use iterative parser and serializer frames, preserve cold saved functions and Ref cycles, and run scoped cleanup after typed failures or host-limit defects.
- Transform JSON through ordinary path packages and UTF-8 files, keeping existing output intact on syntax, duplicate field or decoding failures. Keep JsonEncode/JsonDecode dictionaries, decoder combinators and the new program WASM ABI outside this basic scope.

## [0.61.116] - 2026-10-30

### Added

- Generate native Set `empty`, `singleton`, `contains`, `insert`, `remove`, `toArray`, `size` and `isEmpty` with a distinct opaque identity over persistent Map storage. Preserve insertion order, original representatives, immutable snapshots, selected Eq/Hash evidence and saved generic source stages.
- Generate native Map `containsKey` and `entries`, retaining one selected hash lookup and correctly paired entries in insertion order.
- Parse and display exact arbitrary-precision Decimal values through `std/decimal.parse`, `fromInt` and the standard `Show` dictionary. Keep coefficients and signed scales exact without Float or fixed-width exponent conversion, precise UTF-8 parse errors, canonical zero and trailing-zero normalization. Preserve cold saved formatters and scoped cleanup when an expanded spelling exceeds host limits.

## [0.61.115] - 2026-10-29

### Added

- Generate native `Hash<Int/Bool/Char/String/Unit>` dictionaries with safe integer results, Unicode scalar FNV hashing and checked generic or saved method stages. Preserve existing user-defined Hash program WASM; the newly admitted primitive dictionaries remain explicitly refused there.
- Generate native Map `empty`, `singleton`, `get`, `insert`, `remove`, `keys`, `values`, `size` and `isEmpty`. Keep immutable snapshots, insertion order and selected generic Eq/Hash evidence in saved or partially applied functions. Share bounded persistent index paths and release removed entries without tombstones. Initialize the internal process seed from OS entropy or a checked signed 64-bit fixed seed before application code.
- Read and format arbitrary-precision native decimal integers through `std/big-int.parse`, `format` and `fromInt`, with distinct opaque storage, canonical sign/zero and precise UTF-8 parse errors.
- Generate native `std/array.filter`, `find`, `get`, `length`, `take` and `drop` with checked generic element identities, saved functions and partial applications. Preserve source order, short-circuit search, bounds and captured element lifetimes; keep new program WASM operations explicitly refused.
- Generate native `std/bytes.fromInts`, `toInts`, `get` and `toInt` with distinct immutable byte storage, first-error range checks and saved-buffer cleanup. Keep program WASM Bytes explicitly refused.
- Generate native `std/text.split`, `trim`, `contains` and literal `replace` with Unicode scalar boundaries, pinned White_Space, first-class functions and checked source stages.
- Generate native `std/math.sqrt`, `sin`, `cos` and `log`, preserving Float special values, signed zero and the specified representative tolerance. Keep new program WASM operations explicitly refused until their target proof is available.
- Transform comma-separated text through ordinary path packages and UTF-8 files, preserving inputs and existing outputs on parse or decoding failure, cold replay and scoped cleanup.

### Fixed

- Reject struct construction syntax for ADTs, newtypes, primitives and opaque aliases before generating an invalid record cast. Check struct aliases against their canonical owner, fixed and reordered type arguments and required fields. Preserve actual structs and explicit constructor applications to record payloads.
- Generate infix native Int `>` and `>=` after checking the canonical Ord, operand and Bool result types. Preserve left-to-right source evaluation and existing saved comparison functions.
- Format adjacent closing delimiters of nested parenthesized blocks at the correct depth in one pass, without changing source tokens or recovery scope.
- Preserve checked function, closed record and tuple alias constructors through instance selection, saved methods, nested invariant fields and renamed public reexports.
- Apply native constrained functions and primary methods one source stage at a time when their results are functions. Retain canonical primitive owners under same-named binders, strict argument order, cold cleanup and positioned refusal of unproved Core inputs.
- Keep namespace-qualified explicit type arguments valid and stable when formatting source.
- Stop the dev server before draining further queued requests or starting another watch/rebuild cycle after shutdown is requested. Preserve recovery from an invalid path dependency or manifest and the existing graceful-shutdown bound.

### Changed

- Reduce native allocation for short-lived ADT values by retaining canonical constructor tags and directly reclaiming childless final owners. Preserve shared graphs, borrowed Refs, cycles and scoped cleanup.
- Reuse proved List prefix cursors in TypeScript and native decisions while preserving short-circuit guards, one scrutinee evaluation, captured tails and binding snapshots.
- Lazily reuse closed standard tuple Show/Debug dictionaries after checking canonical types and child evidence. Keep first reads cold, preserve changing inputs and module ownership, and retain the existing path for user, generic and unproved factories.

## [0.61.112] - 2026-10-29

### Added

- Support native Int and Float powers through checked standard dictionaries and `std/float.power`. Preserve saved functions, source evaluation order, safe integer bounds, negative-exponent Defects, and Float special values.
- Transform UTF-8 exponent rows into power results from source files and ordinary path packages. Preserve inputs and existing outputs on failure, cold replay, and scoped cleanup after typed failures or arithmetic Defects.

### Fixed

- Keep Windows CLI compilation from overflowing the default main-thread stack on ordinary nested expressions in unoptimized builds.

## [0.61.111] - 2026-10-28

### Fixed

- Keep editor selections valid when replacing selected text, formatting source, or switching Tour lessons. Preserve undo/redo, multiple selections, diagnostic navigation and the existing selection decorations.

## [0.61.110] - 2026-10-28

### Added

- Support native Clock sleep through explicit CLI provider selection. Preserve cold replay, cancellation, masked finalizers, checked Duration identity and provider receipts while retaining ordinary TypeScript package locks.
- Represent transparent alias constructors that reorder, repeat or discard value-kind parameters. Preserve scoped slots, canonical owners, source arity and selected evidence across facades and saved methods.

### Fixed

- Retain the checked source stage of saved Clock operations and partial alias applications until their source arguments are supplied. Reject incompatible owners, kinds and unsupported program WASM admission before generation.

## [0.61.109] - 2026-10-27

### Added

- Preserve checked higher-kinded constructors in public data fields, patterns and opaque factory signatures in generated TypeScript, including imports through facades. Reject invalid constructor kinds even in unused annotations.
- Support native Bool and Unit equality and Bool negation, preserving canonical standard evidence, source evaluation order and resource cleanup.
- Retain deprecation metadata for declarations, selected members, namespaces and impl operators across imports, generated TypeScript, declarations and API documentation. Report positioned warnings through CLI lint and LSP while keeping ordinary compilation available.

### Fixed

- Keep generic impl binders aligned with generated instances and selected dictionaries. Resolve supported alias constructor sections with bound prefixes without changing source arity or evaluating arguments more than once.
- Infer required environments for anonymous deferred Effects and preserve canonical provider owners across explicit requirements. Keep local types and scoped binders distinct from standard primitives and providers.
- Require String arguments for prelude and imported Console print operations on TypeScript and native targets. Use explicit Show conversion when displaying other values.

## [0.61.108] - 2026-10-27

### Added

- Support native Int remainder through the existing checked arithmetic boundary. UTF-8 integer rows can be transformed into remainder rows in source programs and ordinary path packages, preserving signed truncation, saved operator stages, failure output retention and scoped cleanup after a zero-divisor Defect.
- Support native Float rounding and checked Int conversion for UTF-8 file transformations. Keep all six rounding modes, typed conversion failures, one-time evaluation and cleanup consistent with TypeScript, and preserve existing output when parsing or conversion fails.

### Fixed

- Preserve canonical imported ADT payload and alias owners in nested matches, and propagate the expected remaining function type into annotated Eq and Ord sections without changing dictionary selection or operand evaluation.
- Make PostgreSQL Provider bundle freshness independent of linked dependency paths while preserving executable text and rejecting stale code.
- Wait for native smoke processes and their stdio to close before bounded temporary-directory cleanup, retaining the original failure when cleanup also fails.
- Update compatible VSIX packaging dependencies for the fast-uri and undici advisories. The incompatible MSAL update remains tracked separately.

## [0.61.107] - 2026-10-27

### Fixed

- Preserve Bool, Int, String, Char and Unit operand types for primitive Eq methods in generated TypeScript. Direct, saved and partially applied comparisons of unequal literals now pass strict TypeScript checks while retaining canonical dictionaries and one-time left-to-right operand evaluation.

## [0.61.106] - 2026-10-27

### Added

- Parse decimal Float records in native UTF-8 file programs and ordinary path packages, writing the sum only after successful reads and parsing. Preserve the existing TypeScript grammar, UTF-8 error positions, signed zero, NaN and Infinity, cold failures, Defects and resource cleanup through the shared checked number-parse ABI.

## [0.61.105] - 2026-10-26

### Fixed

- Display standard IntParseError values on native and generated TypeScript, including saved Show methods and canonical error constructors. Keep local type owners distinct when a runtime annotation needs a fresh import name, while preserving cold failures, Defects and one finalizer with the original strict sources.

## [0.61.104] - 2026-10-26

### Added

- Support canonical decimal std/int.parse in experimental native programs. Read UTF-8 lines, sum safe Int values, and write another file only after successful validation. Keep typed parse failures, source evaluation order, cold replay and resource release consistent with the original strict TypeScript in both source files and normal path packages. Radix parsing and IntParseError Show remain outside this native slice.

## [0.61.103] - 2026-10-26

### Added

- Support checked std/text.lines and std/text.join in native programs. Read UTF-8 text, remove empty lines with the existing Array/List APIs, and write another file while preserving input and typed I/O failures. Keep Unicode line boundaries, source evaluation order and managed lifetimes consistent with TypeScript and standard Web program WASM.

## [0.61.102] - 2026-10-26

### Fixed

- Support checked String equality and inequality in native programs, including saved methods and partial application. Preserve source evaluation order and captured String lifetimes while comparing UTF-8 file content before writing a different file; verify the shared runtime through standard Web program WASM and its typed bridge.

## [0.61.101] - 2026-10-26

### Fixed

- Preserve checked primitive type identities through lambda capture inference and arithmetic result refinement when a local nominal type has the same display name. Keep nominal provider owners and scoped binders distinct while preserving cold replay, typed failure and finalizer order on native and TypeScript targets.

## [0.61.100] - 2026-10-26

### Fixed

- Annotate mutually recursive ordinary functions that return closed Effects so their generated TypeScript passes strict checks. Reuse canonical scoped type identities and runtime imports while preserving cold replay, typed failure and finalizer order on native and TypeScript targets. Generic and open-row Effect result schemes remain outside this bounded annotation rule.

## [0.61.99] - 2026-10-26

### Added

- Run stateful callbacks returned from cold program WASM Effects. Keep private closed-data Ref cells across typed host requests, independent factories and replay, while preserving typed failure, Defect, cancellation acknowledgements and masked LIFO finalizers. Standard Web packages can fetch a UTF-8 file through the original typed TypeScript bridge and retain successful results until the instance and its callback/host leases are released. Public Ref transport, callable cell payloads and general provider signatures remain unsupported.

## [0.61.98] - 2026-10-25

### Fixed

- Preserve checked type identities when inferred local lambdas return imported nominal values and are saved as callbacks. Keep primitive payloads distinct from same-named local types through aliases, nested results, patterns and dictionary selection, without relaxing canonical owner or scoped parameter checks. Verify cold Effect replay and finalizer completion on normal and Defect exits.

## [0.61.97] - 2026-10-25

### Fixed

- Analyze selected Web program modules alongside the UI entry in the LSP so editing an independent calculation module reports and clears its type errors. Preserve canonical package identities, overlays and UTF-8/UTF-16 diagnostic positions. Isolate missing or cyclic program roots without losing diagnostics from other modules, and resolve failed-root sources through the same validated filesystem boundary.

## [0.61.96] - 2026-10-25

### Fixed

- Apply checked function values returned by match, if, block, and lambda expressions without losing their parameter or result types. Preserve canonical nominal owners, one-time callee evaluation, curried argument stages, cold Effects, and finalizer cleanup on native and TypeScript targets. Report incompatible arguments and missing instances before creating output artifacts.

## [0.61.95] - 2026-10-25

### Added

- Run typed unary host Effect callbacks from experimental program WASM through a closed value codec. Preserve cold replay, typed failure and Defect channels, source argument stages, cancellation acknowledgements and masked LIFO cleanup. Standard Web builds and dev reload await resource release before disposing the old instance and callback references; general host/provider ABIs remain unsupported.

## [0.61.94] - 2026-10-25

### Fixed

- Preserve canonical imported ADT owners in inferred constructor results so namespace-only generic returned functions retain their required TypeScript imports. Check resolved owner and scoped argument identity in comparisons and monadic do while preserving strict evaluation, opaque boundaries, and dictionary frames.

## [0.61.93] - 2026-10-25

### Fixed

- Export first-order public type aliases in generated TypeScript and preserve their scoped type parameters. Carry checked nominal owners through facade aliases and factory signatures so opaque values keep their defining identity in TypeScript and native programs. Preserve type-only import initialization and opaque brand checks; higher-kinded alias projection remains unsupported.

## [0.61.92] - 2026-10-25

### Fixed

- Type generated process bootstrap callback parameters so original program modules and their entry pass strict TypeScript checks. Preserve initialization Defect diagnostics and exit 70 before main runs, including JSON diagnostic source lookup.

## [0.61.91] - 2026-10-25

### Fixed

- Execute native equality selected through canonical Ord constraints, including imported generic instances and renamed facade types. Preserve checked Eq parent dictionaries, source application stages, cold Effect replay and resource finalizers, and reject mismatched owners or dictionary arguments before emission.

## [0.61.90] - 2026-10-24

### Fixed

- Preserve nominal type and trait identities through renamed facade exports. Imported generic functions and returned closures now retain their checked provider dictionaries when a facade renames the type, the trait, or both, so native and TypeScript programs keep the same results and evaluation order.

## [0.61.89] - 2026-10-24

### Fixed

- Preserve the canonical identities of imported nominal types when they share a name with a built-in type. Native module and path-package Effects now retain their checked type providers through reexports, while TypeScript constructors and entry contracts keep the same owner, arity and resource behavior.

## [0.61.88] - 2026-10-24

### Fixed

- Preserve literal Unit as a checked succeed argument through Typed HIR and CoreIr. Native `succeed ()` now matches stored Unit values, including nominal and scoped Unit shadows, while retaining source arity, canonical result types, cold replay and resource finalizers. Keep the same Unit value in the existing providerless program-WASM Effect ABI.

## [0.61.87] - 2026-10-24

### Added

- Execute canonical Int division in native programs, including saved methods, partial applications and generic dictionaries. Preserve strict once-only source evaluation, truncate negative quotients toward zero, and complete masked resource finalizers before reporting division by zero as a Defect. Program-WASM division remains unsupported with a source-positioned diagnostic.

## [0.61.86] - 2026-10-24

### Fixed

- Preserve checked scalar generic type arguments when emitting ordinary calls and cold Effect factories. Local and imported generic Deferred factories now produce strict TypeScript with the selected success and failure types while retaining source argument evaluation and Effect replay behavior.

## [0.61.85] - 2026-10-24

### Fixed

- Preserve top-level declaration boundaries when formatting an inline trait with a bodyless method followed by an instance. Formatted source reparses, remains idempotent, and keeps the same native and TypeScript behavior.

## [0.61.84] - 2026-10-23

### Fixed

- Parse infix operands once and bound parser recursion, work and expression/pattern depth with source-range diagnostics. Retain each declaration overload signature once instead of keeping every previous prefix.
- Keep native execution directories private and owned through cleanup. Stage experimental Rust outputs before publication, reject destination aliases, and restore previous outputs if publication fails.
- Return native entry diagnostics for missing or malformed provider selections. Combine JSON compiler warnings and entry errors into one document while preserving warning display before normal execution.

## [0.61.83] - 2026-10-23

### Added

- Execute checked providerless cold Effects through a separate program-WASM ABI and generated TypeScript UI. Preserve source application stages and returned callbacks; distinguish success, typed failure, explicit Defect and cooperative cancellation. Await masked LIFO finalizers before publishing outcomes or completing asynchronous instance disposal. Unexpected traps retire the instance without claiming Rust unwinding. Host providers, Ref, host-input callbacks, generic public schemes and unproved expressions remain unsupported.
- Add the cold `std/effect.die` operation with an explicit Defect exit on native, TypeScript and the admitted program-WASM target. Recover and mapError continue to handle typed failures only.

### Fixed

- Annotate closed recursive ordinary functions returning Effects from their checked canonical types, including runtime import planning, so their normal generated TypeScript passes strict checking without casts or inferred placeholder types.
- Preserve the locked Effect package fixture's manifest, source and bridge bytes during Windows checkout.

## [0.61.82] - 2026-10-23

### Fixed

- Enforce HTTP response body limits while collecting chunks, cancel at the first overflow, and preserve ordinary browser POST uploads and Node Host headers.
- Decode native gzip, deflate and Brotli responses incrementally before applying small-response limits, while preserving content-encoded bytes in public `exchange`. Preserve fixed-length Node uploads and graceful `serveOnce` responses; join response cancellation and asynchronous stream cleanup on both hosts.
- Preserve Bun helper proxy routing and bypass settings while enforcing response limits, verify TLS at both proxy and destination, and release pending CONNECT tunnels. Connect to HTTPS IP literals without sending an invalid TLS server name.
- Update the pinned Bun toolchain to 1.4.4 for the Brotli decoder fix CVE-2026-111497. Generated JavaScript deployments must update their own Bun or Node runtime separately.
- Bound Node HTTP request bodies to 8 MiB by default, return 413 before dispatching oversized requests, and release interrupted uploads and stalled response streams during server shutdown.
- Bound Bun HTTP/1 response headers, trailers and chunk-size lines, and cap informational responses on both native hosts even with no consumer demand. Reject ambiguous or invalid response metadata. Preserve complete responses under backpressure, await in-flight upload cancellation on both hosts, and close Node transports even when cancellation fails.
- Isolate malformed Node WebSocket frames and upgrade URLs to the affected connection. Observe Node/Bun handler failures, release pending sends and receivers, and close listeners during provider shutdown.
- Accept null or undefined WebSocket send callback errors as success, preserving Node-provider text and binary echoes under Bun 1.4.4.

## [0.61.81] - 2026-10-23

### Added

- Rebuild selected pure program-WASM modules and the generated TypeScript UI through standard package dev/watch, including external path dependencies. Keep the last complete site and reload version after failed edits. Cancel the UI and finish its finalizers before closing remaining program owners and callbacks for full-page reload; also drain late instantiation. Preserve explicit disposal and trap retirement. UI state-preserving HMR, program-WASM source maps and the general Effect ABI remain unsupported.

### Fixed

- Pin each development reload client to the build version served with its HTML, so a newer version observed during startup still triggers an update.

## [0.61.80] - 2026-10-23

### Fixed

- Open shared Playground source in a separate saved workspace with empty stdin; preserve the preceding local workspace and restore edits to the shared copy after reload. Scope application Storage to each workspace or Tour lesson and persist its identity before Storage execution. Legacy shared application data is retained but is no longer exposed to preview programs.
- Block preview HTTP/WebSocket and external images until Tools → Network is enabled for the current code; reset permission when code changes and avoid loading HTML images while Text is selected. Keep popup and parent-navigation permissions disabled.
- Run non-DOM programs in a dedicated Worker with a 10-second deadline, restart unresponsive compiler Workers, and bound output and channel messages. Add cooperative computation guards for generated DOM code and refuse arbitrary foreign JavaScript with DOM in Preview; use the CLI only for projects you trust. These controls do not provide a strict browser heap quota or interrupt every native built-in operation.

## [0.61.78] - 2026-10-22

### Added

- Build explicitly selected pure program-WASM modules and a Seseragi TypeScript UI from one Web package. Generate typed loader imports, preserve package ownership and initialization, and include WASM assets and receipts in the normal artifact manifest. Publish the complete site together; keep the preceding artifact on compilation or bundling failure. Program-WASM watch/HMR and Effect ABI remain unsupported.

## [0.61.77] - 2026-10-22

### Fixed

- Update the CI Node.js 24 LTS runtime to 24.22.1 for the October 21, 2026 security fixes. Generated JavaScript deployments must update their own Node runtime separately.
- Validate dynamic scalar URL attributes and custom form action URLs using the same WebUrl policy as typed HTML props. Reject unsafe initial values and updates before DOM writes, preserve typed failure/cleanup behavior, and reject raw HTML via srcdoc.
- Evaluate Playground and Tour programs, foreign JavaScript, runtime services and interactive DOM inside an opaque sandbox iframe. Keep application Storage behind its namespaced, budgeted operation channel and Navigation inside private preview history.
- Validate the HTTP Host before serving development HTML, assets, source maps, reload metadata or build-failure pages. Read complete headers within fixed size/time limits and reject missing, duplicate or unrelated authorities while preserving explicit hosts, IPv4/IPv6 and loopback localhost.
- Update vulnerable Playground build dependencies and extension runtime/packaging dependencies within their existing version ranges. One upstream braces advisory remains in packaging tools because no fixed release is available.

## [0.61.76] - 2026-10-22

### Added

- `experimental build-wasm`で単相pure関数をprogram WASMへ生成する。checkedな公開型からUnit／Bool／Int／String、Tuple、標準Maybe／Eitherと返却関数のcodec、ES module loader・型宣言・build metadataを出力する。
- 返却callbackのstrong rootと明示detach、instance dispose、trap後のretireと再生成を扱う。source引数と返り値関数の適用段階を保ち、通常disposeはmanaged root0を検査する。型付きのdomain failureとEffect failureは分け、Effect／Ref／providerのWASM ABIは未対応。
- 別のSeseragi sourceから生成したTS UIで、呼出し・Either・callback解放・instance解放と再生成を試すsampleを追加する。assetの配置は明示的なsample assemblyで、標準build/watchへの統合は残る。
- checkedな完全関数型を使い、表現できる閉じた型のpure自己参照関数へTSの型注釈を出す。再帰の型推論によるTS7023を避け、generic・辞書・未知のnominal型へ型を補わない。

## [0.61.75] - 2026-10-22

### Added

- Execute native readTextUtf8 and writeTextUtf8 Effects on supervised file workers while other Fibers continue. Keep runtime values on the runtime thread, close owned files and join each worker before resuming the Effect. Cancellation waits for an in-flight OS call to return and checks between chunks; forced OS abort and external shutdown handling remain unsupported.

### Fixed

- Wait for masked lexical finalizers, late filesystem acquisition and pending handle operations before publishing TypeScript Fiber cancellation. Preserve cleanup defects and close owned handles after unavailable host operations drain.

## [0.61.74] - 2026-10-21

### Added

- Run structured Fiber and Deferred programs with the experimental native target. Suspend and resume cold Effects on a cooperative FIFO scheduler, detach cancelled waiters, and wait for child cleanup at scope exit. Preserve atomic resource registration, masked finalizers and traced continuation roots. Actual asynchronous host I/O and external shutdown handling remain unsupported.

### Fixed

- Preserve checked Deferred allocation payloads as TypeScript type arguments and accept source Unit arguments in Deferred.make and Effect.yieldNow runtime declarations. Generated programs pass strict checks without adding casts.

## [0.61.73] - 2026-10-21

### Added

- Execute UTF-8 file transformations with the experimental native target: portable Path operations, cold readTextUtf8 / writeTextUtf8 Effects, Replace / CreateNew / Append, typed filesystem and UTF-8 failures, and fromEither. Close owned file handles after success or failure and preserve primary I/O errors. Source files and linked path packages use the same checked contracts; explicit JavaScript filesystem provider selections are rejected before output. Async I/O, cancellation and the remaining filesystem API are still unsupported.

### Fixed

- Load selected provider exports in bundled process releases through compiler-generated data properties, preserving the provider loader's validation and accessor rejection. Accept Path.current's source Unit argument in its TypeScript runtime signature so generated calls pass strict type checking.

## [0.61.72] - 2026-10-21

### Fixed

- Retain checked parameter and result identities inside function values, including Show aliases and anonymous Unit callbacks in a function whose generic binder is named Unit. Preserve scoped binders, canonical owners and newly quantified let dictionaries through inference and substitution, keeping source application stages and returned functions distinct. Core and runtime ABIs remain unchanged; unproved callable schemes remain tracked in #887.

## [0.61.71] - 2026-10-21

### Fixed

- Preserve the canonical Prelude Unit source parameter of functions with omitted parameters when their own generic binder is named Unit. Keep generic returned functions and explicit source parameters distinct, including saved aliases and package interfaces. Retain source evaluation stages and dictionary scopes without changing the Core schema or runtime ABI. Remaining unproved Unit schemes stay tracked in #887.

## [0.61.70] - 2026-10-21

### Fixed

- Preserve the checked Prelude Unit identity when passing saved Unit values to trait methods whose own type parameter is named Unit. Reconcile canonical declaration types with the caller's resolved intrinsic representation, keeping lexical type parameters and same-named nominals distinct. Preserve source stages, returned functions, dictionary frames, Ref cycles, cold Effects and finalizers across local and package calls. Remaining Unit schemes stay tracked in #887.

## [0.61.69] - 2026-10-20

### Fixed

- Normalize an omitted trait method parameter to one anonymous Prelude Unit stage in checked call signatures and method declarations. Preserve returned functions, dictionary-only factories, actual provider source stages and scoped canonical Unit identity across saved values, cold Effects and resource lifetimes. Retain Unit provenance through inference, interface projection and TypeScript import planning without weakening native evidence guards. Preserve the checked Unit success type when `succeed` elides its literal argument, including imports into a scope with a nominal Unit. Remaining unproved application and dictionary schemes stay tracked in #887.

## [0.61.68] - 2026-10-20

### Fixed

- Include the anonymous Prelude Unit parameter when checking an instance method with omitted source parameters against its trait contract. Reject extra-Unit provider signatures before Core or TypeScript generation, including unused instances and imported traits. Preserve explicit Unit providers, canonical Unit identity, alpha-renamed higher-kinded binders, method constraints, and valid single-argument implementations returning functions. Remaining method application schemes stay tracked in #887.

## [0.61.67] - 2026-10-20

### Fixed

- Preserve the actual method stages when directly applying a checked source method with method-owned `where` constraints through a primary parameter dictionary. Obtain the validated method value before evaluating source arguments, keeping one-parameter implementations returning a function distinct from two-parameter implementations. Reuse canonical owner, kind and evidence-frame checks; retain operator source order, saved partials, returned closures, Ref cycles, cold Effects and finalizers. Unproved schemes and implicit Unit provider signature checks remain tracked in #887.

## [0.61.66] - 2026-10-20

### Fixed

- Preserve selected method stages when a saved source method has its own `where` constraints. Specialize primary and child dictionaries before exposing source arguments, using a private dictionary value entry while retaining the existing call entry. Check source declaration owners, binder kinds, complete method types and evidence frames independently in native generation. Keep `Never` separate from same-named nominal types and binders, and match constructor parameters by their recorded scope identity. Preserve captured and generalized aliases, returned closures, Ref cycles, cold Effects and finalizers. Remaining method application schemes stay tracked in #887.

## [0.61.65] - 2026-10-20

### Fixed

- Preserve the selected first method stage when a checked source method declares constructor-kind type parameters. Keep declaration binder kinds, captured and generalized dictionaries, aliases, fixed prefixes and returned functions distinct from source argument stages. Independently validate native method value kinds and constructor bindings, including child dictionaries, Ref cycles, cold Effects and finalizers. This covers declarations with source parameters and no method-owned constraints; remaining schemes stay tracked in #887.

## [0.61.64] - 2026-10-20

### Fixed

- Preserve selected method stages for checked source traits with constructor-kind parameters, value-kind method binders and no method-owned constraints. Capture available dictionaries or introduce generalized dictionary-only factories, including module and local alias chains, without delaying a supplied source argument. Validate canonical declaration owners, constructor slots and fixed prefixes, method binders and evidence frames independently in native generation. Keep one-parameter implementations returning a function distinct from two-parameter bodies, and preserve child dictionaries, Ref cycles, cold Effects and finalizers. Unproved method schemes remain tracked in #887.

## [0.61.63] - 2026-10-20

### Fixed

- Preserve canonical Ord `compare` values in captured and generalized lets and constrained module aliases. Apply the selected method's first source stage when creating a partial, while keeping a two-parameter body and an ordinary Unit function deferred until their source arguments are supplied. Validate the Ordering result, value-kind binders, provider identity and dictionary frame independently in the native backend; preserve saved closures, child dictionaries, Ref cycles and resource finalizers. Remaining method schemes stay tracked in #887.

## [0.61.62] - 2026-10-19

### Fixed

- Reject type parameters that shadow an enclosing declaration's parameter, as required by spec 2.11. Preserve sibling scopes and ordinary nominal/value shadowing; report unused invalid trait methods and nested functions before code generation.
- Retain checked source trait method declarations in shared Typed HIR and CoreIr. Use their canonical owner, ordered binders, kinds and complete signature to preserve selected method values from abstract primary dictionaries, including captured and generalized lets, constrained module aliases, saved partials, returned functions and child dictionaries. Validate native declaration membership and dictionary frames independently of call-site metadata; preserve resource lifetimes and the separate standard method ABI proofs. This slice covers value-kinded declaration parameters without method-owned constraints; unproved scopes and remaining method staging stay tracked in #887.

## [0.61.61] - 2026-10-19

### Fixed

- Preserve the actual selected method value in generalized Prelude Eq and arithmetic aliases. Introduce their dictionaries before source application, keep fresh let binders separate from enclosing parameters, and run the selected first stage when its first source argument is supplied. Preserve constrained module aliases and function-valued results using checked native substitutions and instantiated TS signatures. Validate factory frames, types, kinds, child evidence and stored closures; retain unproved signatures and broader method-parameter staging in #887.

## [0.61.60] - 2026-10-19

### Fixed

- Evaluate trait operator operands once in source order before passing their saved values in the selected method's ABI order. Preserve staged Functor/Applicative/Monad references, supplied partial arguments, method-owned dictionaries and returned functions in shared Core lowering. Check lexical and imported operator signatures by canonical owner, kind and scoped binder identity; keep unproved operator references rejected. Generalized method-reference staging remains tracked in #887.

## [0.61.59] - 2026-10-19

### Fixed

- Capture already available source dictionaries in monomorphic method aliases, so applying a saved Eq or arithmetic method runs its first source stage immediately. Preserve lexical binder and owner identity, generalized let dictionary introduction, selected child dictionaries and closure lifetimes; validate parameter method signatures in the native ABI. General method-parameter staging and source-order operator permutations remain tracked in #887.

## [0.61.58] - 2026-10-19

### Fixed

- Preserve the selected method value for closed monomorphic references, so applying a saved `add` or `eq` runs its first source stage immediately. Keep generalized dictionary introduction separate, materialize the required TypeScript dictionary imports, and verify native method owners, types, constructor kinds and returned-function stages. Generalized method-reference staging and source-order operator permutations remain tracked in #887.

## [0.61.57] - 2026-10-19

### Fixed

- Preserve the selected Eq method stage when saving equality and negated equality operator references. Run a native user Eq method’s first stage before evaluating the right operand, and retain checked Int Eq dictionaries, generic child evidence, saved closures, cold Effects and finalizers. Shared method-reference staging remains tracked in #887.

## [0.61.56] - 2026-10-19

### Fixed

- Evaluate supplied primitive trait-method arguments when a partial is created, and preserve the first stage of selected arithmetic operator references. Keep source argument types and selected dictionaries separate from returned functions. Support checked native Int Add/Sub/Mul and String Add dictionaries. Other operator-reference paths remain tracked in #887.

## [0.61.55] - 2026-10-19

### Changed

- Use Bun 1.4.3 for development, CI and release verification, with one `.bun-version` file shared by every workflow. Preserve locked dependency versions and the existing TypeScript checker. Require owned browser verification daemons and their child processes to exit after each run (#891).

### Fixed

- Abort cancelled Bun HTTP requests without returning a status-zero response or publishing an HTTP success. Preserve request cancellation, server shutdown and exactly-once resource finalizers on Bun 1.4.3 (#891).

## [0.61.54] - 2026-10-18

### Fixed

- Evaluate supplied comparison and uncurried standard-library partial arguments once at creation. Preserve the selected compare method stage and Ordering-to-Bool conversion, and support certified native Int Ord dictionaries and canonical Ord instances with their proved Eq parent. Other specialized operator ABI paths remain tracked in #887.

## [0.61.53] - 2026-10-18

### Fixed

- Evaluate supplied source arguments once when creating constrained partial applications of source-defined functions and methods. TypeScript retains the already applied prefix, and native local functions and constrained methods preserve the same strict evaluation, source arity, selected evidence, Ref captures, cold Effects and resource finalizers. Admit proved Maybe display partials through these paths; specialized comparison and standard-library staging remains tracked in #887.

## [0.61.52] - 2026-10-18

### Added

- Execute safe Array indexing in the Rust target using the checked canonical Array, Int and Maybe types. Evaluate the receiver and index once in source order, return Nothing outside the array, and retain selected functions, dictionaries, Refs and cold Effects after the container is dropped (#883).
- Execute standard Maybe Show and Debug with the selected child dictionary. Preserve nested display depth, skip the child for Nothing, and keep Defect and finalizer behavior (#883).

## [0.61.51] - 2026-10-18

### Fixed

- Preserve checked higher-kinded callable signatures when generating TypeScript for unconstrained calls and saved function references. Keep instantiated return types through imported functions, constructor prefixes, partial applications and returned closures without changing source arity, evidence or evaluation order (#875).

## [0.61.50] - 2026-10-18

### Added

- Execute instance methods with their own type-class constraints in the Rust target. Keep instance factory evidence separate from method evidence, validate instantiated canonical types and source arity, and preserve saved methods, partial calls, returned closures, imported providers, Ref captures and cold Effects (#872).

### Fixed

- Carry the checked method contract through Typed HIR and CoreIr so TypeScript passes method dictionaries after source parameters and before arguments to a returned function. Preserve deferred partial-call expressions, evaluation order, Defects and resource finalizers (#872).

## [0.61.49] - 2026-10-18

### Fixed

- Distinguish generalized let lambdas from named local function declarations in shared CoreIr. Keep a shadowing lambda's references in the preceding lexical scope on TypeScript, and reject unsupported native named-local recursion before it can resolve to an outer value. Keep calls through same-named parameters, local bindings and pattern bindings out of the TypeScript self-tail trampoline (#879).

### Added

- Execute nonrecursive constrained local functions and generalized lambdas in the Rust target with explicit dictionary stages. Preserve source arity, inherited evidence frames, canonical trait owners and checked constructor kinds across saved aliases, partial calls, returned closures and path packages. Keep Ref captures traceable, cold Effects and finalizers ordered, and enclosing self-tail calls stack safe. Reject recursive locals and unproved evidence or binder/staging shapes before output (#876).

## [0.61.48] - 2026-10-17

### Fixed

- Keep identity-checked generic substitutions when an imported alias return uses a different display name from its parameter. Preserve scoped binders and canonical child dictionary evidence through renamed, namespace and facade imports, including saved closures and rank-1 local lambdas. Continue rejecting distinct nominal owners, conflicting arguments and opaque representation access before generation (#873).

## [0.61.47] - 2026-10-17

### Added

- Use transparent wrapper aliases as trait instance constructors when a checked eta proof preserves every first-order parameter in order. Share the canonical owner across registration, method contracts, selected dictionaries and overlap checks, including fixed prefixes and imported alias chains. Preserve fully supplied alias value arguments in method contracts and diagnose unproved signatures even on unused instances. Keep unsupported reordered, repeated, erased and higher-kinded alias templates positioned and rejected before generation; general alias constructor support remains in progress (#854).

## [0.61.46] - 2026-10-17

### Fixed

- Distinguish proved instance overlap, proved disjointness and unsupported higher-kinded comparisons. Normalize constructor section slots for eta-equivalent heads such as `Box` and `Box<_>`, preserve canonical owners and standard functional dependencies across imported providers, and reject unproved combinations before generation with a positioned diagnostic. Keep single HKT instances and provably disjoint heads valid. General alias constructors and higher-order coherence remain in progress (#854).

## [0.61.45] - 2026-10-17

### Fixed

- Reject overlapping generic and concrete trait instances before code generation, including derived instances, imported dictionaries and standard functional dependencies. Compare canonical owners and scoped type parameters without changing selected evidence, source arity or evaluation order. Keep disjoint heads and repeated imports of the same provider valid. Higher-kinded constructor sections and unapplied alias constructors remain in progress (#854); generic impl parameter mapping is tracked in #867.

## [0.61.44] - 2026-10-17

### Fixed

- Normalize represented instance-head aliases by resolved type owner for registration, method contracts, dictionary selection and duplicate checks. Keep canonical nominal owners through renamed facade exports, and reuse checked source type imports when generating TypeScript. Reject orphan and erased or unrepresented instance heads before output. General generic/concrete overlap checking and unapplied alias constructors remain in progress (#854, #865).
- Make interface-only conformance artifact refresh resolve standard modules through the same driver path as the canonical checker.
- Validate type arguments and child evidence for native Show/Debug factories on ordinary calls as well as collection display. Preserve the selected language methods, source arity and resource lifetimes.

## [0.61.43] - 2026-10-17

### Fixed

- Keep top-level declarations and public visibility when a deprecated clause
  shares a line with the declaration or crosses comments and newlines. Share
  modifier boundaries across CST, surface parsing and validation, retain
  message/version/source metadata through inferred Effect exports and
  reexports, and diagnose invalid clauses before output or execution (#856).

- Reexport a merged type and its same-name constructor with one TypeScript
  specifier when the canonical binding and alias match. Retain both source
  namespaces and module initialization edges in the IR (#862).

## [0.61.42] - 2026-10-17

### Added

- Execute native Array Show and Debug with the selected element dictionary,
  including user, generic and higher-kinded instances, saved closures and
  closed partial calls across modules and path packages. Preserve element
  order, the shared display depth bound and Ref/Effect resource lifetimes.

### Fixed

- Match local instance heads using resolved nominal types and retain inferred
  Array evidence under type and parameter shadows, so a user type named Array
  cannot replace the standard literal-array display dictionary.
- Join DOM fixture worker exits independently from stderr collection. Preserve
  diagnostics in an owned file and bound shutdown, forced exit and startup
  cleanup, including an inherited stderr handle (#860).

## [0.61.41] - 2026-10-17

### Fixed

- Diagnose missing parameter or result annotations inside trait and instance
  methods before recovery can discard them. Validate canonical Prelude instance
  methods against their registered signatures, including required methods,
  higher-kinded parameters and nominal result types, so incomplete dictionaries
  cannot reach TypeScript or native code generation (#851).
- Run the VS Code product-test SDK with Node.js and a fresh private download
  cache. Preserve archive validation, the installed CLI/VSIX journey and failure
  receipts while avoiding Bun child-process pipe truncation (#824).

## [0.61.40] - 2026-10-16

### Added

- Execute the selected tuple Show and Debug dictionaries in native programs,
  including custom, generic and higher-kinded element instances, saved closures
  and closed partial calls. Preserve child evaluation order, the shared display
  depth bound and Ref/Effect resource lifetimes across modules and path packages.

### Fixed

- Respect an ADT's type parameter scope when generating TypeScript payloads
  and constructors, so higher-kinded parameters use the existing erased type
  representation and value parameters keep their own identity.

## [0.61.39] - 2026-10-16

### Fixed

- Emit one TypeScript import binding when several direct or reexport paths reach the same canonical value, method or operator. Preserve each module's initialization edge so private facade initializers still run and report Defects before the entry. Verify process builds on Bun and Node in both profiles (#847).

## [0.61.38] - 2026-10-16

### Improved

- Share checked scalar global-read facts between TypeScript and Rust self-tail loops. Closed monomorphic Int/Bool literal bindings can use scalar loop slots while keeping each original read, declaration and initializer in place. Preserve canonical package/module owners, lexical shadowing, source arity, selected evidence and failure order; unproved bindings keep the ordinary implementation (#843).

## [0.61.37] - 2026-10-16

### Added

- Initialize monomorphic native global values, structures, closures and cold synchronous Effect plans once in checked dependency / source order. Keep canonical imports, selected evidence and source arity, and retain global roots through scope finalizers before releasing dictionaries and Ref cycles. Reject unproved polymorphic value shapes before output (#839).

### Fixed

- Preserve source-import initialization order independently of type checking, and keep eager initializers and unused import edges during TypeScript application pruning so Defects cannot disappear. Use checked CoreIr summaries to preserve task-only foreign modules' lazy loading when imports use only types (#844).
- Preserve canonical identity when calling monomorphic imported function values, including namespace and renamed imports, in the shared frontend for both TypeScript and Rust (#839).
- Report TypeScript process application initialization failures as runtime Defects with exit 70 and text / JSON diagnostics, before entry or provider setup. Keep seed initialization order and literal dynamic imports for normal and bundled execution (#841).

## [0.61.36] - 2026-10-16

### Added

- Link checked multi-module projects and path dependency packages through the experimental Rust target without TypeScript output planning (#837). Preserve canonical symbols, imported dictionary owners, generic / HKT constraints, returned function stages and synchronous Effect / Ref lifetimes. Validate the existing project lock and reject private / opaque access and unsupported imported code before writing outputs. Top-level initialization, derived dictionaries, supertraits and remaining standard APIs continue separately under #812.

## [0.61.35] - 2026-10-16

### Added

- Execute persistent List literals, cons function values, checked prefix/rest patterns, selected Show / Debug dictionaries and bounded list operations through the experimental Rust target (#834). Share tails without copying, preserve Float / Char / String display and callback order, and trace List edges through Ref cycles and synchronous Effect scopes. Verify deep construction, traversal and destruction on a small native stack. Collection typeclass instances, comprehension and remaining list APIs remain outside this slice.

## [0.61.34] - 2026-10-16

### Added

- Execute binary64 Float values, selected arithmetic / Show / Debug / Zero / One evidence, deterministic comparison and classification APIs through the experimental Rust target. Preserve NaN, infinity, negative zero, reusable partials, and Float payloads in Ref / synchronous Effect scopes. Match canonical TypeScript display across decimal midpoints and exponent boundaries without a JavaScript runtime (#832). Power, parsing and rounding conversions remain outside this slice.

## [0.61.33] - 2026-10-16

### Fixed

- Accept the specified binary, octal and hexadecimal Int literal spellings through the shared frontend. Diagnose complete malformed numeric tokens and safe-range overflow, normalize equivalent signed patterns and typed integer values for both TypeScript and Rust, and preserve source spelling in the formatter (#826).

## [0.61.32] - 2026-10-16

### Added

- Execute Unicode scalar Char values through the experimental Rust target, including standard conversions, checked patterns, Eq / Ord / Show / Debug evidence, reusable closed Char partials and synchronous Ref / Effect payloads (#825). Verify the full scalar domain and compare generated TypeScript on Bun and Node.

### Fixed

- Type the web-file pending byte buffer to accept stream chunks in strict TypeScript consumers without changing emitted runtime behavior (#827).

## [0.61.31] - 2026-10-15

### Added

- Recognize checked scalar self-tail loops through shared typed CoreIr analysis. Generate TypeScript statement loops without per-step markers or argument arrays, and specialize private native helpers to Int / Bool while preserving curried calls, reusable partial applications, selected standard evidence and overflow evaluation order (#822). Record cross-backend boundary checks and measured results for the supported scalar kernel.

## [0.61.30] - 2026-10-15

### Added

- Add an experimental Rust backend from checked CoreIr, with `experimental emit-rust` and `experimental build-native` commands for standalone source generation and Bun-free native execution (#808). The synchronous slice supports cold Effects, typed failure/recovery, Ref, Console and resource scopes with cycle collection; async providers, package linking, foreign ABI and standard Wasm program output remain outside this slice (#810).
- Share source-arity, closed local evidence and free-variable analysis between backend implementations; use direct saturated calls, lazy dictionary sharing, explicit closure environments and iterative value destruction in the Rust target (#808). TypeScript performance probes and native ownership fixtures record the implementation boundaries without claiming full-language or cross-backend speed guarantees.
- Compile direct pure self tail calls to loops while preserving per-iteration closure snapshots, reusable partial applications, lexical shadowing and changing generic dictionaries (#811).

### Fixed

- Execute deeply deferred Effects through the TypeScript runtime's instruction loop, preserving coldness, replay and failure identity without relying on JavaScript engine tail-call support. Verify 100,000 deferred steps on Bun and Node (#808).
- Select the standard Show dictionary for canonical external ConsoleError and StdinError main contracts without accepting unrelated same-name user types (#819).
- Evaluate shadowed non-recursive let initializers in their outer scope in generated TypeScript, including closure captures and polymorphic bindings in pure, Effect and monad sequences (#820).
- Retain edits and manifest repairs made during a dev build as pending changes, so graph refresh cannot consume them before a successful rebuild (#821).

## [0.61.29] - 2026-10-13

### Fixed

- Prove match coverage for recursive types and large product domains without eagerly enumerating values, retain nested collection/product identity, and report bounded analysis limits instead of accepting unproved matches (#793).
- Accept signed integer and nested rest patterns, reject malformed patterns before compilation, and distinguish nominal `Bool` values from primitive Boolean predicates (#794, #803).
- Preserve primitive and nominal type identities through trait evidence selection so a same-name user type cannot replace a standard dictionary (#804).
- Check semantic argument identity even when display types match, rejecting primitive/nominal argument confusion before execution (#805).
- Preserve nominal primitive-spelling types in generated TypeScript annotations and constructors instead of rendering them as builtin scalar types (#806).
- Keep reusable tail-recursive partial functions and captured iteration closures independent while preserving constant-stack execution (#795).
- Revalidate generated semantic adapters against current policy and input evidence, and prevent declaration conversion from overwriting authored inputs (#796, #802).
- Resolve nested npm dependencies from their actual importer ancestry consistently with virtual browser resolution and Node ESM (#797).
- Cancel pending Playground and Tour preview preparation completely, restore Run after cancellation, and allow an explicit retry after transient WASM initialization failure (#798, #799).
- Serialize official extension LSP restarts, stop pending or rejected startup safely, retain the legacy migration gate, and accept workspace child names beginning with two dots (#800, #801).

## [0.61.28] - 2026-10-13

### Added

- Warn when every resolved use of a public `MutableSignal<A>` parameter is a direct canonical read, sharing the same evidence between CLI and LSP (#611). The warning suggests reviewing `Signal<A>` for the input contract and excludes writes, aliases, forwarding and closure captures; it does not automatically change public signatures or claim deep immutability.

### Fixed

- Keep the Playground editor height rule off its tooltip container, preventing an extra viewport of page height and unstable preview scroll during full-page browser captures.

## [0.61.27] - 2026-10-12

### Added

- Route declaration conversion through a portable, source-independent semantic graph with lexical generic relations, recursive identities, overloads, namespace ownership, strict schema validation and source provenance (#475, #476, #477).
- Preserve TypeScript constraints, projections, class identity and overload ownership, with bounded normalization and explicit reasons for unresolved meanings (#478–481).
- Generate separate checked JSON snapshot, nullable and tagged-union APIs from fresh explicit policies, without treating opaque or mutable host values as records (#482–484).
- Persist runtime artifact and ABI evidence, validate browser/Node/Bun package selection, and execute a pinned published npm package through normal generated imports in CLI and Playground (#485–487, #490).
- Report interpreted and projected compatibility separately; verify semantic and pinned npm corpora and show navigable meaning, policies and provenance in Inspector (#488, #489, #491).
- Reuse the common graph and projector from a bounded JSON Schema frontend with no TypeScript frontend in its production dependencies (#492).
- Share evidence-backed lint diagnostics between the official CLI and LSP for unused imports/private declarations, discarded effects/subscriptions and unreachable literal-Boolean branches (#611).

### Fixed

- Reject malformed expression bodies before compilation while retaining useful linked editor queries and original parser diagnostics during incomplete edits (#783).
- Preserve the returned-function boundary of JSON decoder factories (#784).
- Emit persistent process runtime and generated modules as executable JavaScript for Node and Bun, preserving lazy imports, composed source maps and truthful artifact measurements (#785).
- Retain generic foreign binders and opaque type arguments, selecting checked primitive codecs for concrete calls and rejecting unresolved forwarding (#786).
- Preserve `__proto__` as an ordinary record field, including generated checked JSON APIs (#787).
- Stage the declared relative host import closure for standalone run and process builds, preserving lazy failures, host package scope and relocatable artifacts (#788).
- Retain preferred Playground pane sizes across temporary narrow or short viewports, while keeping explicit resize controls and persistence clamped to the current layout (#790).
- Reject modified generated bindings and imports of retained outputs whose entry or projection policy has been removed (#476).
- Produce canonical Linux WASM before updating PR artifacts while keeping normal PR freshness verification strict.

## [0.61.26] - 2026-10-12

### Fixed

- Keep Playground and Tour editing responsive by running compiler work in a Web Worker and retaining only the latest pending live analysis.
- Defer the Playground Reference catalog's highlighted cards until it is opened, and release them when it closes.
- Give editor diagnostic popups an opaque background when they share a tooltip with type information.

## [0.61.25] - 2026-10-08

### Fixed

- Give Web UI regression samples and viewports independent browser contexts and timeout budgets while preserving all visual baselines and assertions.

## [0.61.24] - 2026-10-08

### Added

- Inspect Playground declaration inputs beside read-only generated bindings, conversion reports and navigable diagnostics; invalidate stale inspections when external inputs change (#473).

## [0.61.23] - 2026-10-08

### Added

- Import converted Playground bindings through ordinary `gen/*` modules, sharing generated identities across compilation and analysis, diagnosing collisions, and replacing or invalidating stale generated artifacts across edits and reloads (#472).

## [0.61.22] - 2026-10-07

### Added

- Edit, persist and convert TypeScript declarations, binding settings and host metadata as Playground workspace files, using the shared portable converter and rejecting stale conversion responses (#470, #471).

## [0.61.21] - 2026-10-05

### Fixed

- Apply function-valued record fields directly, including nested, generic, lexical, and partially applied calls (#741).
- Diagnose source/generated module identity collisions and imports before the generated root exists instead of panicking (#742, #743).
- Plan imported types used by foreign parameters, results, values, and nested namespaces, including generated DTS bindings (#744).

## [0.61.20] - 2026-10-02

### Fixed

- Infer and generalize non-recursive let lambdas with captured-environment and trait constraints, preserving rank-1 and monomorphic recursion rules (#683).
- Preserve constrained callable aliases and their dictionary evidence across top-level, block, Effect, and monadic bindings (#738).
- Reject unresolved polymorphic callable storage before emitting TypeScript with free type variables, and honor explicit type arguments on callable values (#739).
- Diagnose invalid or reserved declaration names, missing ordinary-function and public-let annotations, and expressions at module top level even when declarations are unused; preserve record types in instance and impl headers (#679, #709).
- Round Float HalfUp correctly at binary64 boundaries without rounding an intermediate addition, with native and WASM execution regressions (#715).

### Documentation

- Add Japanese/English examples for eleven existing byte inspection and chunk composition APIs, with checked TypeScript comparisons and explicit constructor/range explanations.
- Replace obsolete let-lambda inference and missing-annotation notes with the verified 0.61.20 behavior.
- Define source-neutral semantic interop responsibilities and failure boundaries (#474).
- Document Signal read snapshots, sequential-read interleaving, transaction publication, and measured composition costs (#610).
- Select the measured release profile for complete Docs regression builds and update browser checks for the current verified examples (#706, #740).
- Prepare the first-reader review procedure and record the requested simulated TypeScript-reader review separately from actual reader feedback (#702).

## [0.61.19] - 2026-09-30

### Fixed

- Enforce invariant collection and nominal type arguments, invariant record fields and Effect/Stream payloads while preserving explicit capability widening and direct record-width conversion.
- Preserve qualified public namespace re-exports alongside named and aliased exports, without duplicate TypeScript exports or collisions with underscore names.
- Replace the corresponding English/Japanese reference limitations with verified examples and a rejected invariant-assignment example.
- Rewrite 24 Japanese reference explanations around concrete examples and reader-facing terminology, with matching related-link labels.

## [0.61.18] - 2026-09-27

### Fixed

- #660 v0.61.17で更新漏れしていたbrowser multipart fixtureのprovider lockを同期し、canonical release gateを復旧

## [0.61.17] - 2026-09-27

### Fixed

- #658 Docsのコード文字サイズとsyntax highlightをPlaygroundの正規themeへ統一し、静的highlightでも演算子と組み込み型の分類を保持

## [0.61.16] - 2026-09-25

### Fixed

- #622 sample CLI timeoutで所有するprocess tree全体を停止し、存在しないlint pathの誤ったpackage fallback、CLI/LSP診断parityの検証漏れ、formatter並列testの一時directory衝突を修正

## [0.61.15] - 2026-09-25

### Changed

- #620 公式lintの未使用局所binding診断をLSPにも公開し、CLIと同じ解析・診断順序で編集中の更新に追従

## [0.61.14] - 2026-09-24

### Added

- #616 公式 `seseragi lint` の最小sliceを追加。linked analysisに基づく未使用局所binding診断、text/JSON出力、明示的な `--deny-warnings` に対応

## [0.61.13] - 2026-09-24

### Changed

- #614 `std/log`の明示的な操作相関と安全なエラー表示の責務を仕様化し、並行Fiber・型付き失敗を含む正規fixtureで検証

## [0.61.12] - 2026-09-23

### Changed

- #604 Web UI q0: `ElementRef`、型付きbinding target、細粒度更新、keyed region、pointer event control、DOM traceを一つの明示的なscene更新モデルとして追加

### Fixed

- release pruningが使用中のtype-only import先を保持しつつ、未使用の値importとそのモジュールを除去する

## [0.61.11] - 2026-09-13

### Fixed

- #602 formatterがネストした`match`の別armを結合せず、record field内のinline `match`を一回で収束させる

## [0.61.10] - 2026-09-12

### Changed

- #597 O03 candidate: Ishikoridome dogfoodで露出したWeb scene interaction境界（SVG / pointer lifecycle / DOM measurement）

## [0.61.9] - 2026-09-10

### Changed

- #589 O02 hotfix: verify composed source maps in installed product E2E

## [0.61.8] - 2026-09-08

### Fixed

- Preserve generic callable schemes through module, local, do-block and imported aliases, including higher-order use and generated TypeScript binders (#545).
- Accept consecutive application of returned callables while preserving declared arity and constraint evidence order across module imports (#534).
- Preserve nested HKT annotation behavior and reject forbidden outer type-parameter shadowing (#537).
- Reject empty conformance runs and multiple repository roots instead of reporting a misleading success; synchronize callable interface and Tour diagnostic fixtures (#583, #584, #585).

### Changed

- Record the decision to keep canonical `sort` and stable key-based `sortBy` for Array and List without introducing an arbitrary-comparator `sortWith` API (#369).

## [0.61.7] - 2026-09-08

### Changed

- Complete the O01 language stack: Array indexing with Maybe results, Char literals, right-associative Maybe fallback, List cons, local effect functions, local recursive groups, and opaque structs (#393, #513, #343, #298, #345, #346, #347).
- Add std/math, custom Web documents and public assets, LSP range formatting, a verified Linux glibc 2.34 baseline, development/release profiles, and the canonical benchmark runner (#406, #529, #337, #530, #342, #321).
- Resolve terminal validation findings in HKT lexical identity, standard API and Playground runtime contracts, inline lambda formatting, benchmark duration assertions, and dev asset deletion monitoring (#575, #577, #578, #579, #580, #581).

## [0.61.6] - 2026-09-07

### Changed

- #507 【#291・標準ライブラリ監査】未実装standard instanceの追跡Issueを必須化

## [0.61.5] - 2026-09-07

### Changed

- #506 【#291・標準ライブラリ】5種のMonad transformerと標準instanceを追加

## [0.61.4] - 2026-09-07

### Changed

- #505 【#291・標準ライブラリ】Sum / ProductとMonoid instanceを追加

## [0.61.3] - 2026-09-07

### Changed

- #502 【#291 ＞ #354・Effect】forEachUntil / LoopControlを標準APIへ接続

## [0.61.2] - 2026-09-07

### Changed

- #536 【#291 ＞ #357・Formatter】comment・nested block・else-ifの字下げ崩れを修正

## [0.61.1] - 2026-09-06

### Changed

- #528 【#291・Web UI】onChangeでtext / selectがchecked読取エラーになる問題を修正

## [0.61.0] - 2026-09-05

### Fixed

- Reject unpaired UTF-16 surrogates at the TypeScript foreign `String` codec
  boundary while preserving valid Unicode scalar strings byte-for-byte.

## [0.60.0] - 2026-09-05

### Fixed

- Preserve ADT match payload bindings, trait evidence, and Effect contracts in
  `do`-block match arms, including pure-to-Effect calls, failure channels, and
  imported constructors.

## [0.59.0] - 2026-09-05

### Fixed

- Erase lexically scoped higher-kinded TypeScript parameters consistently in
  generated match bodies, bindings, lambdas, and local functions while
  preserving ordinary nominal generic types.

## [0.58.0] - 2026-09-05

### Fixed

- Refine inferred inline collection elements against polymorphic call
  expectations, so Array and List literals and comprehensions retain their
  concrete element types through pure and effectful calls, `do` bindings,
  module boundaries, and generated Playground analysis.

## [0.57.0] - 2026-09-05

### Added

- Expose the existing persistent `Iterator<A>` identity through `std/iterator`,
  including lazy `unfold` and persistent `next`, across compiler, runtime,
  Reference, LSP, WASM, Playground, and conformance execution.
- Reuse the canonical `Iterable<Iterator<A>, A>` instance for Array, List,
  Range, and custom iterables without adding `Reducible<Iterator>` or a second
  iterator runtime.

## [0.56.0] - 2026-09-05

### Added

- Generate nominal `Eq`, `Ord`, and `Hash` dictionaries for derived structs,
  ADTs, and newtypes, including generic, nested, and imported evidence across
  native CLI, TypeScript, WASM, LSP, and Playground execution.
- Preserve structural equality and hash consistency, source-order ADT ordering,
  and newtype delegation; require canonical Eq evidence for Ord and Hash.

## [0.55.0] - 2026-09-05

### Changed

- Dispatch all four comparison operators through the selected `Ord.compare`
  dictionary, including local, imported, generic, and standard instances.
- Support comparison function references and partial application; preserve
  Unicode scalar ordering and reject comparison without Ord evidence, including Float.

## [0.54.0] - 2026-09-04

### Added

- Connect canonical arbitrary-precision `Decimal` values and the complete
  `std/decimal` surface through the compiler, TypeScript runtime, Reference,
  LSP, WASM, and Playground without implicit host-number conversion.
- Preserve exact base-10 addition, subtraction, multiplication, terminating
  division, JSON numbers, and Int conversion, with explicit precision contexts,
  quantization, binary64 conversion, and all six specified rounding modes.
- Report typed parse, context, arithmetic, and conversion failures, including
  UTF-8 byte offsets, and provide Eq, Ord, Hash, Show, Debug, Zero, One, and
  arithmetic dictionaries plus canonical String foreign interop.

## [0.53.0] - 2026-09-04

### Added

- Connect the opaque arbitrary-precision `BigInt` and complete `std/big-int`
  surface through the compiler, TypeScript runtime, Reference, LSP, WASM, and
  Playground without adding literals or implicit numeric conversions.
- Preserve exact arithmetic and radix conversion beyond the safe `Int` range,
  with truncating division, exponentiation by squaring, and canonical Eq, Ord,
  Hash, Show, Debug, identity, and arithmetic dictionaries.
- Report typed parse, checked division, checked power, and narrowing failures,
  including UTF-8 byte offsets and an explicit precision-preserving foreign ABI.

## [0.52.0] - 2026-09-04

### Added

- Connect `std/bytes/hex` and `std/bytes/base64` through the canonical standard
  interface, compiler, TypeScript runtime, Reference, LSP, WASM, and Playground.
- Encode lowercase hexadecimal, padded RFC 4648 Base64, and unpadded URL-safe
  Base64 canonically; decode strict alphabets, padding, and unused trailing bits.
- Report typed decoding failures with 0-based UTF-8 byte offsets and provide
  structural Eq plus stable Show/Debug dictionaries across execution surfaces.

## [0.51.0] - 2026-09-04

### Added

- Connect the specified `std/regex` opaque type, typed compile errors, options,
  UTF-8 byte spans, captures, matching, splitting, escaping, and literal or
  callback replacement through every supported product surface.
- Implement a portable leftmost-first, greedy counted NFA without delegating
  semantics to a host regular-expression engine, including scalar progress
  after empty matches and bounded behavior for ambiguous inputs.
- Share pinned Unicode 17.0.0 properties and simple case folding with the text
  runtime, and cover native CLI, generated TypeScript, WASM, Playground,
  Reference, LSP, and actual conformance execution.

## [0.50.0] - 2026-09-04

### Added

- Connect scalar/UTF-8 text operations, `std/char`, pinned Unicode normalization,
  properties, default casing/folding, and extended grapheme APIs through the
  canonical standard interface and all supported products.
- Pin Unicode 17.0.0 data and official conformance suites; use the same version
  for compiler identifiers, normalization, casing, runtime, formatter, and LSP.
- Reject generated modules before source initialization when their Unicode data
  version differs from the runtime. Preserve the primitive String ABI and
  specify UTF-8 `lengthBytes` as O(n).
- Preserve U+FEFF through UTF-8 decoding and detached text slices; provide
  checked scalar/grapheme range errors with Eq, Show, and Debug dictionaries.

## [0.49.0] - 2026-09-03

### Added

- Connect `std/validation` with `Validation<E, A>`, `Valid`, `Invalid`, five explicit construction/conversion helpers, and canonical Functor / Applicative / Eq / Show / Debug instances. Independent errors accumulate as a non-empty list in input order; no Monad instance or implicit Either conversion is added.
- Cover Validation through native and imported-project execution, strict generated TypeScript, Analysis / Reference / LSP, and WASM / Playground parity.

## [0.48.0] - 2026-09-03

- Publish the specified `std/maybe` and `std/either` operations through the
  canonical interface, Reference, native compiler, and Playground.
- Reuse Traversable and the existing Maybe/Either Applicative dictionaries for
  shape-preserving `sequence`/`traverse`, including custom and imported evidence.
- Provide conditional Maybe Semigroup/Monoid with Nothing as identity and
  source-ordered element append; retain callable values and partial application.

## [0.47.0] - 2026-09-03

- Expose `std/collection.ReduceStep`, `Next`, `Done`, and generic `reduceUntil`
  through the canonical standard interface, CLI, LSP, Reference, and Playground.
- Stop traversal immediately at `Done`, including infinite Iterators and custom
  Iterable/Reducible evidence, without materializing collections.
- Preserve imported opaque ADT constructor identity in curried callbacks and
  support partial application and function-valued reduction accumulators.

## [0.46.0] - 2026-09-03

- Complete the specified Array/List sequence APIs, including constructors,
  short-circuit prefix operations, stable sorting, insertion-ordered grouping,
  right folds, zip/unzip, and compact chunks/windows.
- Publish `std/collection.SizeError` with Eq/Show/Debug, and connect primitive
  Int/Bool/Char/String/Unit Ord dictionaries required by sorting. String ordering
  follows Unicode scalar values; Float remains intentionally without Ord.
- Preserve first-class collection functions, partial applications, and callable
  fold accumulators across native CLI, TypeScript, WASM, and Playground.

## [0.45.0] - 2026-09-03

- Implement persistent insertion-ordered `std/map` and `std/set`, with structural
  Eq/Hash lookup, shared point updates, and removal without retained tombstones.
- Connect all collection operations, conditional Eq/Show/Debug/JSON dictionaries,
  Iterable/Reducible evidence, and Map's fixed-key Functor to the standard registry.
- Preserve inferred collection elements and partial applications across native,
  generated TypeScript, WASM, and Playground boundaries. JsonObject now exposes
  the canonical persistent Map payload.
- Initialize hash seeds before evaluating application modules, including top-level
  Map values, and preserve the manifest's full signed 64-bit seed range. Missing secure entropy fails
  during startup before any application code runs.

## [0.44.1] - 2026-09-03

- Generate the Playground runtime resolver from canonical package exports,
  including Random, Entropy, Deferred, Queue, and Semaphore, and retain browser
  host adapters and provider target boundaries.
- Export the shared Stdin error constructors in the browser runtime and detect
  module/export drift against the compiler ABI and provider manifests.
- Verify seeded Random shuffle through native CLI, WASM, and the browser editor.

## [0.44.0] - 2026-09-03

- Implemented canonical `Traversable` dictionaries for Array, List, and
  NonEmptyList, with source-order traversal and shape preservation through the
  selected Applicative evidence.
- Preserved target failure semantics, including Either short-circuiting,
  user-defined error accumulation, and cold sequential Effect execution.
- Added native CLI, WASM/Playground, generated TypeScript, Prelude registry,
  and conformance coverage for standard and user-defined Traversable and
  Applicative instances across generic module boundaries.

## [0.43.0] - 2026-09-02

- Completed the `std/non-empty-list` public surface with correctly generic
  `List<A>` boundaries while retaining the immutable persistent List-backed
  representation and non-empty invariant.
- Added conditional `Eq`, lexicographic `Ord`, ordered `Hash`, `Show`, `Debug`,
  `Semigroup`, `Functor`, `Applicative`, `Monad`, `Iterable`, and `Reducible`
  standard dictionaries for `NonEmptyList`.
- Added end-to-end compiler, runtime ABI, generated TypeScript, conformance,
  and actual-execution coverage for source order, Cartesian application,
  flatMap concatenation, iteration, reduction, and element evidence.

## [0.42.0] - 2026-09-02

- Added canonical `Hash` instances and runtime dictionaries for `Int`, `Bool`,
  `Char`, `String`, and `Unit`, available through ordinary generic evidence,
  imported functions, partial application, and user-defined instances.
- Kept user-visible `Hash.hash` pure while adding a process-local, securely
  seeded lookup adapter for the future persistent `Map` and `Set` runtime, with
  the existing fixed-seed CLI and browser manifest contract for reproducibility.
- Added CLI, WASM, Playground, runtime ABI, Prelude audit, Eq-consistency, and
  intentionally unavailable `Hash<Float>` regression coverage.

## [0.41.0] - 2026-09-01

- Unified every registered standard Prelude instance with the ordinary generic
  evidence path, including equality, arithmetic, zero and one, conditional
  collection instances, and structural tuple and closed-record equality.
- Added canonical runtime dictionaries for primitive, collection, and
  structural equality plus the previously operator-only numeric and String
  instances, so operators, named methods, and generic constraints share one
  observable instance semantics.
- Added a generated standard-instance audit matrix that classifies implemented,
  conditional, structural, missing, and intentionally unavailable specification
  surfaces and detects future registry drift.
- Added matching CLI, WASM, Playground, imported-boundary, nested-evidence,
  partial-application, local-instance, and intentional `SES-T0201` regression
  coverage with refreshed canonical conformance artifacts.

## [0.40.0] - 2026-09-01

- Unified the standard Prelude trait, method, supertrait, deriving, operator,
  and builtin-instance metadata into one canonical registry shared by semantic
  analysis, typed interfaces, artifacts, references, hover, and completion.
- Added the complete standard trait surface for equality, ordering, hashing,
  display, algebraic identities, JSON codecs, higher-kinded abstractions,
  collections, traversal, and arithmetic while preserving existing identities
  and runtime semantics.
- Lowered direct standard equality and arithmetic method calls through their
  canonical runtime ABI metadata, including saturated and partial application,
  without weakening the explicit generic dictionary boundary.
- Added diagnostics for builtin-instance overlaps and regression coverage for
  multi-parameter methods, supertraits, deriving, direct calls, generated
  analysis artifacts, and LSP hover and completion.

## [0.39.0] - 2026-08-31

- Added the embedded `.d.ts` converter and `seseragi dts convert`, including
  deterministic generated foreign modules, metadata and reports, all-entry or
  selected-entry conversion, callbacks, overload selection, generics,
  namespace/declaration merging, and precise unsupported-type diagnostics.
- Added exact foreign host identity and input/settings digests to generated
  metadata, atomic per-entry replacement, previous-output change reports, and
  pre-build `SES-F0103` rejection for missing or stale bindings.
- Connected `gen/` modules to the normal project graph and made exported nested
  foreign namespaces link and lower across modules, then verified generated
  bindings through the ordinary locked TypeScript host runtime.
- Promoted every `dts-*` project fixture to real CLI conversion evidence and
  added overload, metadata/report, entry-selection, non-update-on-error, stale
  build, and end-to-end runtime coverage.

## [0.38.0] - 2026-08-31

- Added the complete `seseragi run` option contract for process/web target
  selection, text/JSON diagnostics, signal and shutdown policy, and independent
  hash and Random seeds with invocation-over-manifest precedence.
- Unified single-file and package compile diagnostics and added one-line JSON
  runtime diagnostics for typed failures, defects, and cancellation while
  preserving their canonical exit classes and cross-language source frames.
- Connected project fixture `args` to the normal CLI route and added execution
  coverage for invalid options, target and runner overrides, compile failures,
  typed failures, defects, and source-mapped Promise rejection.

## [0.37.0] - 2026-08-31

- Added the canonical `foreign "typescript"` syntax through parsing, typed
  interfaces, lowering, generated TypeScript, and Bun, Node, and Web runtime
  execution for pure, task, value, opaque, namespace, and callback bindings.
- Added checked value codecs, cold and cancellation-aware task invocation,
  exact-identity single-flight module loads, structured `Js.Error` source
  frames, host staging, manifest-backed bare package resolution, and locked
  foreign module identities and digests.
- Promoted pure, failure-phase, single-flight, Web bare-package, callback,
  copy-boundary, opaque-handle, and source-map rejection fixtures to actual
  execution coverage.

## [0.36.0] - 2026-08-30

- Added `seseragi doc --test` with lexical module/item documentation discovery,
  stable block identities, and ordinary project compilation for check, run,
  and diagnostic-code-aware compile-fail blocks.
- Added deterministic captured Effect execution, exact stdout comparison,
  original-comment diagnostic locations, canonical exit behavior, and product
  fixture coverage without rewriting package sources.

## [0.35.0] - 2026-08-29

- Added the normal-source `std/test` tree and assertion surface with isolated
  Clock, Random, Console, Logger, and root resource scopes per case.
- Added recursive test discovery and `seseragi test` filtering, exact-name,
  parallelism, timeout, seed, stable reporting, and canonical exit behavior.

## [0.34.6] - 2026-08-29

- Made child-process `SearchPath` execution reject a missing command `PATH`
  before Node, Bun, or the host OS can apply an implicit fallback.
- Rejected unknown and malformed child-process Provider failures as boundary
  defects while preserving explicit `PATH` and direct `ExecutablePath` runs.

## [0.34.5] - 2026-08-29

- Retained SQLite and PostgreSQL rollback ownership until transaction commit or
  rollback succeeds, including typed commit failures and cancellation races.
- Kept transaction cleanup idempotent and parent-owned cleanup in reverse order
  while preserving primary and suppressed cleanup defects.

## [0.34.4] - 2026-08-29

- Fixed isolated Playground and Vercel production builds by declaring and
  locking the canonical local TypeScript runtime package dependency.
- Added an isolated frozen-install production build gate so runtime package
  imports are resolved and bundled without repository-root dependencies.

## [0.34.3] - 2026-08-29

- Fixed Stream branch ownership so partial `zip` and `merge` opens, buffered
  producers, terminal failures, and cancellation always drain cursors and
  child Effect scopes exactly once.
- Preserved cleanup-defect priority and ordered suppressed defects without
  allowing a cursor close failure to skip later resource finalizers.

## [0.34.2] - 2026-08-29

- Fixed same-module calls to compact `effect fn` declarations by connecting
  their inferred environment, failure, and success contracts to canonical
  callable resolution.
- Added regression coverage for normal, `$`, grouped, and generic compact
  effect applications while preserving explicit and imported effect paths.

## [0.34.1] - 2026-08-29

- Fixed package execution so process, filesystem, and child-process working
  directories use the application root instead of the temporary TypeScript
  staging directory.
- Added actual CLI coverage for `.`, `./relative-package`, and absolute
  package paths while preserving relative child executable arguments.

## [0.34.0] - 2026-08-28

- Added immutable proleptic Gregorian date, nanosecond wall-clock time,
  explicit UTC offset, offset date-time, and strict extended ISO parsing and
  formatting surfaces under `std/time`.
- Added pinned IANA `2025b` time-zone Providers for Bun and browser targets,
  including canonical zone identifiers, immutable rule snapshots, and
  explicit unique, ambiguous, or nonexistent local-time resolution.
- Added runtime ABI, Provider Contract and manifest, compile, CLI execution,
  DST transition, database-version mismatch, and Lesson 24 coverage.

## [0.33.0] - 2026-08-28

- Added deterministic `std/random` services backed by xoshiro256**, including
  reproducible fixed seeds, unbiased bounded integers, choice, shuffling, and
  pseudorandom bytes across process and browser targets.
- Added `std/entropy` as a separate host-CSPRNG service with bounded secure byte
  requests and typed unavailable or read-failure results.
- Added provider contracts and manifests, runtime ABI and standard-library
  artifacts, compile coverage, a repeatable CLI seed fixture, and executable
  provider probes for range, permutation, byte, and failure behavior.

## [0.32.0] - 2026-08-28

- Added the process-only `std/child-process` application surface with immutable
  cold commands, validated arguments, environment and working-directory
  configuration, bounded captured execution, inherited execution, and
  demand-driven streaming stdin, stdout, stderr, and exit status.
- Added shared Bun and Node child-process Providers with portable signals,
  graceful termination followed by forced kill, deterministic reaping, and
  cleanup on cancellation or provider shutdown.
- Added Reference, Analysis, runtime ABI, provider contract and manifest,
  source-level CLI fixture, and actual Bun/Node execution coverage.

## [0.31.1] - 2026-08-28

- Refreshed every provider-backed executable fixture lock after the 0.31
  toolchain version bump so the canonical release gate uses one synchronized
  runtime package version.

## [0.31.0] - 2026-08-28

- Added the process-only `std/process` application surface for arguments,
  environment lookup, portable current-directory Paths, and typed process
  signals without exposing the host process object.
- Added cancel and forward shutdown policies with root Effect cancellation,
  configurable grace periods, preserved signal exit status, and deterministic
  signal-listener cleanup.
- Promoted `std/non-empty-list` for non-empty signal subscriptions and added
  Reference, Analysis, ABI, conformance, CLI execution, and shutdown fixture
  coverage.

## [0.30.2] - 2026-08-27

- Fixed `effect fn` tail recursion so pure-function TCO does not wrap an
  Effect continuation in a synchronous loop, allowing queue workers to process
  every queued action through the runtime continuation.
- Added lowering, CLI execution, fixture, specification, and review coverage
  for effect-aware tail recursion.

## [0.30.1] - 2026-08-27

- Added executable parity coverage for the standard `Functor`, `Applicative`,
  and `Monad` operators across Maybe, Either, Array, List, Effect, Task,
  Stream, and Signal, including the expected negative Signal `Monad`
  diagnostic.
- Added the canonical operator-parity sample, Playground/WASM integration,
  and stage-by-stage review documentation for named methods and operators.

## [0.30.0] - 2026-08-27

- Completed the ordinary `std/console`, `std/log`, and process-only
  `std/stdin` application surfaces with canonical Console, Logger, and Stdin
  service requirements.
- Added ordered structured logging, compact `Show` console rendering, and
  captured or live host adapters without treating Logger as a Console alias.
- Added bounded chunk and strict UTF-8 line input with sticky EOF, empty-line
  distinction, concurrent-read rejection, cancellation-safe buffering, and a
  cold non-replaying line Stream, plus executable CLI and browser coverage.

## [0.29.1] - 2026-08-27

- Fixed browser WebSocket provider packaging so staged browser builds
  resolve the shared host provider through `@seseragi/runtime`.
- Added runtime package staging regression coverage for the browser
  WebSocket provider import boundary.

## [0.29.0] - 2026-08-27

- Added the opaque portable `std/path` lexical model for POSIX, drive, UNC,
  and relative paths with validated parsing, normalization, composition, and
  component queries.
- Connected the normative `std/fs` application surface to the shared Bun and
  Node Filesystem Providers, including Bytes and UTF-8 I/O, metadata,
  directories, atomic writes, streaming, and typed path-aware failures.
- Added owner-checked file, directory, and temporary handles with cleanup
  across success, typed failure, cancellation, and provider shutdown, plus
  executable Lesson 25 and portability/conformance coverage.

## [0.28.0] - 2026-08-26

- Unified the official SQLite and PostgreSQL `Decoder` APIs under their
  `Functor` and `Applicative` instances, including curried constructors with
  three or more columns through `<$>` and `<*>`.
- Removed the public and generated-runtime `map2` decoder path from both
  database packages; applications should migrate decoder composition to the
  standard Applicative operators.
- Added source-level and fake-driver regression coverage that asserts decoded
  field values for both databases and preserves left-to-right failure
  semantics.

## [0.27.0] - 2026-08-26

- Added opaque browser `File` and `Blob` values with metadata, bounded whole
  reads, and pull-based chunk streaming that preserves cancellation cleanup.
- Added portable streaming `multipart/form-data` construction with
  library-owned boundaries, explicit MIME types, and text, Bytes, or Body
  parts without exposing host `FormData` values.
- Connected ordinary Seseragi source from file selection through metadata and
  an HTTP/2 multipart upload, with target-aware import diagnostics and an
  explicit unknown HTTP-version result for browser Fetch responses.

## [0.26.0] - 2026-08-25

- Replaced the official SQLite decoder `map2` surface with `Functor` and
  `Applicative` composition, so curried row constructors use `<$>` and `<*>`.
- Preserved canonical nominal identity for qualified namespace imports during
  generic type hydration, fixing imported Applicative dispatch for types such as
  `sqlite.Decoder<A>`.
- Aligned the TypeScript SQLite runtime with the opaque Decoder newtype while
  retaining compatibility with decoder artifacts generated before this change.

## [0.25.0] - 2026-08-25

- Added the portable `std/sse` event model, UTF-8 encoder and bounded parser
  for multiline data, event names, IDs, retry metadata, comments, and explicit
  `Last-Event-ID` requests.
- Added streaming HTTP server responses with provider backpressure and request
  scope ownership through final write, disconnect, cancellation, and cleanup.
- Connected ordinary Seseragi source through a Bun SSE server-to-client E2E,
  keeping transport failure, parse failure, remote end, and cancellation
  distinct while leaving reconnect and JSON handling to application policy.

## [0.24.0] - 2026-08-25

- Added portable `std/websocket` client connections for browser, Bun, and Node,
  with ordered text and Bytes events, subprotocol selection, explicit close
  events, and scoped cancellation.
- Added the process-only `std/websocket/server` application contract and Bun
  and Node providers without exposing host upgrade APIs to portable code.
- Bounded receive and pending-send queues with typed overflow and backpressure
  failures, and fixed browser-to-process E2E behavior across both server hosts.

## [0.23.0] - 2026-08-25

- Added the cold `std/http.exchange` request/response Stream with explicit
  response-head, body-chunk, and trailer events plus streaming request bodies.
- Added the Provider subscription operation and demand bridge, preserving
  bounded pull, typed failures, early termination, cancellation, and exactly-once
  resource cleanup without exposing Provider-specific Stream values.
- Connected Bun and Node streaming HTTP transports, documented the browser
  Fetch version boundary, and added executable backpressure and trailer fixtures.

## [0.22.0] - 2026-08-24

- Added the portable `std/stream` cold source, sequential transform, merge,
  validated capacity, lossless bounded buffer, and scoped terminal surfaces.
- Preserved exact downstream pull demand, deterministic same-turn merge
  failure selection, and producer cleanup across early stop, typed failure,
  normal completion, and cancellation.
- Added standard Stream Functor, Applicative, and Monad dictionaries, a shared
  Provider pull bridge, and executable Lesson 17 CLI and Playground fixtures.

## [0.21.1] - 2026-08-24

- Connected the normative `std/effect::parallel` surface to unbounded
  structured execution with input-order results, deterministic same-turn
  failure selection, and sibling cleanup before completion.
- Preserved concrete element inference when a collection receives a nested
  generic expected type containing holes, allowing arrays of Effects to infer
  their environment, failure, and success types.

## [0.21.0] - 2026-08-24

- Added structured `Fiber<E, A>` concurrency with scoped child supervision,
  join, await, poll, interrupt, race, cooperative yield, and bounded parallel
  traversal that preserves input order.
- Added one-shot Deferred values and bounded or unbounded FIFO Queues with
  cancellation-safe waiters, non-blocking operations, and deterministic close
  draining.
- Added FIFO Semaphores with owned, idempotent Permits and cancellation-safe
  `withPermit`, and connected Lesson 16 plus normal CLI and runtime conformance
  fixtures to the public standard surfaces.

## [0.20.0] - 2026-08-24

- Added the official `seseragi/sqlite` package with file and in-memory
  databases, parameterized query and execute operations, SQLite-specific
  values, and typed row decoders.
- Added `BEGIN IMMEDIATE` transaction composition with commit on success,
  rollback on typed failure or cancellation, deterministic cleanup, and typed
  busy/locking failures.
- Connected the Bun built-in SQLite driver through the process-only
  `seseragi/runtime-sqlite#bun` Provider, with browser target rejection before
  entry evaluation and no universal database abstraction.

## [0.19.0] - 2026-08-24

- Added the official `seseragi/postgres` package with parameterized queries,
  PostgreSQL-specific values, typed row decoders, and command-aware results.
- Added scoped pool, transaction, and cursor lifecycles with commit on success,
  rollback on typed failure or cancellation, and deterministic connection
  cleanup.
- Connected the stable PostgreSQL Provider service to ordinary CLI projects
  through the bundled `pg` and `pg-cursor` adapter without exposing host driver
  objects or implementing a wire protocol.

## [0.18.0] - 2026-08-23

- Added the canonical `seseragi.lock` schema-1 reader and writer with exact
  workspace, path, and registry identities, dependency edges, and SHA-256
  manifest and content digests.
- Added explicit `seseragi lock update`; project run, build, and development
  now reject missing or stale locks with `SES-K0102` without rewriting them.
- Integrated exact Provider package, artifact, ABI, target, feature, and host
  package selections into the same machine-independent project lock contract.

## [0.17.0] - 2026-08-23

- Added `std/http/server` request accessors and explicit empty, Bytes, text,
  and JSON response constructors with custom status and headers.
- Connected `Handler<R, Never>` to independent per-request Effect executions,
  captured environments, concurrent handling, and close-driven cancellation
  with exactly-once resource cleanup.
- Added Bun and Node HTTP server providers plus a normal Seseragi `POST /users`
  E2E covering Bytes, UTF-8, derived JSON codecs, typed recovery, and JSON
  responses.

## [0.16.0] - 2026-08-23

- Implemented restricted Effect and Stream requirement merge across parsing,
  module interfaces, semantic types, Core IR, and TypeScript type lowering.
- Normalized generic requirement merges after substitution with empty-record
  identity, deterministic field union, and same-field deduplication.
- Added diagnostics for invalid merge positions, optional or non-record
  operands, and conflicting same-named service fields.

## [0.15.0] - 2026-08-23

- Defined `std/http/server::Handler<R, E>` as the application-facing
  Effectful request handler while requiring explicit typed-failure recovery at
  the `Handler<R, Never>` server boundary.
- Composed handler requirements into the server startup environment without
  exposing Provider identities, host request objects, or Promise details.
- Fixed one child scope per request, concurrent handler independence, and the
  cancellation, cleanup, late-response, defect, and listener-failure
  boundaries for the implementation slice.

## [0.14.0] - 2026-08-23

- Added lexical `std/effect.scoped` and `acquireRelease` resource ownership
  with LIFO finalization on success, typed failure, defect, and cancellation.
- Closed the acquire-to-registration cancellation gap and kept finalizers
  uninterruptible, exactly once, and able to perform Effect operations.
- Unified filesystem, HTTP server, and PostgreSQL Provider resources with the
  same scope mechanism while preserving explicit idempotent close behavior.

## [0.13.0] - 2026-08-23

- Added canonical `DomContent` leaf bindings for text, attributes, form
  properties, and styles without rebuilding static sibling DOM.
- Added mount-owned structural regions with nested subscription and event
  cleanup while preserving region boundaries and matching hydrated nodes.
- Preserved stable Signal transaction values, `distinct` write suppression,
  controlled-input IME composition, selection, and unmount cancellation across
  CLI Web builds, Playground runtime, and actual Chromium execution.

## [0.12.0] - 2026-08-23

- Added the opaque `DomMount` lifecycle with explicit mount, await, idempotent
  unmount, root cancellation, target ownership, and clear or preserve cleanup.
- Added strict and replace hydration policies with typed mismatch paths while
  preserving matching initial server DOM identity and preventing partial mounts.
- Rebased Web UI semantics around mount-owned Signal bindings instead of making
  whole-tree reconciliation the canonical update model, leaving fine-grained
  leaf and structural-region updates to the next Web UI surface.

## [0.11.0] - 2026-08-21

- Added `std/signal.distinct` as an Eq-constrained derived Signal that keeps
  the source's current value and suppresses Eq-equal publications.
- Preserved transaction and glitch-free graph semantics through composed
  `map`, `combine`, and `switchMap` nodes without stopping source updates.
- Added custom-Eq lowering, Analysis and runtime ABI artifacts, canonical
  execution coverage, and actual Playground WASM execution.

## [0.10.0] - 2026-08-21

- Added browser-targeted `std/web/storage` with explicit `Local` and `Session`
  areas, String key/value operations, `Maybe` lookup presence, and copied,
  sorted key snapshots.
- Classified quota, security, and unavailable host failures at the Provider
  boundary without exposing browser `Storage` objects or implicit JSON
  conversion.
- Added canonical Provider/runtime ABI artifacts, process-target diagnostics,
  WASM lowering, and Playground execution coverage for explicit JSON storage
  round trips.

## [0.9.4] - 2026-08-21

- Rejected malformed nested lambdas before recovery HIR can reach TypeScript
  lowering and emit an unbound `_` placeholder.
- Kept namespaced calls to non-exported trait-backed collection functions as
  explicit `SES-N0104` diagnostics while preserving Prelude as their SSOT.
- Added CLI project, WASM, Playground, conformance, and actual Array/List
  `reduce` execution coverage for canonical curried lambda syntax.

## [0.9.3] - 2026-08-21

- Formalized the v0.9.2 logical-condition fix as an executable language
  contract for `if` branches containing `&&` and `||`.
- Covered three-term chains, parenthesized mixed operators, nested `if` and
  `match` branches, direct Bool results, and skipped failing right-hand sides.
- Verified the same generated TypeScript and runtime results through CLI
  projects, WASM, and Playground execution.

## [0.9.2] - 2026-08-21

- Preserved grouped arithmetic semantics in generated TypeScript by rendering
  binary children with operator precedence and associativity awareness.
- Covered additive, multiplicative, exponentiation, comparison, logical, and
  conditional expression nesting, including pipeline-connected expressions.
- Added CLI, project compiler, WASM, Playground, generated artifact, and actual
  execution regressions for the calculator ratio and average-difference cases.

## [0.9.1] - 2026-08-21

- Added canonical standard evidence for Float `+`, `-`, `*`, `/`, `%`, and
  `**`, matching the existing Int arithmetic operator surface.
- Preserved the selected `std/float::*` identity through Typed HIR and Core IR
  while lowering Float arithmetic to the corresponding TypeScript operators.
- Added generated artifact and actual execution coverage for all six Float
  operators alongside the existing checked Int regression matrix.

## [0.9.0] - 2026-08-21

- Added the browser-targeted `std/web/navigation` surface for normalized URL,
  path, ordered query, fragment, current location, and history operations.
- Connected same-origin push/replace, back/forward, and cancellable navigation
  change observation through the browser Provider boundary without exposing
  host `Window`, `Location`, or `History` objects.
- Added compiler, runtime ABI, target diagnostics, WASM, Playground preview,
  and real-browser coverage for navigation and popstate behavior.

## [0.8.0] - 2026-08-21

- Published the immutable `std/http` small-response client surface with
  validated methods, URLs, ordered headers, body limits, `Bytes` bodies, and
  typed build and transport failures.
- Connected the same Seseragi request API to the existing Bun, Node, and
  browser Provider boundary while preserving cancellation and explicit manual
  redirect handling.
- Added compiler, Analysis, Reference, runtime ABI, conformance, CLI, WASM, and
  browser execution coverage for real GET/POST request and response handling.

## [0.7.0] - 2026-08-20

- Connected the canonical `std/effect`, `std/ref`, Duration, and Clock APIs to
  normal projects across CLI, WASM, and Playground execution.
- Added typed Effect conversions and recovery, cold deferred effects, mutable
  references, and Clock-backed retry, repeat, schedule, sleep, and timeout.
- Added explicit call-site type arguments while preserving typed failures,
  defects, and cancellation as distinct Effect outcomes.

## [0.6.3] - 2026-08-20

- Added `JsonEncode` and `JsonDecode` deriving for nominal Struct, ADT, and
  Newtype declarations, including generic, imported, and guarded recursive
  codec evidence.
- Fixed canonical tagged-ADT decoding to report unknown constructors at the
  `tag` path, and shared linear strict-object lookup across structural and
  derived record decoders.
- Added executable Lesson 26, schema, project, diagnostic, and runtime coverage
  for nominal JSON codec derivation and its coherence failures.

## [0.6.2] - 2026-08-20

- Made exact Decimal-to-Int decoding reject extreme positive and negative
  exponents as typed failures without expanding unbounded decimal strings.
- Made structural record decoding linear in object fields while preserving
  strict unknown/missing-field behavior and declaration-order decoding.
- Preserved the `tag` field path when an `Either` decoder rejects an unknown
  constructor tag.

## [0.6.1] - 2026-08-14

- Added executable `std/json` parsing and canonical stringification with exact
  decimal numbers, ordered object fields, typed syntax failures, and
  path-aware decode errors without delegating semantics to host JSON APIs.
- Added Prelude `JsonEncode` and `JsonDecode` evidence for supported standard,
  tuple, and closed structural record types, plus core Decoder combinators
  across CLI, WASM, Playground Reference, and conformance surfaces.

## [0.6.0] - 2026-08-14

- Added opaque `Byte` and immutable `Bytes` standard types with validated
  construction, slicing, copying, collection operations, and copy-only
  `Uint8Array` host adapters.
- Added strict and lossy UTF-8 encoding and decoding through `std/text`, with
  typed invalid-sequence byte offsets across the compiler, runtime, Analysis,
  Reference, CLI, WASM, and conformance surfaces.

## [0.5.1] - 2026-08-14

- Made official extension packaging tests portable across Windows and Unix so
  the canonical release matrix can converge without changing tagged source.
- Allowed an explicit patch version to recover release infrastructure even
  when the fix is confined to internal verification surfaces.

## [0.5.0] - 2026-08-14

- Added a target-neutral runtime Provider contract and connected Clock, HTTP,
  filesystem, PostgreSQL, browser DOM, and lifecycle implementations across
  Bun, Node, and the Playground.
- Unified filesystem and virtual project inputs, canonical target selection,
  standard module registration, package fixtures, and Web project scaffolding.
- Added `seseragi dev` and official VS Code Run, Web Build, Dev, Stop, and Open
  Browser commands backed by the same canonical project and runtime behavior.
- Added downloaded CLI, LSP, VSIX, and browser product-journey validation for
  the Web toolchain.
- Added workspace-wide references, rename, and workspace symbols with
  namespace, alias, re-export, operator, UTF position, and overlay support.
- Reorganized Playground editor controls and shared settings, including
  adaptive formatter width propagation from UI through the WASM driver.
- Made every user-visible PR establish a SemVer and CHANGELOG boundary, and
  made pending versions converge from gated main commits to exactly one GitHub
  Release with local CLI, LSP, and official VSIX dogfood synchronization.

## [0.4.7] - 2026-08-12

- Integrated the five abstraction-design Deep Dive materials into the normal
  Tour sequence as editable lessons with exercises and compiler diagnostics.
- Recast the Deep Dive route as an unordered Articles surface for background,
  internals, and trade-offs without a separate progress or prerequisite model.
- Added data-driven middle-insertion coverage for Tour navigation, progress,
  prerequisites, and stable direct lesson URLs.

## [0.4.6] - 2026-08-12

- Made full-page visual baselines derive their pixel-difference budget from the
  Preview, Editor, or Workspace surface they are intended to protect.
- Added sensitivity checks for localized spacing, typography, and alignment
  regressions while preserving platform baselines and review artifacts.

## [0.4.5] - 2026-08-11

- Fixed stale Tour source excerpts so the Signal and Monad walkthroughs show
  the operators and forms described by their text after canonical formatting.
- Updated the matching Tour highlight expectations and reviewed 320px HTML
  source baselines used by Web UI visual regression CI.

## [0.4.4] - 2026-08-11

- Added initial Deep Dive articles for type constructors, Trait evidence and
  coherence, Functor/Applicative/Monad laws and desugaring, and custom Trait
  boundary design.
- Gave every Deep Dive article a formatted executable source, expected stdout,
  failing source, native diagnostic snapshot, Tour prerequisites, and recap.
- Added Deep Dive sources and diagnostics to the native sample gate and
  rendered the verified examples with Seseragi syntax highlighting.

## [0.4.3] - 2026-08-11

- Added an optional Deep Dive surface with independent category, chapter,
  article, route, prerequisite, and progress contracts without restoring a
  top-level Learn entry or mixing the content into Tour or Discover.
- Linked related Tour lessons and Tour completion to stable Deep Dive article
  URLs while preserving the canonical Tour curriculum and progress.
- Rejected duplicate IDs, broken prerequisites, cycles, orphan article files,
  and empty sections when generating the Deep Dive catalog.

## [0.4.2] - 2026-08-11

- Finalized the syntax-driven canonical formatter contract across imports,
  declarations, structural right-hand sides, member bodies, nested records,
  collections, applications, and operator chains.
- Kept short `do`, `match`, pure blocks, structs, records, and collections
  compact while expanding only width-overflowing syntax boundaries.
- Preserved application semantics by wrapping only at existing delimiter or
  leading-operator boundaries and allowing otherwise unsafe lines to exceed
  the target width.
- Canonicalized all Playground samples and Tour sources, refreshed walkthrough
  ranges and diagnostics, and added an idempotent full-surface formatter corpus.

## [0.4.1] - 2026-08-09

- Fixed effect contract validation for parameterized failures, explicit
  success types, and environment requirements.
- Added standard rendering for `DomRuntimeError<Never>` at process entry
  boundaries.
- Rejected unsupported process host capabilities before `run` or `build` with
  an actionable target diagnostic instead of a runtime defect.
- Moved the browser DOM and IME adapters into the official runtime package so
  standalone consumers and the Playground share one implementation.
- Added `seseragi build --target web` for self-contained static browser
  bundles with managed metadata, source maps, baseline CSS, and DOM lifecycle.
- Drained cleanup registered during Effect cancellation before the shared
  cancellation promise settles, including nested and rejected cleanup.
- Rendered sample guides and structured Tour inline content with safe Markdown
  contracts in the Playground.
- Added reviewed screenshot baselines for representative Playground Web UI
  states, with expected/actual/diff artifacts on visual regressions.
- Diagnosed eager top-level initialization through immediately invoked lambdas,
  local functions, callable aliases, higher-order calls, and inherent methods
  before generated JavaScript can reach a temporal dead zone.
- Split the Tour's tuple, Record, Struct, ADT, and pattern matching material
  into staged runnable lessons with exercises and compiler diagnostics.
- Split Array, List, Range, transformation, filtering, reduction, composition,
  and empty collection behavior into staged runnable Tour lessons.
- Split Maybe, Either, defaulting, mapping, short-circuiting, typed error
  transformation, and the Effect boundary into staged runnable Tour lessons.
- Split Effect execution, `do`, success binding, typed failure, capability
  contracts, error mapping, and value conversion into staged Tour lessons with
  executable expected-failure contracts.
- Compared local and imported instances by canonical trait and argument
  identities so import aliases cannot bypass coherence diagnostics.
- Split generic functions, type parameters, generic data, Trait constraints,
  instances, Functor, Applicative, Monad, Signal, impl, and operators into
  staged runnable Tour lessons with compiler diagnostics.
- Split Signal values, mutable state, read-only views, updates, derivation,
  Applicative transactions, dynamic switching, and handler ownership into
  staged runnable Tour lessons with compiler diagnostics.
- Split static HTML, typed props, components, links, images, events, forms,
  Signal rendering, DOM mounting, typed actions, accessibility, and state
  ownership into staged runnable and interactive Tour lessons.
- Reset both the desktop lesson pane and mobile page scroll when navigating to
  another Tour lesson.
- Reused the editor's Seseragi highlighter for walkthrough source excerpts in
  Tour lesson content.
- Added persistent desktop Tour pane resizers plus compact navigation and
  Output toggles without changing the narrow-screen layout.
- Expanded the Functor, Applicative, and Monad Tour lessons to compare named
  operations, intermediate types, operators, and `do` notation step by step.
- Added staged Signal Tour lessons that pair `signals.read` / `signals.set`
  with the effectful `*` / `:=` operators and their ownership boundaries.
- Added four-step console and seven-step Web UI Tour capstones that preserve
  runnable intermediate sources, expected results, and visible change scopes.
- Added Tour quality gates for prerequisite reachability, introduced-surface
  ordering, central-concept limits, compiler-surface coverage reporting, and
  browser navigation and interactive Web UI behavior.
- Defined the boundary between the required Tour and optional Deep Dive
  material across generic abstractions, Signals, Web UI, and applications.
- Preserved canonical public ADT identity through module aliases, re-exports,
  and nested generic positions such as `Array<Html<Action>>` and
  `Signal<Html<Action>>`.
- Canonicalized imported generic types in public struct fields so field access
  keeps the same nominal identity across CLI, project, and WASM compilation.
- Separated the Playground workspace, ordered Tour, and purpose-driven
  Discover catalog while removing the duplicate Learn surface.
- Made the canonical Hello World the explicit Playground starter and added a
  persisted Blank workspace with distinct New and Reset actions.
- Required each Web Showcase to record human-approved visual and source design
  intent before its screenshot state can become a regression baseline.
- Added the Seseragi landing page as a responsive multi-module Showcase with
  official branding, interactive code chapters, and reviewed browser states.
- Reworked the shared formatter around an 88-column syntax-driven canonical
  layout for signatures, operators, collections, blocks, and comments.
- Implemented Bool-only `&&` and `||` with comparison-before-logical
  precedence and backend-independent short-circuit evaluation.
- Introduced `<$>`, `<*>`, and `>>=` through concrete Array, List, Maybe,
  Either, and Effect Tour lessons before recovering their shared Trait
  contracts in the abstraction chapter.
- Preserved separate declarations inside TypeScript foreign blocks during
  canonical formatting.
- Preserved bodyless Trait and foreign member boundaries across multiline
  signatures, call kinds, namespaces, opaque types, and deprecation metadata.
- Preserved imported nominal identity while inferring generic derived evidence
  and contextual user-defined operator function values.
- Renamed the canonical Web UI prop from `className` to HTML-native `class`
  without retaining a compatibility alias.

## [0.4.0] - 2026-08-09

- Unified the CLI, LSP, runtime, WASM, and VS Code extension on one toolchain
  version source.
- Completed the Rust toolchain migration and removed the retired TypeScript
  compiler implementation.
- Added project-aware CLI builds and LSP workspace module graphs, formatting,
  structured diagnostics, navigation, completion, and Windows file URI support.
- Expanded the language and standard library with safe integer APIs,
  collections, structural `Show` / `Debug`, pattern binding fixes, explicit
  effect failures, Signals, and the typed Web UI surface.
- Rebuilt the Playground around persisted multi-file workspaces, project
  diagnostics, cancellable browser effects, responsive editing, and a
  dedicated staged Tour curriculum.
- Added commit, channel, target, and dirty-build metadata to CLI and LSP
  version output.
- Added reproducible release artifact names and a tag-validated GitHub Release
  workflow.
- Packages each platform's CLI and LSP in one verified native archive, preserves
  Unix executable modes, and publishes a matching SHA-256 checksum.
- Gates tag publishing on main containment and the repository-wide source gate,
  then pins every release artifact and retry to the verified commit SHA.
- Renamed the official VS Code extension to `seseragi-dev.seseragi` and added
  a non-LSP migration stub for the former extension ID.
- Attaches all platform-specific official VSIX packages and the legacy
  migration stub to the GitHub Release for direct installation.
