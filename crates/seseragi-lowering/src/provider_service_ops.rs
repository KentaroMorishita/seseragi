#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RuntimeProviderServiceOperation {
    pub(crate) canonical: &'static str,
    pub(crate) runtime_feature: &'static str,
    pub(crate) local_name: &'static str,
    pub(crate) module: &'static str,
    pub(crate) export_name: &'static str,
    pub(crate) source_map_name: &'static str,
    pub(crate) type_argument_sources: &'static [usize],
    /// Source parameters certified against the canonical standard interface.
    /// `None` keeps entries without that proof on their existing call path.
    pub(crate) source_arity: Option<usize>,
}

macro_rules! operation {
    ($canonical:expr, $feature:expr, $local:expr, $module:expr, $export:expr) => {
        RuntimeProviderServiceOperation {
            canonical: $canonical,
            runtime_feature: $feature,
            local_name: $local,
            module: $module,
            export_name: $export,
            source_map_name: $export,
            type_argument_sources: &[],
            source_arity: None,
        }
    };
}

macro_rules! http_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/http::", $name),
            concat!("http-client.", $feature),
            concat!("_ssrg_http_client_", $name),
            "@seseragi/runtime/http-client",
            $name
        )
    };
}

macro_rules! navigation_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/web/navigation::", $name),
            concat!("web.navigation.", $feature),
            concat!("_ssrg_navigation_", $name),
            "@seseragi/runtime/navigation",
            $name
        )
    };
}

macro_rules! storage_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/web/storage::", $name),
            concat!("web.storage.", $feature),
            concat!("_ssrg_storage_", $name),
            "@seseragi/runtime/storage",
            $name
        )
    };
}

macro_rules! sse_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/sse::", $name),
            concat!("sse.", $feature),
            concat!("_ssrg_sse_", $name),
            "@seseragi/runtime/sse",
            $name
        )
    };
}

macro_rules! multipart_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/http/multipart::", $name),
            concat!("http.multipart.", $feature),
            concat!("_ssrg_multipart_", $name),
            "@seseragi/runtime/multipart",
            $name
        )
    };
}

macro_rules! web_file_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/web/file::", $name),
            concat!("web.file.", $feature),
            concat!("_ssrg_web_file_", $name),
            "@seseragi/runtime/web-file",
            $name
        )
    };
}

macro_rules! postgres_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("seseragi/postgres::", $name),
            concat!("postgres.", $feature),
            concat!("_ssrg_postgres_", $name),
            "@seseragi/runtime/postgres",
            $name
        )
    };
}

macro_rules! sqlite_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("seseragi/sqlite::", $name),
            concat!("sqlite.", $feature),
            concat!("_ssrg_sqlite_", $name),
            "@seseragi/runtime/sqlite",
            $name
        )
    };
}

macro_rules! d1_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("seseragi/d1::", $name),
            concat!("d1.", $feature),
            concat!("_ssrg_d1_", $name),
            "@seseragi/runtime/d1",
            $name
        )
    };
}

macro_rules! path_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/path::", $name),
            concat!("path.", $feature),
            concat!("_ssrg_path_", $name),
            "@seseragi/runtime/path",
            $name
        )
    };
}

macro_rules! filesystem_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/fs::", $name),
            concat!("filesystem.", $feature),
            concat!("_ssrg_filesystem_", $name),
            "@seseragi/runtime/filesystem",
            $name
        )
    };
}

macro_rules! console_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/console::", $name),
            concat!("console.", $feature),
            concat!("_ssrg_console_", $name),
            "@seseragi/runtime/console",
            $name
        )
    };
}

macro_rules! logger_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/log::", $name),
            concat!("logger.", $feature),
            concat!("_ssrg_logger_", $name),
            "@seseragi/runtime/logger",
            $name
        )
    };
}

macro_rules! stdin_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/stdin::", $name),
            concat!("stdin.", $feature),
            concat!("_ssrg_stdin_", $name),
            "@seseragi/runtime/stdin",
            $name
        )
    };
}

macro_rules! process_operation {
    ($name:literal, $feature:literal, $export:literal) => {
        operation!(
            concat!("std/process::", $name),
            concat!("process.", $feature),
            concat!("_ssrg_process_", $name),
            "@seseragi/runtime/process",
            $export
        )
    };
}

macro_rules! child_process_operation {
    ($name:literal, $feature:literal, $arity:literal) => {
        RuntimeProviderServiceOperation {
            source_arity: Some($arity),
            ..child_process_operation!($name, $feature)
        }
    };
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/child-process::", $name),
            concat!("child-process.", $feature),
            concat!("_ssrg_child_process_", $name),
            "@seseragi/runtime/child-process",
            $name
        )
    };
}

macro_rules! random_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/random::", $name),
            concat!("random.", $feature),
            concat!("_ssrg_random_", $name),
            "@seseragi/runtime/random",
            $name
        )
    };
}

macro_rules! entropy_operation {
    ($name:literal, $feature:literal) => {
        operation!(
            concat!("std/entropy::", $name),
            concat!("entropy.", $feature),
            concat!("_ssrg_entropy_", $name),
            "@seseragi/runtime/entropy",
            $name
        )
    };
}

macro_rules! non_empty_list_operation {
    ($name:literal, $feature:literal, $export:literal, $arity:literal) => {
        RuntimeProviderServiceOperation {
            source_arity: Some($arity),
            ..operation!(
                concat!("std/non-empty-list::", $name),
                concat!("core.non-empty-list.", $feature),
                concat!("_ssrg_non_empty_list_", $name),
                "@seseragi/runtime/list",
                $export
            )
        }
    };
}

const OPERATIONS: &[RuntimeProviderServiceOperation] = &[
    operation!(
        "std/console::print",
        "effect.console.print",
        "_ssrg_console_print",
        "@seseragi/runtime/console",
        "print"
    ),
    operation!(
        "std/console::println",
        "effect.console.println",
        "_ssrg_console_println",
        "@seseragi/runtime/console",
        "println"
    ),
    console_operation!("printValue", "print-value"),
    console_operation!("error", "error"),
    console_operation!("errorLine", "error-line"),
    console_operation!("flush", "flush"),
    logger_operation!("LogTrace", "level.trace"),
    logger_operation!("LogDebug", "level.debug"),
    logger_operation!("LogInfo", "level.info"),
    logger_operation!("LogWarn", "level.warn"),
    logger_operation!("LogFailure", "level.failure"),
    logger_operation!("LogString", "value.string"),
    logger_operation!("LogInt", "value.int"),
    logger_operation!("LogFloat", "value.float"),
    logger_operation!("LogBool", "value.bool"),
    logger_operation!("log", "log"),
    stdin_operation!("NonPositiveReadSize", "config.non-positive-read-size"),
    stdin_operation!("ReadSizeTooLarge", "config.read-size-too-large"),
    stdin_operation!("NonPositiveLineLimit", "config.non-positive-line-limit"),
    stdin_operation!("LineLimitTooLarge", "config.line-limit-too-large"),
    stdin_operation!("readSize", "config.read-size"),
    stdin_operation!("lineLimit", "config.line-limit"),
    stdin_operation!("defaultReadSize", "config.default-read-size"),
    stdin_operation!("defaultLineLimit", "config.default-line-limit"),
    stdin_operation!("StdinUnavailable", "error.unavailable"),
    stdin_operation!("StdinReadFailure", "error.read-failure"),
    stdin_operation!("ConcurrentStdinRead", "error.concurrent-read"),
    stdin_operation!("InvalidStdinUtf8", "error.invalid-utf8"),
    stdin_operation!("StdinLineTooLong", "error.line-too-long"),
    stdin_operation!("StdinPositionOverflow", "error.position-overflow"),
    stdin_operation!("readChunk", "read-chunk"),
    operation!(
        "std/stdin::readLine",
        "effect.stdin.readLine",
        "_ssrg_stdin_readLine",
        "@seseragi/runtime/stdin",
        "readLine"
    ),
    stdin_operation!("readLineWith", "read-line-with"),
    stdin_operation!("lines", "lines"),
    process_operation!("Interrupt", "signal.interrupt", "Interrupt"),
    process_operation!("Terminate", "signal.terminate", "Terminate"),
    process_operation!("Hangup", "signal.hangup", "Hangup"),
    process_operation!("Quit", "signal.quit", "Quit"),
    process_operation!("User1", "signal.user1", "User1"),
    process_operation!("User2", "signal.user2", "User2"),
    process_operation!(
        "UnsupportedProcessSignal",
        "error.unsupported-signal",
        "UnsupportedProcessSignal"
    ),
    process_operation!(
        "ReservedProcessSignal",
        "error.reserved-signal",
        "ReservedProcessSignal"
    ),
    process_operation!(
        "InvalidArgumentEncoding",
        "error.argument-encoding",
        "InvalidArgumentEncoding"
    ),
    process_operation!(
        "InvalidEnvironmentName",
        "error.environment-name",
        "InvalidEnvironmentName"
    ),
    process_operation!(
        "InvalidEnvironmentEncoding",
        "error.environment-encoding",
        "InvalidEnvironmentEncoding"
    ),
    process_operation!(
        "CurrentDirectoryUnavailable",
        "error.current-directory",
        "CurrentDirectoryUnavailable"
    ),
    process_operation!("arguments", "arguments", "processArguments"),
    process_operation!("environment", "environment", "processEnvironment"),
    process_operation!("currentDirectory", "current-directory", "currentDirectory"),
    process_operation!("signals", "signals", "signals"),
    child_process_operation!("SearchPath", "executable.search-path"),
    child_process_operation!("ExecutablePath", "executable.path"),
    child_process_operation!("EmptyExecutableName", "config.empty-executable"),
    child_process_operation!(
        "ExecutableNameContainsSeparator",
        "config.executable-separator"
    ),
    child_process_operation!("ArgumentContainsNul", "config.argument-nul"),
    child_process_operation!("EnvironmentNameContainsNul", "config.environment-name-nul"),
    child_process_operation!(
        "EnvironmentValueContainsNul",
        "config.environment-value-nul"
    ),
    child_process_operation!("InvalidCaptureLimit", "config.capture-limit"),
    child_process_operation!("ChildStdout", "channel.stdout"),
    child_process_operation!("ChildStderr", "channel.stderr"),
    child_process_operation!("ChildSpawnFailed", "error.spawn"),
    child_process_operation!("ChildInputAfterClose", "error.input-after-close"),
    child_process_operation!("ChildOutputReadFailed", "error.output-read"),
    child_process_operation!("UnsupportedChildSignal", "error.unsupported-signal"),
    child_process_operation!("ChildInputFailed", "error.input"),
    child_process_operation!("ChildOutputLimitExceeded", "error.output-limit"),
    child_process_operation!("ChildWaitFailed", "error.wait"),
    child_process_operation!("ChildTerminationFailed", "error.termination"),
    child_process_operation!("ChildExited", "status.exited"),
    child_process_operation!("ChildSignaled", "status.signaled"),
    child_process_operation!("ChildHostTerminated", "status.host-terminated"),
    child_process_operation!("WriteChildStdin", "input.write"),
    child_process_operation!("CloseChildStdin", "input.close"),
    child_process_operation!("SignalChild", "input.signal"),
    child_process_operation!("KillChild", "input.kill"),
    child_process_operation!("ChildStdoutChunk", "event.stdout"),
    child_process_operation!("ChildStderrChunk", "event.stderr"),
    child_process_operation!("ChildExitedWith", "event.exited"),
    child_process_operation!("command", "command", 1),
    child_process_operation!("addArgument", "add-argument", 2),
    child_process_operation!("addArguments", "add-arguments", 2),
    child_process_operation!("inDirectory", "in-directory", 2),
    child_process_operation!("setEnvironment", "set-environment", 3),
    child_process_operation!("unsetEnvironment", "unset-environment", 2),
    child_process_operation!("clearEnvironment", "clear-environment", 1),
    child_process_operation!("terminationGrace", "termination-grace", 2),
    child_process_operation!("outputBuffer", "output-buffer", 2),
    child_process_operation!("captureLimit", "capture-limit", 1),
    child_process_operation!("defaultCaptureLimit", "default-capture-limit", 1),
    child_process_operation!("runStreaming", "run-streaming", 2),
    child_process_operation!("runCaptured", "run-captured", 3),
    child_process_operation!("runInherited", "run-inherited", 1),
    random_operation!("EmptyRandomIntRange", "error.empty-range"),
    random_operation!("InvalidProbability", "error.invalid-probability"),
    random_operation!("NonPositiveRandomSize", "config.non-positive-size"),
    random_operation!("RandomSizeTooLarge", "config.size-too-large"),
    random_operation!("randomSize", "config.size"),
    random_operation!("algorithmId", "algorithm-id"),
    random_operation!("nextBool", "next-bool"),
    random_operation!("nextInt", "next-int"),
    random_operation!("intBetween", "int-between"),
    random_operation!("unitFloat", "unit-float"),
    random_operation!("chance", "chance"),
    random_operation!("randomBytes", "bytes"),
    random_operation!("choose", "choose"),
    random_operation!("shuffle", "shuffle"),
    entropy_operation!("NonPositiveEntropySize", "config.non-positive-size"),
    entropy_operation!("EntropySizeTooLarge", "config.size-too-large"),
    entropy_operation!("EntropyUnavailable", "error.unavailable"),
    entropy_operation!("EntropyReadFailure", "error.read-failure"),
    entropy_operation!("entropySize", "config.size"),
    entropy_operation!("secureBytes", "secure-bytes"),
    non_empty_list_operation!("singleton", "singleton", "singleton", 1),
    non_empty_list_operation!("cons", "cons", "consNonEmpty", 2),
    non_empty_list_operation!("fromList", "from-list", "fromListNonEmpty", 1),
    non_empty_list_operation!("toList", "to-list", "toListNonEmpty", 1),
    non_empty_list_operation!("head", "head", "headNonEmpty", 1),
    non_empty_list_operation!("tail", "tail", "tailNonEmpty", 1),
    non_empty_list_operation!("reduce1", "reduce1", "reduce1NonEmpty", 2),
    operation!(
        "std/clock::now",
        "clock.now",
        "_ssrg_clock_now",
        "@seseragi/runtime/clock",
        "now"
    ),
    RuntimeProviderServiceOperation {
        source_arity: Some(1),
        ..operation!(
            "std/clock::sleep",
            "clock.sleep",
            "_ssrg_clock_sleep",
            "@seseragi/runtime/clock",
            "sleep"
        )
    },
    operation!(
        "std/time::databaseVersion",
        "time.database-version",
        "_ssrg_time_databaseVersion",
        "@seseragi/runtime/time",
        "databaseVersion"
    ),
    operation!(
        "std/time::loadTimeZone",
        "time.load-zone",
        "_ssrg_time_loadTimeZone",
        "@seseragi/runtime/time",
        "loadTimeZone"
    ),
    path_operation!("EmptyPath", "error.empty"),
    path_operation!("PathContainsNul", "error.nul"),
    path_operation!("PathContainsBackslash", "error.backslash"),
    path_operation!("InvalidDriveRoot", "error.drive-root"),
    path_operation!("InvalidUncRoot", "error.unc-root"),
    path_operation!("InvalidPathSegment", "error.segment"),
    path_operation!("AbsoluteChildPath", "error.absolute-child"),
    path_operation!("parse", "parse"),
    path_operation!("render", "render"),
    path_operation!("current", "current"),
    path_operation!("isAbsolute", "is-absolute"),
    path_operation!("normalize", "normalize"),
    path_operation!("join", "join"),
    path_operation!("child", "child"),
    path_operation!("parent", "parent"),
    path_operation!("fileName", "file-name"),
    path_operation!("extension", "extension"),
    filesystem_operation!("RegularFile", "file-type.regular"),
    filesystem_operation!("Directory", "file-type.directory"),
    filesystem_operation!("SymbolicLink", "file-type.symbolic-link"),
    filesystem_operation!("OtherFileType", "file-type.other"),
    filesystem_operation!("ReadFile", "operation.read-file"),
    filesystem_operation!("WriteFile", "operation.write-file"),
    filesystem_operation!("OpenDirectory", "operation.open-directory"),
    filesystem_operation!("ReadMetadata", "operation.read-metadata"),
    filesystem_operation!("CreateDirectory", "operation.create-directory"),
    filesystem_operation!("RemovePath", "operation.remove-path"),
    filesystem_operation!("MovePath", "operation.move-path"),
    filesystem_operation!("CanonicalizePath", "operation.canonicalize"),
    filesystem_operation!("CreateTemporary", "operation.create-temporary"),
    filesystem_operation!("FileNotFound", "error.not-found"),
    filesystem_operation!("FileAlreadyExists", "error.already-exists"),
    filesystem_operation!("PermissionDenied", "error.permission-denied"),
    filesystem_operation!("NotADirectory", "error.not-directory"),
    filesystem_operation!("IsADirectory", "error.is-directory"),
    filesystem_operation!("DirectoryNotEmpty", "error.directory-not-empty"),
    filesystem_operation!("SymbolicLinkLoop", "error.symbolic-link-loop"),
    filesystem_operation!("CrossDeviceMove", "error.cross-device"),
    filesystem_operation!("PathNotSupported", "error.path-not-supported"),
    filesystem_operation!("FileSystemUnavailable", "error.unavailable"),
    filesystem_operation!("OtherFileSystemError", "error.other"),
    filesystem_operation!("Replace", "write-mode.replace"),
    filesystem_operation!("CreateNew", "write-mode.create-new"),
    filesystem_operation!("Append", "write-mode.append"),
    filesystem_operation!("FileAccessFailure", "text-error.access"),
    filesystem_operation!("FileUtf8Failure", "text-error.utf8"),
    filesystem_operation!("exists", "exists"),
    filesystem_operation!("metadata", "metadata"),
    filesystem_operation!("symlinkMetadata", "symlink-metadata"),
    filesystem_operation!("canonicalize", "canonicalize"),
    filesystem_operation!("readBytes", "read-bytes"),
    filesystem_operation!("readTextUtf8", "read-text-utf8"),
    filesystem_operation!("readChunks", "read-chunks"),
    filesystem_operation!("writeBytes", "write-bytes"),
    filesystem_operation!("writeTextUtf8", "write-text-utf8"),
    filesystem_operation!("writeChunks", "write-chunks"),
    filesystem_operation!("writeAtomic", "write-atomic"),
    filesystem_operation!("list", "list"),
    filesystem_operation!("createDirectory", "create-directory"),
    filesystem_operation!("createDirectories", "create-directories"),
    filesystem_operation!("removeFile", "remove-file"),
    filesystem_operation!("removeDirectory", "remove-directory"),
    filesystem_operation!("move", "move"),
    filesystem_operation!("withTemporaryDirectory", "temporary-directory"),
    filesystem_operation!("withTemporaryFile", "temporary-file"),
    navigation_operation!("InvalidUrl", "error.invalid-url"),
    navigation_operation!("UnsupportedUrlScheme", "error.unsupported-scheme"),
    navigation_operation!("UrlContainsUserInfo", "error.user-info"),
    navigation_operation!("InvalidPercentEncoding", "error.percent-encoding"),
    navigation_operation!("CrossOriginNavigation", "failure.cross-origin"),
    navigation_operation!("NavigationUnavailable", "failure.unavailable"),
    navigation_operation!("NavigationSecurityFailure", "failure.security"),
    navigation_operation!("parseUrl", "url.parse"),
    navigation_operation!("resolveUrl", "url.resolve"),
    navigation_operation!("renderUrl", "url.render"),
    navigation_operation!("urlOrigin", "url.origin"),
    navigation_operation!("pathSegments", "url.path-segments"),
    navigation_operation!("withPathSegments", "url.with-path-segments"),
    navigation_operation!("urlQuery", "url.query"),
    navigation_operation!("withQuery", "url.with-query"),
    navigation_operation!("urlFragment", "url.fragment"),
    navigation_operation!("withFragment", "url.with-fragment"),
    navigation_operation!("withoutFragment", "url.without-fragment"),
    navigation_operation!("emptyQuery", "query.empty"),
    navigation_operation!("parseQuery", "query.parse"),
    navigation_operation!("appendQuery", "query.append"),
    navigation_operation!("setQuery", "query.set"),
    navigation_operation!("removeQuery", "query.remove"),
    navigation_operation!("queryValues", "query.values"),
    navigation_operation!("queryEntries", "query.entries"),
    navigation_operation!("renderQuery", "query.render"),
    navigation_operation!("toWebUrl", "url.to-web-url"),
    navigation_operation!("locationUrl", "location.url"),
    navigation_operation!("current", "current"),
    navigation_operation!("push", "push"),
    navigation_operation!("replace", "replace"),
    navigation_operation!("back", "back"),
    navigation_operation!("forward", "forward"),
    navigation_operation!("locationSignal", "location-signal"),
    navigation_operation!("errorMessage", "error-message"),
    storage_operation!("Local", "area.local"),
    storage_operation!("Session", "area.session"),
    storage_operation!("StorageQuotaExceeded", "failure.quota"),
    storage_operation!("StorageSecurityFailure", "failure.security"),
    storage_operation!("StorageUnavailable", "failure.unavailable"),
    storage_operation!("get", "get"),
    storage_operation!("set", "set"),
    storage_operation!("remove", "remove"),
    storage_operation!("clear", "clear"),
    storage_operation!("keys", "keys"),
    storage_operation!("errorMessage", "error-message"),
    http_operation!("InvalidHttpUrl", "error.invalid-url"),
    http_operation!("UnsupportedHttpScheme", "error.unsupported-scheme"),
    http_operation!("HttpUrlContainsUserInfo", "error.url-user-info"),
    http_operation!("HttpUrlContainsFragment", "error.url-fragment"),
    http_operation!("InvalidHttpMethod", "error.invalid-method"),
    http_operation!("InvalidHeaderName", "error.invalid-header-name"),
    http_operation!("InvalidHeaderValue", "error.invalid-header-value"),
    http_operation!("ManagedHttpHeader", "error.managed-header"),
    http_operation!("InvalidHttpStatus", "error.invalid-status"),
    http_operation!("InvalidHttpBodyLimit", "error.invalid-body-limit"),
    http_operation!("HttpDnsFailure", "failure.dns"),
    http_operation!("HttpConnectionFailure", "failure.connection"),
    http_operation!("HttpTlsFailure", "failure.tls"),
    http_operation!("HttpProtocolFailure", "failure.protocol"),
    http_operation!("HttpRequestBodyFailure", "failure.request-body"),
    http_operation!("HttpRequestLengthMismatch", "failure.length-mismatch"),
    http_operation!(
        "HttpResponseBodyLimitExceeded",
        "failure.response-body-limit"
    ),
    http_operation!("HttpClientUnavailable", "failure.unavailable"),
    http_operation!("HttpVersionUnknown", "version.unknown"),
    http_operation!("Http1_0", "version.http-1-0"),
    http_operation!("Http1_1", "version.http-1-1"),
    http_operation!("Http2", "version.http-2"),
    http_operation!("Http3", "version.http-3"),
    http_operation!("InformationalResponse", "event.informational"),
    http_operation!("ResponseStarted", "event.response-started"),
    http_operation!("ResponseBodyChunk", "event.body-chunk"),
    http_operation!("ResponseTrailers", "event.trailers"),
    http_operation!("get", "method.get"),
    http_operation!("head", "method.head"),
    http_operation!("post", "method.post"),
    http_operation!("put", "method.put"),
    http_operation!("patch", "method.patch"),
    http_operation!("delete", "method.delete"),
    http_operation!("options", "method.options"),
    http_operation!("connect", "method.connect"),
    http_operation!("trace", "method.trace"),
    http_operation!("customMethod", "method.custom"),
    http_operation!("methodText", "method.text"),
    http_operation!("status", "status.build"),
    http_operation!("statusCode", "status.code"),
    http_operation!("isInformational", "status.informational"),
    http_operation!("isSuccess", "status.success"),
    http_operation!("isRedirection", "status.redirection"),
    http_operation!("isClientError", "status.client-error"),
    http_operation!("isServerError", "status.server-error"),
    http_operation!("parseUrl", "url.parse"),
    http_operation!("renderUrl", "url.render"),
    http_operation!("emptyHeaders", "headers.empty"),
    http_operation!("appendHeader", "headers.append"),
    http_operation!("setHeader", "headers.set"),
    http_operation!("removeHeader", "headers.remove"),
    http_operation!("headerValues", "headers.values"),
    http_operation!("headerEntries", "headers.entries"),
    http_operation!("request", "request.create"),
    http_operation!("withRequestHeader", "request.with-header"),
    http_operation!("withoutRequestHeader", "request.without-header"),
    http_operation!("emptyBody", "body.empty"),
    http_operation!("bytesBody", "body.bytes"),
    http_operation!("streamBody", "body.stream"),
    http_operation!("exchange", "exchange"),
    http_operation!("bodyLimit", "body-limit.build"),
    http_operation!("defaultBodyLimit", "body-limit.default"),
    http_operation!("sendBytes", "send-bytes"),
    http_operation!("sendEmpty", "send-empty"),
    http_operation!("responseStatus", "response.status"),
    http_operation!("responseHeaders", "response.headers"),
    http_operation!("responseBody", "response.body"),
    operation!(
        "std/http::errorMessage",
        "http-client.errorMessage",
        "_ssrg_http_client_error_message",
        "@seseragi/runtime/http-client",
        "errorMessage"
    ),
    operation!(
        "std/http/server::requestMethod",
        "http-server.request-method",
        "_ssrg_http_server_requestMethod",
        "@seseragi/runtime/http-server",
        "requestMethod"
    ),
    operation!(
        "std/http/server::requestUrl",
        "http-server.request-url",
        "_ssrg_http_server_requestUrl",
        "@seseragi/runtime/http-server",
        "requestUrl"
    ),
    operation!(
        "std/http/server::requestPath",
        "http-server.request-path",
        "_ssrg_http_server_requestPath",
        "@seseragi/runtime/http-server",
        "requestPath"
    ),
    operation!(
        "std/http/server::requestQuery",
        "http-server.request-query",
        "_ssrg_http_server_requestQuery",
        "@seseragi/runtime/http-server",
        "requestQuery"
    ),
    operation!(
        "std/http/server::requestHeaders",
        "http-server.request-headers",
        "_ssrg_http_server_requestHeaders",
        "@seseragi/runtime/http-server",
        "requestHeaders"
    ),
    operation!(
        "std/http/server::requestHeaderValues",
        "http-server.request-header-values",
        "_ssrg_http_server_requestHeaderValues",
        "@seseragi/runtime/http-server",
        "requestHeaderValues"
    ),
    operation!(
        "std/http/server::requestBody",
        "http-server.request-body",
        "_ssrg_http_server_requestBody",
        "@seseragi/runtime/http-server",
        "requestBody"
    ),
    operation!(
        "std/http/server::header",
        "http-server.header",
        "_ssrg_http_server_header",
        "@seseragi/runtime/http-server",
        "header"
    ),
    operation!(
        "std/http/server::emptyResponse",
        "http-server.empty-response",
        "_ssrg_http_server_emptyResponse",
        "@seseragi/runtime/http-server",
        "emptyResponse"
    ),
    operation!(
        "std/http/server::bytesResponse",
        "http-server.bytes-response",
        "_ssrg_http_server_bytesResponse",
        "@seseragi/runtime/http-server",
        "bytesResponse"
    ),
    operation!(
        "std/http/server::streamResponse",
        "http-server.stream-response",
        "_ssrg_http_server_streamResponse",
        "@seseragi/runtime/http-server",
        "streamResponse"
    ),
    operation!(
        "std/http/server::textResponse",
        "http-server.text-response",
        "_ssrg_http_server_textResponse",
        "@seseragi/runtime/http-server",
        "textResponse"
    ),
    operation!(
        "std/http/server::jsonResponse",
        "http-server.jsonResponse",
        "_ssrg_http_server_jsonResponse",
        "@seseragi/runtime/http-server",
        "jsonResponse"
    ),
    operation!(
        "std/http/server::pureHandler",
        "http-server.pure-handler",
        "_ssrg_http_server_pureHandler",
        "@seseragi/runtime/http-server",
        "pureHandler"
    ),
    operation!(
        "std/http/server::recoverHandler",
        "http-server.recover-handler",
        "_ssrg_http_server_recoverHandler",
        "@seseragi/runtime/http-server",
        "recoverHandler"
    ),
    operation!(
        "std/http/server::errorMessage",
        "http-server.errorMessage",
        "_ssrg_http_server_errorMessage",
        "@seseragi/runtime/http-server",
        "errorMessage"
    ),
    operation!(
        "std/http/server::listen",
        "http-server.listen",
        "_ssrg_http_server_listen",
        "@seseragi/runtime/http-server",
        "listen"
    ),
    operation!(
        "std/http/server::serveOnce",
        "http-server.serveOnce",
        "_ssrg_http_server_serveOnce",
        "@seseragi/runtime/http-server",
        "serveOnce"
    ),
    operation!(
        "std/http/server::close",
        "http-server.close",
        "_ssrg_http_server_close",
        "@seseragi/runtime/http-server",
        "close"
    ),
    multipart_operation!("InvalidMultipartFieldName", "error.field-name"),
    multipart_operation!("InvalidMultipartFileName", "error.file-name"),
    multipart_operation!("InvalidMultipartMimeType", "error.mime-type"),
    multipart_operation!("empty", "empty"),
    multipart_operation!("appendText", "append-text"),
    multipart_operation!("appendBytes", "append-bytes"),
    multipart_operation!("appendBody", "append-body"),
    multipart_operation!("contentType", "content-type"),
    multipart_operation!("body", "body"),
    web_file_operation!("InvalidBlobMimeType", "error.mime-type"),
    web_file_operation!("BlobReadLimitExceeded", "error.limit"),
    web_file_operation!("BlobReadFailure", "error.read"),
    web_file_operation!("fromBytes", "from-bytes"),
    web_file_operation!("asBlob", "as-blob"),
    web_file_operation!("name", "name"),
    web_file_operation!("mimeType", "mime-type"),
    web_file_operation!("sizeBytes", "size-bytes"),
    web_file_operation!("lastModifiedMillis", "last-modified"),
    web_file_operation!("readBytes", "read-bytes"),
    web_file_operation!("readChunks", "read-chunks"),
    web_file_operation!("body", "body"),
    sse_operation!("InvalidSseEventName", "error.invalid-event-name"),
    sse_operation!("InvalidSseEventId", "error.invalid-event-id"),
    sse_operation!("InvalidSseRetryMillis", "error.invalid-retry"),
    sse_operation!("InvalidSseComment", "error.invalid-comment"),
    sse_operation!("InvalidSseDecodeLimit", "error.invalid-limit"),
    sse_operation!("SseUnexpectedStatus", "failure.status"),
    sse_operation!("SseInvalidContentType", "failure.content-type"),
    sse_operation!("SseInvalidUtf8", "failure.utf8"),
    sse_operation!("SseEventTooLarge", "failure.event-too-large"),
    sse_operation!("SseMalformedId", "failure.id"),
    sse_operation!("SseMalformedRetry", "failure.retry"),
    sse_operation!("SseMalformedHttpEvents", "failure.http-events"),
    sse_operation!("event", "event.create"),
    sse_operation!("withEventName", "event.with-name"),
    sse_operation!("withId", "event.with-id"),
    sse_operation!("withRetryMillis", "event.with-retry"),
    sse_operation!("eventData", "event.data"),
    sse_operation!("eventName", "event.name"),
    sse_operation!("eventId", "event.id"),
    sse_operation!("eventRetryMillis", "event.retry"),
    sse_operation!("encode", "encode"),
    sse_operation!("keepAlive", "keepalive"),
    sse_operation!("decodeLimit", "decode-limit.build"),
    sse_operation!("defaultDecodeLimit", "decode-limit.default"),
    sse_operation!("withLastEventId", "request.last-event-id"),
    sse_operation!("events", "events"),
    sse_operation!("response", "response"),
    operation!(
        "std/websocket::connect",
        "websocket.connect",
        "_ssrg_websocket_connect",
        "@seseragi/runtime/websocket",
        "connect"
    ),
    operation!(
        "std/websocket::messages",
        "websocket.messages",
        "_ssrg_websocket_messages",
        "@seseragi/runtime/websocket",
        "messages"
    ),
    operation!(
        "std/websocket::sendText",
        "websocket.send-text",
        "_ssrg_websocket_sendText",
        "@seseragi/runtime/websocket",
        "sendText"
    ),
    operation!(
        "std/websocket::sendBytes",
        "websocket.send-bytes",
        "_ssrg_websocket_sendBytes",
        "@seseragi/runtime/websocket",
        "sendBytes"
    ),
    operation!(
        "std/websocket::closeConnection",
        "websocket.close-connection",
        "_ssrg_websocket_closeConnection",
        "@seseragi/runtime/websocket",
        "closeConnection"
    ),
    operation!(
        "std/websocket::selectedProtocol",
        "websocket.selected-protocol",
        "_ssrg_websocket_selectedProtocol",
        "@seseragi/runtime/websocket",
        "selectedProtocol"
    ),
    operation!(
        "std/websocket::foldEvent",
        "websocket.fold-event",
        "_ssrg_websocket_foldEvent",
        "@seseragi/runtime/websocket",
        "foldEvent"
    ),
    operation!(
        "std/websocket::closeCode",
        "websocket.close-code",
        "_ssrg_websocket_closeCode",
        "@seseragi/runtime/websocket",
        "closeCode"
    ),
    operation!(
        "std/websocket::closeReason",
        "websocket.close-reason",
        "_ssrg_websocket_closeReason",
        "@seseragi/runtime/websocket",
        "closeReason"
    ),
    operation!(
        "std/websocket::closeWasClean",
        "websocket.close-clean",
        "_ssrg_websocket_closeWasClean",
        "@seseragi/runtime/websocket",
        "closeWasClean"
    ),
    operation!(
        "std/websocket::InvalidWebSocketUrl",
        "websocket.error.invalid-url",
        "_ssrg_websocket_InvalidWebSocketUrl",
        "@seseragi/runtime/websocket",
        "InvalidWebSocketUrl"
    ),
    operation!(
        "std/websocket::WebSocketConnectionFailed",
        "websocket.error.connection-failed",
        "_ssrg_websocket_WebSocketConnectionFailed",
        "@seseragi/runtime/websocket",
        "WebSocketConnectionFailed"
    ),
    operation!(
        "std/websocket::WebSocketProtocolMismatch",
        "websocket.error.protocol-mismatch",
        "_ssrg_websocket_WebSocketProtocolMismatch",
        "@seseragi/runtime/websocket",
        "WebSocketProtocolMismatch"
    ),
    operation!(
        "std/websocket::WebSocketSendFailed",
        "websocket.error.send-failed",
        "_ssrg_websocket_WebSocketSendFailed",
        "@seseragi/runtime/websocket",
        "WebSocketSendFailed"
    ),
    operation!(
        "std/websocket::WebSocketBufferOverflow",
        "websocket.error.buffer-overflow",
        "_ssrg_websocket_WebSocketBufferOverflow",
        "@seseragi/runtime/websocket",
        "WebSocketBufferOverflow"
    ),
    operation!(
        "std/websocket::WebSocketClosed",
        "websocket.error.closed",
        "_ssrg_websocket_WebSocketClosed",
        "@seseragi/runtime/websocket",
        "WebSocketClosed"
    ),
    operation!(
        "std/websocket::errorMessage",
        "websocket.error-message",
        "_ssrg_websocket_errorMessage",
        "@seseragi/runtime/websocket",
        "errorMessage"
    ),
    operation!(
        "std/websocket/server::listen",
        "websocket.server-listen",
        "_ssrg_websocket_server_listen",
        "@seseragi/runtime/websocket",
        "listen"
    ),
    operation!(
        "std/websocket/server::closeServer",
        "websocket.server-close",
        "_ssrg_websocket_server_closeServer",
        "@seseragi/runtime/websocket",
        "closeServer"
    ),
    postgres_operation!("textValue", "value.text"),
    postgres_operation!("intValue", "value.int"),
    postgres_operation!("floatValue", "value.float"),
    postgres_operation!("boolValue", "value.bool"),
    postgres_operation!("bytesValue", "value.bytes"),
    postgres_operation!("nullValue", "value.null"),
    postgres_operation!("emptyValues", "value.empty"),
    postgres_operation!("string", "decoder.string"),
    postgres_operation!("int", "decoder.int"),
    postgres_operation!("float", "decoder.float"),
    postgres_operation!("bool", "decoder.bool"),
    postgres_operation!("bytes", "decoder.bytes"),
    postgres_operation!("openPool", "pool.open"),
    postgres_operation!("query", "query"),
    postgres_operation!("transactionQuery", "transaction.query"),
    postgres_operation!("transaction", "transaction.run"),
    postgres_operation!("transactionEither", "transaction.run-either"),
    postgres_operation!("openCursor", "cursor.open"),
    postgres_operation!("fetch", "cursor.fetch"),
    postgres_operation!("closeCursor", "cursor.close"),
    postgres_operation!("closePool", "pool.close"),
    sqlite_operation!("textValue", "value.text"),
    sqlite_operation!("intValue", "value.int"),
    sqlite_operation!("floatValue", "value.float"),
    sqlite_operation!("boolValue", "value.bool"),
    sqlite_operation!("bytesValue", "value.bytes"),
    sqlite_operation!("nullValue", "value.null"),
    sqlite_operation!("emptyValues", "value.empty"),
    sqlite_operation!("string", "decoder.string"),
    sqlite_operation!("int", "decoder.int"),
    sqlite_operation!("float", "decoder.float"),
    sqlite_operation!("bool", "decoder.bool"),
    sqlite_operation!("bytes", "decoder.bytes"),
    sqlite_operation!("openMemory", "database.open-memory"),
    sqlite_operation!("openFile", "database.open-file"),
    sqlite_operation!("query", "query"),
    sqlite_operation!("execute", "execute"),
    sqlite_operation!("transactionQuery", "transaction.query"),
    sqlite_operation!("transactionExecute", "transaction.execute"),
    sqlite_operation!("transactionThen", "transaction.then"),
    sqlite_operation!("transaction", "transaction.run"),
    sqlite_operation!("transactionEither", "transaction.run-either"),
    sqlite_operation!("close", "database.close"),
    d1_operation!("textValue", "value.text"),
    d1_operation!("intValue", "value.int"),
    d1_operation!("floatValue", "value.float"),
    d1_operation!("boolValue", "value.bool"),
    d1_operation!("bytesValue", "value.bytes"),
    d1_operation!("nullValue", "value.null"),
    d1_operation!("emptyValues", "value.empty"),
    d1_operation!("string", "decoder.string"),
    d1_operation!("int", "decoder.int"),
    d1_operation!("float", "decoder.float"),
    d1_operation!("bool", "decoder.bool"),
    d1_operation!("bytes", "decoder.bytes"),
    d1_operation!("query", "query"),
    d1_operation!("execute", "execute"),
    d1_operation!("batch", "batch.run"),
    d1_operation!("batchRows", "batch.rows"),
];

/// Source stages of standard operations whose runtime export takes those
/// parameters positionally. A call with fewer arguments waits for the rest
/// instead of calling the export early. Checked against the runtime exports
/// and the standard interface by `multi_stage_standard_operations_*` below.
const SOURCE_ARITIES: &[(&str, usize)] = &[
    ("std/console::printValue", 1),
    ("std/random::intBetween", 2),
    ("std/path::join", 2),
    ("std/path::child", 2),
    ("std/fs::readChunks", 2),
    ("std/fs::writeBytes", 3),
    ("std/fs::writeTextUtf8", 3),
    ("std/fs::writeChunks", 3),
    ("std/fs::writeAtomic", 2),
    ("std/fs::move", 2),
    ("std/fs::withTemporaryDirectory", 2),
    ("std/fs::withTemporaryFile", 2),
    ("std/web/navigation::resolveUrl", 2),
    ("std/web/navigation::withPathSegments", 2),
    ("std/web/navigation::withQuery", 2),
    ("std/web/navigation::withFragment", 2),
    ("std/web/navigation::appendQuery", 3),
    ("std/web/navigation::setQuery", 3),
    ("std/web/navigation::removeQuery", 2),
    ("std/web/navigation::queryValues", 2),
    ("std/web/storage::get", 2),
    ("std/web/storage::set", 3),
    ("std/web/storage::remove", 2),
    ("std/http::appendHeader", 3),
    ("std/http::setHeader", 3),
    ("std/http::removeHeader", 2),
    ("std/http::headerValues", 2),
    ("std/http::request", 2),
    ("std/http::withRequestHeader", 3),
    ("std/http::withoutRequestHeader", 2),
    ("std/http::exchange", 2),
    ("std/http::sendBytes", 3),
    ("std/http::sendEmpty", 2),
    ("std/http/server::requestHeaderValues", 2),
    ("std/http/server::header", 2),
    ("std/http/server::emptyResponse", 2),
    ("std/http/server::bytesResponse", 3),
    ("std/http/server::streamResponse", 3),
    ("std/http/server::textResponse", 3),
    ("std/http/server::jsonResponse", 3),
    ("std/http/server::pureHandler", 1),
    ("std/http/server::recoverHandler", 2),
    ("std/http/multipart::appendText", 3),
    ("std/http/multipart::appendBytes", 5),
    ("std/http/multipart::appendBody", 5),
    ("std/web/file::fromBytes", 2),
    ("std/web/file::readBytes", 2),
    ("std/sse::withEventName", 2),
    ("std/sse::withId", 2),
    ("std/sse::withRetryMillis", 2),
    ("std/sse::withLastEventId", 2),
    ("std/sse::events", 2),
    ("std/sse::response", 2),
    ("std/websocket::sendText", 2),
    ("std/websocket::sendBytes", 2),
    ("std/websocket::closeConnection", 3),
    ("std/websocket::foldEvent", 4),
];

fn with_source_arity(
    mut operation: RuntimeProviderServiceOperation,
) -> RuntimeProviderServiceOperation {
    if operation.source_arity.is_none() {
        operation.source_arity = SOURCE_ARITIES
            .iter()
            .find(|(canonical, _)| *canonical == operation.canonical)
            .map(|(_, arity)| *arity);
    }
    operation
}

pub(crate) fn runtime_provider_service_operation(
    canonical: &str,
) -> Option<RuntimeProviderServiceOperation> {
    let normalized = stable_package_operation_identity(canonical);
    OPERATIONS
        .iter()
        .copied()
        .find(|operation| operation.canonical == canonical || operation.canonical == normalized)
        .map(with_source_arity)
}

fn stable_package_operation_identity(canonical: &str) -> String {
    let Some((package, tail)) = canonical.split_once("::") else {
        return canonical.to_owned();
    };
    let Some((name, version)) = package.rsplit_once('@') else {
        return canonical.to_owned();
    };
    if semver::Version::parse(version).is_err() {
        return canonical.to_owned();
    }
    let Some((module, operation)) = tail.rsplit_once("::") else {
        return canonical.to_owned();
    };
    if module == "lib" {
        format!("{name}::{operation}")
    } else {
        format!("{name}/{module}::{operation}")
    }
}

pub(crate) fn runtime_provider_service_value_operation(
    name: &str,
    type_ref: &CoreType,
) -> Option<RuntimeProviderServiceOperation> {
    if let Some(operation) = runtime_provider_service_operation(name) {
        return Some(operation);
    }
    let is_navigation_query = matches!(type_ref, CoreType::ExternalNamed { canonical, .. } if canonical == "std/web/navigation::Query");
    if is_navigation_query && name.contains('.') {
        let member = name.rsplit('.').next()?;
        return OPERATIONS.iter().copied().find(|operation| {
            operation.runtime_feature == "web.navigation.query.empty"
                && operation.canonical.rsplit_once("::").map(|(_, name)| name) == Some(member)
        });
    }
    let is_http_method = matches!(type_ref, CoreType::ExternalNamed { canonical, .. } if canonical == "std/http::Method");
    if !is_http_method || !name.contains('.') {
        return None;
    }
    let member = name.rsplit('.').next()?;
    OPERATIONS
        .iter()
        .copied()
        .find(|operation| {
            operation.runtime_feature.starts_with("http-client.method.")
                && operation.canonical.rsplit_once("::").map(|(_, name)| name) == Some(member)
        })
        .map(with_source_arity)
}

pub(crate) fn runtime_provider_service_operation_for_feature(
    feature: &str,
) -> Option<RuntimeProviderServiceOperation> {
    OPERATIONS
        .iter()
        .copied()
        .find(|operation| operation.runtime_feature == feature)
        .map(with_source_arity)
}
use crate::CoreType;

#[cfg(test)]
mod tests {
    use super::runtime_provider_service_operation;

    /// The number of parameters of `export function name(...)` in a runtime
    /// TypeScript source, counting only top-level commas.
    fn runtime_export_parameters(source: &str, name: &str) -> Option<usize> {
        let start = source
            .find(&format!("export function {name}<"))
            .or_else(|| source.find(&format!("export function {name}(")))?;
        let bytes = source.as_bytes();
        let mut index = start + "export function ".len() + name.len();
        if bytes[index] == b'<' {
            let mut depth = 0;
            loop {
                match bytes[index] {
                    b'<' => depth += 1,
                    b'>' if bytes[index - 1] != b'=' => depth -= 1,
                    _ => {}
                }
                index += 1;
                if depth == 0 {
                    break;
                }
            }
        }
        assert_eq!(bytes[index], b'(', "{name}");
        let open = index + 1;
        let mut depth = 1;
        let mut commas = 0;
        index = open;
        while depth > 0 {
            match bytes[index] {
                b'(' | b'[' | b'{' | b'<' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                b'>' if bytes[index - 1] != b'=' => depth -= 1,
                b',' if depth == 1 => commas += 1,
                _ => {}
            }
            index += 1;
        }
        let parameters = source[open..index - 1].trim();
        Some(if parameters.is_empty() {
            0
        } else if parameters.ends_with(',') {
            commas
        } else {
            commas + 1
        })
    }

    #[test]
    fn multi_stage_standard_operations_take_their_source_stages_from_the_runtime_export() {
        use seseragi_syntax::InterfaceType;

        let runtime = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/ts/src");
        let mut certified = 0;
        for operation in super::OPERATIONS {
            let operation = runtime_provider_service_operation(operation.canonical).unwrap();
            let Some((module, _)) = operation.canonical.rsplit_once("::") else {
                continue;
            };
            let Some(target) = seseragi_project::standard_module_target(module) else {
                continue;
            };
            let export = target
                .interface()
                .exports
                .iter()
                .find(|export| export.symbol == operation.canonical)
                .unwrap();
            let mut remaining = &export.scheme.type_ref;
            let mut stages = 0;
            while let InterfaceType::Function { result, .. } = remaining {
                stages += 1;
                remaining = result;
            }
            // A call with fewer arguments than the runtime export takes must
            // wait for the rest, so every multi-stage source has its arity.
            if stages < 2 || !export.scheme.constraints.is_empty() {
                continue;
            }
            // The runtime subpath names its TypeScript source file.
            let (_, file) = operation.module.rsplit_once('/').unwrap();
            let source = std::fs::read_to_string(runtime.join(format!("{file}.ts")))
                .unwrap_or_else(|error| panic!("{file}: {error}"));
            let parameters = runtime_export_parameters(&source, operation.export_name)
                .unwrap_or_else(|| panic!("{} has no runtime export", operation.canonical));
            assert!(parameters <= stages, "{}", operation.canonical);
            assert_eq!(
                operation.source_arity,
                Some(parameters),
                "{}",
                operation.canonical
            );
            certified += 1;
        }
        assert!(certified > 60, "{certified}");
    }

    #[test]
    fn source_arities_name_existing_operations_once() {
        let mut seen = std::collections::BTreeSet::new();
        for (canonical, _) in super::SOURCE_ARITIES {
            assert!(seen.insert(*canonical), "{canonical}");
            let operation = super::OPERATIONS
                .iter()
                .find(|operation| operation.canonical == *canonical)
                .unwrap_or_else(|| panic!("{canonical}"));
            assert!(operation.source_arity.is_none(), "{canonical}");
        }
    }

    #[test]
    fn non_empty_list_source_stages_match_the_standard_interface() {
        use seseragi_syntax::InterfaceType;

        let target = seseragi_project::standard_module_target("std/non-empty-list").unwrap();
        for (name, arity) in [
            ("singleton", 1),
            ("cons", 2),
            ("fromList", 1),
            ("toList", 1),
            ("head", 1),
            ("tail", 1),
            ("reduce1", 2),
        ] {
            let canonical = format!("std/non-empty-list::{name}");
            let operation = runtime_provider_service_operation(&canonical).unwrap();
            let export = target
                .interface()
                .exports
                .iter()
                .find(|export| export.symbol == canonical)
                .unwrap();
            assert!(export.scheme.constraints.is_empty());
            let mut remaining = &export.scheme.type_ref;
            let mut actual = 0;
            while let InterfaceType::Function { result, .. } = remaining {
                actual += 1;
                remaining = result;
            }
            assert_eq!(actual, arity, "{canonical}");
            assert_eq!(operation.source_arity, Some(arity), "{canonical}");
            assert!(
                runtime_provider_service_operation(&format!("fixture/non-empty-list::{name}"))
                    .is_none()
            );
        }
    }

    #[test]
    fn child_process_source_stages_match_the_standard_interface() {
        use seseragi_syntax::InterfaceType;

        let target = seseragi_project::standard_module_target("std/child-process").unwrap();
        for (name, arity) in [
            ("command", 1),
            ("addArgument", 2),
            ("addArguments", 2),
            ("inDirectory", 2),
            ("setEnvironment", 3),
            ("unsetEnvironment", 2),
            ("clearEnvironment", 1),
            ("terminationGrace", 2),
            ("outputBuffer", 2),
            ("captureLimit", 1),
            ("defaultCaptureLimit", 1),
            ("runStreaming", 2),
            ("runCaptured", 3),
            ("runInherited", 1),
        ] {
            let canonical = format!("std/child-process::{name}");
            let operation = runtime_provider_service_operation(&canonical).unwrap();
            let export = target
                .interface()
                .exports
                .iter()
                .find(|export| export.symbol == canonical)
                .unwrap();
            assert!(export.scheme.constraints.is_empty());
            let mut remaining = &export.scheme.type_ref;
            let mut actual = 0;
            while let InterfaceType::Function { result, .. } = remaining {
                actual += 1;
                remaining = result;
            }
            assert_eq!(actual, arity, "{canonical}");
            assert_eq!(operation.source_arity, Some(arity), "{canonical}");
            assert!(
                runtime_provider_service_operation(&format!("fixture/child-process::{name}"))
                    .is_none()
            );
        }
        assert!(
            runtime_provider_service_operation("std/child-process::SearchPath")
                .unwrap()
                .source_arity
                .is_none()
        );
    }

    #[test]
    fn clock_sleep_source_stage_matches_the_canonical_interface() {
        use seseragi_syntax::InterfaceType;

        let operation = runtime_provider_service_operation("std/clock::sleep").unwrap();
        let target = seseragi_project::standard_module_target("std/clock").unwrap();
        let export = target
            .interface()
            .exports
            .iter()
            .find(|export| export.symbol == operation.canonical)
            .unwrap();
        assert_eq!(export.declaration_kind.as_deref(), Some("effect-function"));
        assert!(export.scheme.type_parameters.is_empty());
        assert!(export.scheme.constraints.is_empty());
        let InterfaceType::Function { parameter, result } = &export.scheme.type_ref else {
            panic!("{export:?}");
        };
        assert!(matches!(parameter.as_ref(), InterfaceType::ExternalNamed {
            canonical, arguments, ..
        } if canonical == "std/time::Duration" && arguments.is_empty()));
        assert!(!matches!(result.as_ref(), InterfaceType::Function { .. }));
        assert_eq!(operation.source_arity, Some(1));
        assert!(runtime_provider_service_operation("fixture/clock::sleep").is_none());
        assert!(runtime_provider_service_operation("std/clock::now")
            .unwrap()
            .source_arity
            .is_none());
    }

    #[test]
    fn database_decoders_do_not_have_a_map2_runtime_operation() {
        for identity in [
            "seseragi/postgres::map2",
            "seseragi/postgres@0.1.0::lib::map2",
            "seseragi/sqlite::map2",
            "seseragi/sqlite@0.1.0::lib::map2",
        ] {
            assert!(
                runtime_provider_service_operation(identity).is_none(),
                "{identity} unexpectedly resolved to a dedicated runtime operation"
            );
        }
    }
}
