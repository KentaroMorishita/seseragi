#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RuntimeDisplayDictionary {
    pub(crate) semantic_identity: &'static str,
    pub(crate) runtime_feature: &'static str,
    pub(crate) local_name: &'static str,
    pub(crate) module: &'static str,
    pub(crate) export_name: &'static str,
    pub(crate) source_map_name: &'static str,
}

macro_rules! display_dictionary {
    ($identity:literal, $feature:literal, $local:literal, $export:literal) => {
        RuntimeDisplayDictionary {
            semantic_identity: $identity,
            runtime_feature: $feature,
            local_name: $local,
            module: "@seseragi/runtime/show",
            export_name: $export,
            source_map_name: $export,
        }
    };
}

const RUNTIME_DISPLAY_DICTIONARIES: &[RuntimeDisplayDictionary] = &[
    display_dictionary!(
        "Show<std/int::IntParseError>",
        "core.int.parse-error.show",
        "_ssrg_intParseErrorShow",
        "intParseErrorShow"
    ),
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/benchmark::BenchmarkFailure>",
        runtime_feature: "benchmark.failure.show",
        local_name: "_ssrg_benchmarkFailureShow",
        module: "@seseragi/runtime/benchmark",
        export_name: "benchmarkFailureShow",
        source_map_name: "benchmarkFailureShow",
    },
    display_dictionary!(
        "Show<std/decimal::Decimal>",
        "core.decimal.show",
        "_ssrg_decimalShow",
        "decimalShow"
    ),
    display_dictionary!(
        "Debug<std/decimal::Decimal>",
        "core.decimal.debug",
        "_ssrg_decimalDebug",
        "decimalDebug"
    ),
    display_dictionary!(
        "Show<std/decimal::DecimalParseError>",
        "core.decimal.parse-error.show",
        "_ssrg_decimalParseErrorShow",
        "decimalParseErrorShow"
    ),
    display_dictionary!(
        "Debug<std/decimal::DecimalParseError>",
        "core.decimal.parse-error.debug",
        "_ssrg_decimalParseErrorDebug",
        "decimalParseErrorDebug"
    ),
    display_dictionary!(
        "Show<std/decimal::DecimalContextError>",
        "core.decimal.context-error.show",
        "_ssrg_decimalContextErrorShow",
        "decimalContextErrorShow"
    ),
    display_dictionary!(
        "Debug<std/decimal::DecimalContextError>",
        "core.decimal.context-error.debug",
        "_ssrg_decimalContextErrorDebug",
        "decimalContextErrorDebug"
    ),
    display_dictionary!(
        "Show<std/decimal::DecimalArithmeticError>",
        "core.decimal.arithmetic-error.show",
        "_ssrg_decimalArithmeticErrorShow",
        "decimalArithmeticErrorShow"
    ),
    display_dictionary!(
        "Debug<std/decimal::DecimalArithmeticError>",
        "core.decimal.arithmetic-error.debug",
        "_ssrg_decimalArithmeticErrorDebug",
        "decimalArithmeticErrorDebug"
    ),
    display_dictionary!(
        "Show<std/decimal::DecimalConversionError>",
        "core.decimal.conversion-error.show",
        "_ssrg_decimalConversionErrorShow",
        "decimalConversionErrorShow"
    ),
    display_dictionary!(
        "Debug<std/decimal::DecimalConversionError>",
        "core.decimal.conversion-error.debug",
        "_ssrg_decimalConversionErrorDebug",
        "decimalConversionErrorDebug"
    ),
    display_dictionary!(
        "Show<std/big-int::BigInt>",
        "core.big-int.show",
        "_ssrg_bigIntShow",
        "bigIntShow"
    ),
    display_dictionary!(
        "Debug<std/big-int::BigInt>",
        "core.big-int.debug",
        "_ssrg_bigIntDebug",
        "bigIntDebug"
    ),
    display_dictionary!(
        "Show<std/big-int::BigIntParseError>",
        "core.big-int.parse-error.show",
        "_ssrg_bigIntParseErrorShow",
        "bigIntParseErrorShow"
    ),
    display_dictionary!(
        "Debug<std/big-int::BigIntParseError>",
        "core.big-int.parse-error.debug",
        "_ssrg_bigIntParseErrorDebug",
        "bigIntParseErrorDebug"
    ),
    display_dictionary!(
        "Show<std/big-int::BigIntDivisionError>",
        "core.big-int.division-error.show",
        "_ssrg_bigIntDivisionErrorShow",
        "bigIntDivisionErrorShow"
    ),
    display_dictionary!(
        "Debug<std/big-int::BigIntDivisionError>",
        "core.big-int.division-error.debug",
        "_ssrg_bigIntDivisionErrorDebug",
        "bigIntDivisionErrorDebug"
    ),
    display_dictionary!(
        "Show<std/big-int::BigIntPowerError>",
        "core.big-int.power-error.show",
        "_ssrg_bigIntPowerErrorShow",
        "bigIntPowerErrorShow"
    ),
    display_dictionary!(
        "Debug<std/big-int::BigIntPowerError>",
        "core.big-int.power-error.debug",
        "_ssrg_bigIntPowerErrorDebug",
        "bigIntPowerErrorDebug"
    ),
    display_dictionary!(
        "Show<std/big-int::BigIntConversionError>",
        "core.big-int.conversion-error.show",
        "_ssrg_bigIntConversionErrorShow",
        "bigIntConversionErrorShow"
    ),
    display_dictionary!(
        "Debug<std/big-int::BigIntConversionError>",
        "core.big-int.conversion-error.debug",
        "_ssrg_bigIntConversionErrorDebug",
        "bigIntConversionErrorDebug"
    ),
    display_dictionary!(
        "Show<std/bytes/hex::HexDecodeError>",
        "core.bytes.hex.decode-error.show",
        "_ssrg_hexDecodeErrorShow",
        "hexDecodeErrorShow"
    ),
    display_dictionary!(
        "Debug<std/bytes/hex::HexDecodeError>",
        "core.bytes.hex.decode-error.debug",
        "_ssrg_hexDecodeErrorDebug",
        "hexDecodeErrorDebug"
    ),
    display_dictionary!(
        "Show<std/bytes/base64::Base64DecodeError>",
        "core.bytes.base64.decode-error.show",
        "_ssrg_base64DecodeErrorShow",
        "base64DecodeErrorShow"
    ),
    display_dictionary!(
        "Debug<std/bytes/base64::Base64DecodeError>",
        "core.bytes.base64.decode-error.debug",
        "_ssrg_base64DecodeErrorDebug",
        "base64DecodeErrorDebug"
    ),
    display_dictionary!(
        "Show<std/text::TextSliceError>",
        "core.text.slice-error.show",
        "_ssrg_textSliceErrorShow",
        "textSliceErrorShow"
    ),
    display_dictionary!(
        "Debug<std/text::TextSliceError>",
        "core.text.slice-error.debug",
        "_ssrg_textSliceErrorDebug",
        "textSliceErrorDebug"
    ),
    display_dictionary!(
        "Show<std/text/grapheme::GraphemeSliceError>",
        "core.text.grapheme.slice-error.show",
        "_ssrg_graphemeSliceErrorShow",
        "graphemeSliceErrorShow"
    ),
    display_dictionary!(
        "Debug<std/text/grapheme::GraphemeSliceError>",
        "core.text.grapheme.slice-error.debug",
        "_ssrg_graphemeSliceErrorDebug",
        "graphemeSliceErrorDebug"
    ),
    display_dictionary!(
        "Show<std/text/unicode::NormalizationForm>",
        "core.text.unicode.normalization-form.show",
        "_ssrg_normalizationFormShow",
        "normalizationFormShow"
    ),
    display_dictionary!(
        "Debug<std/text/unicode::NormalizationForm>",
        "core.text.unicode.normalization-form.debug",
        "_ssrg_normalizationFormDebug",
        "normalizationFormDebug"
    ),
    display_dictionary!(
        "Show<std/text/unicode::UnicodeGeneralCategory>",
        "core.text.unicode.category.show",
        "_ssrg_unicodeGeneralCategoryShow",
        "unicodeGeneralCategoryShow"
    ),
    display_dictionary!(
        "Debug<std/text/unicode::UnicodeGeneralCategory>",
        "core.text.unicode.category.debug",
        "_ssrg_unicodeGeneralCategoryDebug",
        "unicodeGeneralCategoryDebug"
    ),
    display_dictionary!(
        "Show<std/regex::RegexCompileErrorKind>",
        "core.regex.compile-error-kind.show",
        "_ssrg_regexCompileErrorKindShow",
        "regexCompileErrorKindShow"
    ),
    display_dictionary!(
        "Debug<std/regex::RegexCompileErrorKind>",
        "core.regex.compile-error-kind.debug",
        "_ssrg_regexCompileErrorKindDebug",
        "regexCompileErrorKindDebug"
    ),
    display_dictionary!(
        "Show<std/regex::RegexCompileError>",
        "core.regex.compile-error.show",
        "_ssrg_regexCompileErrorShow",
        "regexCompileErrorShow"
    ),
    display_dictionary!(
        "Debug<std/regex::RegexCompileError>",
        "core.regex.compile-error.debug",
        "_ssrg_regexCompileErrorDebug",
        "regexCompileErrorDebug"
    ),
    display_dictionary!(
        "Show<std/regex::RegexOptions>",
        "core.regex.options.show",
        "_ssrg_regexOptionsShow",
        "regexOptionsShow"
    ),
    display_dictionary!(
        "Debug<std/regex::RegexOptions>",
        "core.regex.options.debug",
        "_ssrg_regexOptionsDebug",
        "regexOptionsDebug"
    ),
    display_dictionary!(
        "Show<std/regex::RegexSpan>",
        "core.regex.span.show",
        "_ssrg_regexSpanShow",
        "regexSpanShow"
    ),
    display_dictionary!(
        "Debug<std/regex::RegexSpan>",
        "core.regex.span.debug",
        "_ssrg_regexSpanDebug",
        "regexSpanDebug"
    ),
    display_dictionary!(
        "Show<std/regex::RegexCapture>",
        "core.regex.capture.show",
        "_ssrg_regexCaptureShow",
        "regexCaptureShow"
    ),
    display_dictionary!(
        "Debug<std/regex::RegexCapture>",
        "core.regex.capture.debug",
        "_ssrg_regexCaptureDebug",
        "regexCaptureDebug"
    ),
    display_dictionary!(
        "Show<std/regex::RegexMatch>",
        "core.regex.match.show",
        "_ssrg_regexMatchShow",
        "regexMatchShow"
    ),
    display_dictionary!(
        "Debug<std/regex::RegexMatch>",
        "core.regex.match.debug",
        "_ssrg_regexMatchDebug",
        "regexMatchDebug"
    ),
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/websocket::WebSocketError>",
        runtime_feature: "websocket.error.show",
        local_name: "_ssrg_show_webSocketErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "webSocketErrorShow",
        source_map_name: "webSocketErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/websocket::WebSocketError>",
        runtime_feature: "websocket.error.debug",
        local_name: "_ssrg_debug_webSocketErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "webSocketErrorDebug",
        source_map_name: "webSocketErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/sum::Show",
        runtime_feature: "core.sum.show",
        local_name: "_ssrg_show_sumShow",
        module: "@seseragi/runtime/show",
        export_name: "sumShow",
        source_map_name: "sumShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/sum::Debug",
        runtime_feature: "core.sum.debug",
        local_name: "_ssrg_debug_sumDebug",
        module: "@seseragi/runtime/show",
        export_name: "sumDebug",
        source_map_name: "sumDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/product::Show",
        runtime_feature: "core.product.show",
        local_name: "_ssrg_show_productShow",
        module: "@seseragi/runtime/show",
        export_name: "productShow",
        source_map_name: "productShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/product::Debug",
        runtime_feature: "core.product.debug",
        local_name: "_ssrg_debug_productDebug",
        module: "@seseragi/runtime/show",
        export_name: "productDebug",
        source_map_name: "productDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/collection::ReduceStep::Show",
        runtime_feature: "core.reduce-step.show",
        local_name: "_ssrg_show_reduceStepShow",
        module: "@seseragi/runtime/show",
        export_name: "reduceStepShow",
        source_map_name: "reduceStepShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/collection::ReduceStep::Debug",
        runtime_feature: "core.reduce-step.debug",
        local_name: "_ssrg_debug_reduceStepDebug",
        module: "@seseragi/runtime/show",
        export_name: "reduceStepDebug",
        source_map_name: "reduceStepDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/effect::EffectExit::Show",
        runtime_feature: "effect.exit.show",
        local_name: "_ssrg_show_effectExitShow",
        module: "@seseragi/runtime/show",
        export_name: "effectExitShow",
        source_map_name: "effectExitShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/effect::EffectExit::Debug",
        runtime_feature: "effect.exit.debug",
        local_name: "_ssrg_debug_effectExitDebug",
        module: "@seseragi/runtime/show",
        export_name: "effectExitDebug",
        source_map_name: "effectExitDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/effect::FiberExit::Show",
        runtime_feature: "effect.fiber.exit.show",
        local_name: "_ssrg_show_fiberExitShow",
        module: "@seseragi/runtime/show",
        export_name: "fiberExitShow",
        source_map_name: "fiberExitShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/effect::FiberExit::Debug",
        runtime_feature: "effect.fiber.exit.debug",
        local_name: "_ssrg_debug_fiberExitDebug",
        module: "@seseragi/runtime/show",
        export_name: "fiberExitDebug",
        source_map_name: "fiberExitDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/validation::Show",
        runtime_feature: "core.validation.show",
        local_name: "_ssrg_show_validationShow",
        module: "@seseragi/runtime/show",
        export_name: "validationShow",
        source_map_name: "validationShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/validation::Debug",
        runtime_feature: "core.validation.debug",
        local_name: "_ssrg_debug_validationDebug",
        module: "@seseragi/runtime/show",
        export_name: "validationDebug",
        source_map_name: "validationDebug",
    },
    display_dictionary!(
        "Show<std/collection::SizeError>",
        "core.collection.size-error.show",
        "_ssrg_sizeErrorShow",
        "sizeErrorShow"
    ),
    display_dictionary!(
        "Debug<std/collection::SizeError>",
        "core.collection.size-error.debug",
        "_ssrg_sizeErrorDebug",
        "sizeErrorDebug"
    ),
    RuntimeDisplayDictionary {
        semantic_identity: "std/map::Show",
        runtime_feature: "core.map.show",
        local_name: "_ssrg_map_show",
        module: "@seseragi/runtime/show",
        export_name: "mapShow",
        source_map_name: "mapShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/map::Debug",
        runtime_feature: "core.map.debug",
        local_name: "_ssrg_map_debug",
        module: "@seseragi/runtime/show",
        export_name: "mapDebug",
        source_map_name: "mapDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/set::Show",
        runtime_feature: "core.set.show",
        local_name: "_ssrg_set_show",
        module: "@seseragi/runtime/show",
        export_name: "setShow",
        source_map_name: "setShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/set::Debug",
        runtime_feature: "core.set.debug",
        local_name: "_ssrg_set_debug",
        module: "@seseragi/runtime/show",
        export_name: "setDebug",
        source_map_name: "setDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::Int>",
        runtime_feature: "core.int.show",
        local_name: "_ssrg_show_intShow",
        module: "@seseragi/runtime/show",
        export_name: "intShow",
        source_map_name: "intShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/prelude::Int>",
        runtime_feature: "core.int.debug",
        local_name: "_ssrg_debug_intDebug",
        module: "@seseragi/runtime/show",
        export_name: "intDebug",
        source_map_name: "intDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::Float>",
        runtime_feature: "core.float64.show",
        local_name: "_ssrg_show_floatShow",
        module: "@seseragi/runtime/show",
        export_name: "floatShow",
        source_map_name: "floatShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/prelude::Float>",
        runtime_feature: "core.float64.debug",
        local_name: "_ssrg_debug_floatDebug",
        module: "@seseragi/runtime/show",
        export_name: "floatDebug",
        source_map_name: "floatDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::Never>",
        runtime_feature: "core.never.show",
        local_name: "_ssrg_show_neverShow",
        module: "@seseragi/runtime/show",
        export_name: "neverShow",
        source_map_name: "neverShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/prelude::Never>",
        runtime_feature: "core.never.debug",
        local_name: "_ssrg_debug_neverDebug",
        module: "@seseragi/runtime/show",
        export_name: "neverDebug",
        source_map_name: "neverDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::String>",
        runtime_feature: "core.string.show",
        local_name: "_ssrg_show_stringShow",
        module: "@seseragi/runtime/show",
        export_name: "stringShow",
        source_map_name: "stringShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::ConsoleError>",
        runtime_feature: "effect.console.error.show",
        local_name: "_ssrg_show_consoleErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "consoleErrorShow",
        source_map_name: "consoleErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::Js.Error>",
        runtime_feature: "foreign.js-error.show",
        local_name: "_ssrg_show_jsErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "jsErrorShow",
        source_map_name: "jsErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/prelude::ConsoleError>",
        runtime_feature: "effect.console.error.debug",
        local_name: "_ssrg_debug_consoleErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "consoleErrorDebug",
        source_map_name: "consoleErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::StdinError>",
        runtime_feature: "effect.stdin.error.show",
        local_name: "_ssrg_show_stdinErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "stdinErrorShow",
        source_map_name: "stdinErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/prelude::StdinError>",
        runtime_feature: "effect.stdin.error.debug",
        local_name: "_ssrg_debug_stdinErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "stdinErrorDebug",
        source_map_name: "stdinErrorDebug",
    },
    display_dictionary!(
        "Show<std/stdin::StdinConfigError>",
        "stdin.config-error.show",
        "_ssrg_show_stdinConfigErrorShow",
        "stdinConfigErrorShow"
    ),
    display_dictionary!(
        "Debug<std/stdin::StdinConfigError>",
        "stdin.config-error.debug",
        "_ssrg_debug_stdinConfigErrorDebug",
        "stdinConfigErrorDebug"
    ),
    display_dictionary!(
        "Show<std/log::LogError>",
        "logger.error.show",
        "_ssrg_show_logErrorShow",
        "logErrorShow"
    ),
    display_dictionary!(
        "Debug<std/log::LogError>",
        "logger.error.debug",
        "_ssrg_debug_logErrorDebug",
        "logErrorDebug"
    ),
    display_dictionary!(
        "Show<std/process::ProcessSignal>",
        "process.signal.show",
        "_ssrg_show_processSignalShow",
        "processSignalShow"
    ),
    display_dictionary!(
        "Debug<std/process::ProcessSignal>",
        "process.signal.debug",
        "_ssrg_debug_processSignalDebug",
        "processSignalDebug"
    ),
    display_dictionary!(
        "Show<std/process::ProcessError>",
        "process.error.show",
        "_ssrg_show_processErrorShow",
        "processErrorShow"
    ),
    display_dictionary!(
        "Debug<std/process::ProcessError>",
        "process.error.debug",
        "_ssrg_debug_processErrorDebug",
        "processErrorDebug"
    ),
    display_dictionary!(
        "Show<std/child-process::ChildProcessConfigError>",
        "child-process.config-error.show",
        "_ssrg_show_childProcessConfigErrorShow",
        "childProcessConfigErrorShow"
    ),
    display_dictionary!(
        "Debug<std/child-process::ChildProcessConfigError>",
        "child-process.config-error.debug",
        "_ssrg_debug_childProcessConfigErrorDebug",
        "childProcessConfigErrorDebug"
    ),
    display_dictionary!(
        "Show<std/child-process::ChildProcessError>",
        "child-process.error.show",
        "_ssrg_show_childProcessErrorShow",
        "childProcessErrorShow"
    ),
    display_dictionary!(
        "Debug<std/child-process::ChildProcessError>",
        "child-process.error.debug",
        "_ssrg_debug_childProcessErrorDebug",
        "childProcessErrorDebug"
    ),
    display_dictionary!(
        "Show<std/child-process::ChildExitStatus>",
        "child-process.exit-status.show",
        "_ssrg_show_childExitStatusShow",
        "childExitStatusShow"
    ),
    display_dictionary!(
        "Debug<std/child-process::ChildExitStatus>",
        "child-process.exit-status.debug",
        "_ssrg_debug_childExitStatusDebug",
        "childExitStatusDebug"
    ),
    display_dictionary!(
        "Show<std/bytes::Bytes>",
        "bytes.show",
        "_ssrg_show_bytesShow",
        "bytesShow"
    ),
    display_dictionary!(
        "Show<std/path::Path>",
        "path.show",
        "_ssrg_show_pathShow",
        "pathShow"
    ),
    display_dictionary!(
        "Show<std/time::Duration>",
        "time.duration.show",
        "_ssrg_show_durationShow",
        "durationShow"
    ),
    display_dictionary!(
        "Show<std/time::Instant>",
        "time.instant.show",
        "_ssrg_show_instantShow",
        "instantShow"
    ),
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/time::UtcOffset>",
        runtime_feature: "time.utc-offset.show",
        local_name: "_ssrg_show_utcOffsetShow",
        module: "@seseragi/runtime/time",
        export_name: "utcOffsetShow",
        source_map_name: "utcOffsetShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/time::ZonedDateTime>",
        runtime_feature: "time.zoned-date-time.show",
        local_name: "_ssrg_show_zonedDateTimeShow",
        module: "@seseragi/runtime/time",
        export_name: "zonedDateTimeShow",
        source_map_name: "zonedDateTimeShow",
    },
    display_dictionary!(
        "Show<std/http::Headers>",
        "http.headers.show",
        "_ssrg_show_headersShow",
        "headersShow"
    ),
    display_dictionary!(
        "Show<std/http::Status>",
        "http.status.show",
        "_ssrg_show_statusShow",
        "statusShow"
    ),
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/time::LocalResolution>",
        runtime_feature: "time.local-resolution.show",
        local_name: "_ssrg_show_localResolutionShow",
        module: "@seseragi/runtime/time",
        export_name: "localResolutionShow",
        source_map_name: "localResolutionShow",
    },
    display_dictionary!(
        "Show<std/effect::ScheduleDecision>",
        "effect.schedule-decision.show",
        "_ssrg_show_scheduleDecisionShow",
        "scheduleDecisionShow"
    ),
    display_dictionary!(
        "Show<std/child-process::Executable>",
        "child-process.executable.show",
        "_ssrg_show_executableShow",
        "executableShow"
    ),
    display_dictionary!(
        "Show<std/child-process::ChildInput>",
        "child-process.input.show",
        "_ssrg_show_childInputShow",
        "childInputShow"
    ),
    display_dictionary!(
        "Show<std/child-process::ChildEvent>",
        "child-process.event.show",
        "_ssrg_show_childEventShow",
        "childEventShow"
    ),
    display_dictionary!(
        "Show<std/child-process::CapturedProcess>",
        "child-process.captured.show",
        "_ssrg_show_capturedProcessShow",
        "capturedProcessShow"
    ),
    display_dictionary!(
        "Show<std/http::ResponseHead>",
        "http.response-head.show",
        "_ssrg_show_responseHeadShow",
        "responseHeadShow"
    ),
    display_dictionary!(
        "Show<std/http::Response>",
        "http.response.show",
        "_ssrg_show_responseShow",
        "responseShow"
    ),
    display_dictionary!(
        "Show<std/http::HttpEvent>",
        "http.event.show",
        "_ssrg_show_httpEventShow",
        "httpEventShow"
    ),
    display_dictionary!(
        "Show<std/random::RandomRangeError>",
        "random.range-error.show",
        "_ssrg_show_randomRangeErrorShow",
        "randomRangeErrorShow"
    ),
    display_dictionary!(
        "Debug<std/random::RandomRangeError>",
        "random.range-error.debug",
        "_ssrg_debug_randomRangeErrorDebug",
        "randomRangeErrorDebug"
    ),
    display_dictionary!(
        "Show<std/random::RandomConfigError>",
        "random.config-error.show",
        "_ssrg_show_randomConfigErrorShow",
        "randomConfigErrorShow"
    ),
    display_dictionary!(
        "Debug<std/random::RandomConfigError>",
        "random.config-error.debug",
        "_ssrg_debug_randomConfigErrorDebug",
        "randomConfigErrorDebug"
    ),
    display_dictionary!(
        "Show<std/entropy::EntropyConfigError>",
        "entropy.config-error.show",
        "_ssrg_show_entropyConfigErrorShow",
        "entropyConfigErrorShow"
    ),
    display_dictionary!(
        "Debug<std/entropy::EntropyConfigError>",
        "entropy.config-error.debug",
        "_ssrg_debug_entropyConfigErrorDebug",
        "entropyConfigErrorDebug"
    ),
    display_dictionary!(
        "Show<std/entropy::EntropyError>",
        "entropy.error.show",
        "_ssrg_show_entropyErrorShow",
        "entropyErrorShow"
    ),
    display_dictionary!(
        "Debug<std/entropy::EntropyError>",
        "entropy.error.debug",
        "_ssrg_debug_entropyErrorDebug",
        "entropyErrorDebug"
    ),
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/navigation::UrlBuildError>",
        runtime_feature: "web.navigation.url-error.show",
        local_name: "_ssrg_show_urlBuildErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "urlBuildErrorShow",
        source_map_name: "urlBuildErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/web/navigation::UrlBuildError>",
        runtime_feature: "web.navigation.url-error.debug",
        local_name: "_ssrg_debug_urlBuildErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "urlBuildErrorDebug",
        source_map_name: "urlBuildErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/navigation::NavigationError>",
        runtime_feature: "web.navigation.error.show",
        local_name: "_ssrg_show_navigationErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "navigationErrorShow",
        source_map_name: "navigationErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/web/navigation::NavigationError>",
        runtime_feature: "web.navigation.error.debug",
        local_name: "_ssrg_debug_navigationErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "navigationErrorDebug",
        source_map_name: "navigationErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/storage::StorageArea>",
        runtime_feature: "web.storage.area.show",
        local_name: "_ssrg_show_storageAreaShow",
        module: "@seseragi/runtime/show",
        export_name: "storageAreaShow",
        source_map_name: "storageAreaShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/web/storage::StorageArea>",
        runtime_feature: "web.storage.area.debug",
        local_name: "_ssrg_debug_storageAreaDebug",
        module: "@seseragi/runtime/show",
        export_name: "storageAreaDebug",
        source_map_name: "storageAreaDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/storage::StorageError>",
        runtime_feature: "web.storage.error.show",
        local_name: "_ssrg_show_storageErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "storageErrorShow",
        source_map_name: "storageErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/web/storage::StorageError>",
        runtime_feature: "web.storage.error.debug",
        local_name: "_ssrg_debug_storageErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "storageErrorDebug",
        source_map_name: "storageErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/dom::DomError>",
        runtime_feature: "web.dom.error.show",
        local_name: "_ssrg_show_domErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "domErrorShow",
        source_map_name: "domErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/web/dom::DomError>",
        runtime_feature: "web.dom.error.debug",
        local_name: "_ssrg_debug_domErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "domErrorDebug",
        source_map_name: "domErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::Ordering>",
        runtime_feature: "core.ordering.show",
        local_name: "_ssrg_show_orderingShow",
        module: "@seseragi/runtime/show",
        export_name: "orderingShow",
        source_map_name: "orderingShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/prelude::Ordering>",
        runtime_feature: "core.ordering.debug",
        local_name: "_ssrg_show_orderingDebug",
        module: "@seseragi/runtime/show",
        export_name: "orderingDebug",
        source_map_name: "orderingDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/effect::LoopControl>",
        runtime_feature: "effect.loop-control.show",
        local_name: "_ssrg_show_loopControlShow",
        module: "@seseragi/runtime/show",
        export_name: "loopControlShow",
        source_map_name: "loopControlShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/effect::LoopControl>",
        runtime_feature: "effect.loop-control.debug",
        local_name: "_ssrg_show_loopControlDebug",
        module: "@seseragi/runtime/show",
        export_name: "loopControlDebug",
        source_map_name: "loopControlDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/log::LogLevel>",
        runtime_feature: "log.level.show",
        local_name: "_ssrg_show_logLevelShow",
        module: "@seseragi/runtime/show",
        export_name: "logLevelShow",
        source_map_name: "logLevelShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/log::LogLevel>",
        runtime_feature: "log.level.debug",
        local_name: "_ssrg_show_logLevelDebug",
        module: "@seseragi/runtime/show",
        export_name: "logLevelDebug",
        source_map_name: "logLevelDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/log::LogValue>",
        runtime_feature: "log.value.show",
        local_name: "_ssrg_show_logValueShow",
        module: "@seseragi/runtime/show",
        export_name: "logValueShow",
        source_map_name: "logValueShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/log::LogValue>",
        runtime_feature: "log.value.debug",
        local_name: "_ssrg_show_logValueDebug",
        module: "@seseragi/runtime/show",
        export_name: "logValueDebug",
        source_map_name: "logValueDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/log::LogEvent>",
        runtime_feature: "log.event.show",
        local_name: "_ssrg_show_logEventShow",
        module: "@seseragi/runtime/show",
        export_name: "logEventShow",
        source_map_name: "logEventShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/log::LogEvent>",
        runtime_feature: "log.event.debug",
        local_name: "_ssrg_show_logEventDebug",
        module: "@seseragi/runtime/show",
        export_name: "logEventDebug",
        source_map_name: "logEventDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/sse::SseBuildError>",
        runtime_feature: "sse.build-error.show",
        local_name: "_ssrg_show_sseBuildErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "sseBuildErrorShow",
        source_map_name: "sseBuildErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/sse::SseBuildError>",
        runtime_feature: "sse.build-error.debug",
        local_name: "_ssrg_show_sseBuildErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "sseBuildErrorDebug",
        source_map_name: "sseBuildErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/sse::SseParseError>",
        runtime_feature: "sse.parse-error.show",
        local_name: "_ssrg_show_sseParseErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "sseParseErrorShow",
        source_map_name: "sseParseErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/sse::SseParseError>",
        runtime_feature: "sse.parse-error.debug",
        local_name: "_ssrg_show_sseParseErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "sseParseErrorDebug",
        source_map_name: "sseParseErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/http/multipart::MultipartBuildError>",
        runtime_feature: "http.multipart.build-error.show",
        local_name: "_ssrg_show_multipartBuildErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "multipartBuildErrorShow",
        source_map_name: "multipartBuildErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/http/multipart::MultipartBuildError>",
        runtime_feature: "http.multipart.build-error.debug",
        local_name: "_ssrg_show_multipartBuildErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "multipartBuildErrorDebug",
        source_map_name: "multipartBuildErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/file::BlobBuildError>",
        runtime_feature: "web.file.build-error.show",
        local_name: "_ssrg_show_blobBuildErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "blobBuildErrorShow",
        source_map_name: "blobBuildErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/web/file::BlobBuildError>",
        runtime_feature: "web.file.build-error.debug",
        local_name: "_ssrg_show_blobBuildErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "blobBuildErrorDebug",
        source_map_name: "blobBuildErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/file::BlobReadError>",
        runtime_feature: "web.file.read-error.show",
        local_name: "_ssrg_show_blobReadErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "blobReadErrorShow",
        source_map_name: "blobReadErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/web/file::BlobReadError>",
        runtime_feature: "web.file.read-error.debug",
        local_name: "_ssrg_show_blobReadErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "blobReadErrorDebug",
        source_map_name: "blobReadErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/dom::HydrationMode>",
        runtime_feature: "web.dom.hydration-mode.show",
        local_name: "_ssrg_show_hydrationModeShow",
        module: "@seseragi/runtime/show",
        export_name: "hydrationModeShow",
        source_map_name: "hydrationModeShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/dom::CleanupMode>",
        runtime_feature: "web.dom.cleanup-mode.show",
        local_name: "_ssrg_show_cleanupModeShow",
        module: "@seseragi/runtime/show",
        export_name: "cleanupModeShow",
        source_map_name: "cleanupModeShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/dom::DomOptions>",
        runtime_feature: "web.dom.options.show",
        local_name: "_ssrg_show_domOptionsShow",
        module: "@seseragi/runtime/show",
        export_name: "domOptionsShow",
        source_map_name: "domOptionsShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/web/dom::DomRuntimeError::Show",
        runtime_feature: "web.dom.runtime-error.show",
        local_name: "_ssrg_show_domRuntimeErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "domRuntimeErrorShow",
        source_map_name: "domRuntimeErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/web/dom::DomRuntimeError::Debug",
        runtime_feature: "web.dom.runtime-error.debug",
        local_name: "_ssrg_debug_domRuntimeErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "domRuntimeErrorDebug",
        source_map_name: "domRuntimeErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/html::LinkTarget>",
        runtime_feature: "web.html.link-target.show",
        local_name: "_ssrg_show_linkTargetShow",
        module: "@seseragi/runtime/show",
        export_name: "linkTargetShow",
        source_map_name: "linkTargetShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/web/html::HtmlBuildError>",
        runtime_feature: "web.html.build-error.show",
        local_name: "_ssrg_show_htmlBuildErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "htmlBuildErrorShow",
        source_map_name: "htmlBuildErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/web/html::HtmlBuildError>",
        runtime_feature: "web.html.build-error.debug",
        local_name: "_ssrg_debug_htmlBuildErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "htmlBuildErrorDebug",
        source_map_name: "htmlBuildErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/bytes::ByteError>",
        runtime_feature: "core.bytes.byte-error.show",
        local_name: "_ssrg_show_byteErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "byteErrorShow",
        source_map_name: "byteErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/bytes::ByteError>",
        runtime_feature: "core.bytes.byte-error.debug",
        local_name: "_ssrg_debug_byteErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "byteErrorDebug",
        source_map_name: "byteErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/bytes::BytesSliceError>",
        runtime_feature: "core.bytes.slice-error.show",
        local_name: "_ssrg_show_bytesSliceErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "bytesSliceErrorShow",
        source_map_name: "bytesSliceErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/bytes::BytesSliceError>",
        runtime_feature: "core.bytes.slice-error.debug",
        local_name: "_ssrg_debug_bytesSliceErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "bytesSliceErrorDebug",
        source_map_name: "bytesSliceErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/text::Utf8DecodeError>",
        runtime_feature: "core.text.utf8-error.show",
        local_name: "_ssrg_show_utf8DecodeErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "utf8DecodeErrorShow",
        source_map_name: "utf8DecodeErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/text::Utf8DecodeError>",
        runtime_feature: "core.text.utf8-error.debug",
        local_name: "_ssrg_debug_utf8DecodeErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "utf8DecodeErrorDebug",
        source_map_name: "utf8DecodeErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/effect::ScheduleError>",
        runtime_feature: "effect.schedule.error.show",
        local_name: "_ssrg_show_scheduleErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "scheduleErrorShow",
        source_map_name: "scheduleErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/effect::ScheduleError>",
        runtime_feature: "effect.schedule.error.debug",
        local_name: "_ssrg_debug_scheduleErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "scheduleErrorDebug",
        source_map_name: "scheduleErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/effect::ParallelismError>",
        runtime_feature: "effect.parallelism.error.show",
        local_name: "_ssrg_show_parallelismErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "parallelismErrorShow",
        source_map_name: "parallelismErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/effect::ParallelismError>",
        runtime_feature: "effect.parallelism.error.debug",
        local_name: "_ssrg_debug_parallelismErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "parallelismErrorDebug",
        source_map_name: "parallelismErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/stream::BufferCapacityError>",
        runtime_feature: "stream.buffer.capacity-error.show",
        local_name: "_ssrg_show_bufferCapacityErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "bufferCapacityErrorShow",
        source_map_name: "bufferCapacityErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/stream::BufferCapacityError>",
        runtime_feature: "stream.buffer.capacity-error.debug",
        local_name: "_ssrg_debug_bufferCapacityErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "bufferCapacityErrorDebug",
        source_map_name: "bufferCapacityErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/stream::DropStrategy>",
        runtime_feature: "stream.buffer.drop-strategy.show",
        local_name: "_ssrg_show_dropStrategyShow",
        module: "@seseragi/runtime/show",
        export_name: "dropStrategyShow",
        source_map_name: "dropStrategyShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/stream::BufferOverflowError>",
        runtime_feature: "stream.buffer.overflow-error.show",
        local_name: "_ssrg_show_bufferOverflowErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "bufferOverflowErrorShow",
        source_map_name: "bufferOverflowErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/stream::SignalStart>",
        runtime_feature: "stream.signal.start.show",
        local_name: "_ssrg_show_signalStartShow",
        module: "@seseragi/runtime/show",
        export_name: "signalStartShow",
        source_map_name: "signalStartShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/queue::QueueCreateError>",
        runtime_feature: "effect.queue.create-error.show",
        local_name: "_ssrg_show_queueCreateErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "queueCreateErrorShow",
        source_map_name: "queueCreateErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/queue::QueueCreateError>",
        runtime_feature: "effect.queue.create-error.debug",
        local_name: "_ssrg_debug_queueCreateErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "queueCreateErrorDebug",
        source_map_name: "queueCreateErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/queue::QueueClosed>",
        runtime_feature: "effect.queue.closed.show",
        local_name: "_ssrg_show_queueClosedShow",
        module: "@seseragi/runtime/show",
        export_name: "queueClosedShow",
        source_map_name: "queueClosedShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/queue::QueueClosed>",
        runtime_feature: "effect.queue.closed.debug",
        local_name: "_ssrg_debug_queueClosedDebug",
        module: "@seseragi/runtime/show",
        export_name: "queueClosedDebug",
        source_map_name: "queueClosedDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/semaphore::SemaphoreCreateError>",
        runtime_feature: "effect.semaphore.create-error.show",
        local_name: "_ssrg_show_semaphoreCreateErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "semaphoreCreateErrorShow",
        source_map_name: "semaphoreCreateErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/semaphore::SemaphoreCreateError>",
        runtime_feature: "effect.semaphore.create-error.debug",
        local_name: "_ssrg_debug_semaphoreCreateErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "semaphoreCreateErrorDebug",
        source_map_name: "semaphoreCreateErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/time::DurationError>",
        runtime_feature: "time.duration.error.show",
        local_name: "_ssrg_show_durationErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "durationErrorShow",
        source_map_name: "durationErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/time::DurationError>",
        runtime_feature: "time.duration.error.debug",
        local_name: "_ssrg_debug_durationErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "durationErrorDebug",
        source_map_name: "durationErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/time::DateTimeError>",
        runtime_feature: "time.date-time-error.show",
        local_name: "_ssrg_show_dateTimeErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "dateTimeErrorShow",
        source_map_name: "dateTimeErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/time::DateTimeError>",
        runtime_feature: "time.date-time-error.debug",
        local_name: "_ssrg_debug_dateTimeErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "dateTimeErrorDebug",
        source_map_name: "dateTimeErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/time::TimeZoneError>",
        runtime_feature: "time.zone-error.show",
        local_name: "_ssrg_show_timeZoneErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "timeZoneErrorShow",
        source_map_name: "timeZoneErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/time::TimeZoneError>",
        runtime_feature: "time.zone-error.debug",
        local_name: "_ssrg_debug_timeZoneErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "timeZoneErrorDebug",
        source_map_name: "timeZoneErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/number::RoundingMode>",
        runtime_feature: "core.number.rounding-mode.show",
        local_name: "_ssrg_show_roundingModeShow",
        module: "@seseragi/runtime/show",
        export_name: "roundingModeShow",
        source_map_name: "roundingModeShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/int::IntDivisionError>",
        runtime_feature: "core.int.division-error.show",
        local_name: "_ssrg_show_intDivisionErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "intDivisionErrorShow",
        source_map_name: "intDivisionErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/int::IntPowerError>",
        runtime_feature: "core.int.power-error.show",
        local_name: "_ssrg_show_intPowerErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "intPowerErrorShow",
        source_map_name: "intPowerErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/float::FloatParseError>",
        runtime_feature: "core.float64.parse-error.show",
        local_name: "_ssrg_show_floatParseErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "floatParseErrorShow",
        source_map_name: "floatParseErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/float::FloatConversionError>",
        runtime_feature: "core.float64.conversion-error.show",
        local_name: "_ssrg_show_floatConversionErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "floatConversionErrorShow",
        source_map_name: "floatConversionErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/child-process::ChildOutputChannel>",
        runtime_feature: "child-process.output-channel.show",
        local_name: "_ssrg_show_childOutputChannelShow",
        module: "@seseragi/runtime/show",
        export_name: "childOutputChannelShow",
        source_map_name: "childOutputChannelShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/http::HttpVersion>",
        runtime_feature: "http-client.version.show",
        local_name: "_ssrg_show_httpVersionShow",
        module: "@seseragi/runtime/show",
        export_name: "httpVersionShow",
        source_map_name: "httpVersionShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/test::TestFailure>",
        runtime_feature: "test.failure.show",
        local_name: "_ssrg_show_testFailureShow",
        module: "@seseragi/runtime/show",
        export_name: "testFailureShow",
        source_map_name: "testFailureShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/json::JsonPathSegment>",
        runtime_feature: "json.path-segment.show",
        local_name: "_ssrg_show_jsonPathSegmentShow",
        module: "@seseragi/runtime/show",
        export_name: "jsonPathSegmentShow",
        source_map_name: "jsonPathSegmentShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/json::DecodeErrorKind>",
        runtime_feature: "json.decode-error-kind.show",
        local_name: "_ssrg_show_decodeErrorKindShow",
        module: "@seseragi/runtime/show",
        export_name: "decodeErrorKindShow",
        source_map_name: "decodeErrorKindShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/json::DecodeError>",
        runtime_feature: "json.decode-error.show",
        local_name: "_ssrg_show_decodeErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "decodeErrorShow",
        source_map_name: "decodeErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/json::JsonParseError>",
        runtime_feature: "json.parse-error.show",
        local_name: "_ssrg_show_jsonParseErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "jsonParseErrorShow",
        source_map_name: "jsonParseErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/json::JsonReadError>",
        runtime_feature: "json.read-error.show",
        local_name: "_ssrg_show_jsonReadErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "jsonReadErrorShow",
        source_map_name: "jsonReadErrorShow",
    },
    display_dictionary!(
        "Show<std/path::PathError>",
        "path.error.show",
        "_ssrg_show_pathErrorShow",
        "pathErrorShow"
    ),
    display_dictionary!(
        "Debug<std/path::PathError>",
        "path.error.debug",
        "_ssrg_debug_pathErrorDebug",
        "pathErrorDebug"
    ),
    display_dictionary!(
        "Show<std/fs::FileType>",
        "filesystem.file-type.show",
        "_ssrg_show_fileTypeShow",
        "fileTypeShow"
    ),
    display_dictionary!(
        "Debug<std/fs::FileType>",
        "filesystem.file-type.debug",
        "_ssrg_debug_fileTypeDebug",
        "fileTypeDebug"
    ),
    display_dictionary!(
        "Show<std/fs::FileSystemOperation>",
        "filesystem.operation.show",
        "_ssrg_show_fileSystemOperationShow",
        "fileSystemOperationShow"
    ),
    display_dictionary!(
        "Debug<std/fs::FileSystemOperation>",
        "filesystem.operation.debug",
        "_ssrg_debug_fileSystemOperationDebug",
        "fileSystemOperationDebug"
    ),
    display_dictionary!(
        "Show<std/fs::FileSystemErrorKind>",
        "filesystem.error-kind.show",
        "_ssrg_show_fileSystemErrorKindShow",
        "fileSystemErrorKindShow"
    ),
    display_dictionary!(
        "Debug<std/fs::FileSystemErrorKind>",
        "filesystem.error-kind.debug",
        "_ssrg_debug_fileSystemErrorKindDebug",
        "fileSystemErrorKindDebug"
    ),
    display_dictionary!(
        "Show<std/fs::FileSystemError>",
        "filesystem.error.show",
        "_ssrg_show_fileSystemErrorShow",
        "fileSystemErrorShow"
    ),
    display_dictionary!(
        "Debug<std/fs::FileSystemError>",
        "filesystem.error.debug",
        "_ssrg_debug_fileSystemErrorDebug",
        "fileSystemErrorDebug"
    ),
    display_dictionary!(
        "Show<std/fs::FileMetadata>",
        "filesystem.metadata.show",
        "_ssrg_show_fileMetadataShow",
        "fileMetadataShow"
    ),
    display_dictionary!(
        "Debug<std/fs::FileMetadata>",
        "filesystem.metadata.debug",
        "_ssrg_debug_fileMetadataDebug",
        "fileMetadataDebug"
    ),
    display_dictionary!(
        "Show<std/fs::DirectoryEntry>",
        "filesystem.directory-entry.show",
        "_ssrg_show_directoryEntryShow",
        "directoryEntryShow"
    ),
    display_dictionary!(
        "Debug<std/fs::DirectoryEntry>",
        "filesystem.directory-entry.debug",
        "_ssrg_debug_directoryEntryDebug",
        "directoryEntryDebug"
    ),
    display_dictionary!(
        "Show<std/fs::WriteMode>",
        "filesystem.write-mode.show",
        "_ssrg_show_writeModeShow",
        "writeModeShow"
    ),
    display_dictionary!(
        "Debug<std/fs::WriteMode>",
        "filesystem.write-mode.debug",
        "_ssrg_debug_writeModeDebug",
        "writeModeDebug"
    ),
    display_dictionary!(
        "Show<std/fs::FileTextError>",
        "filesystem.text-error.show",
        "_ssrg_show_fileTextErrorShow",
        "fileTextErrorShow"
    ),
    display_dictionary!(
        "Debug<std/fs::FileTextError>",
        "filesystem.text-error.debug",
        "_ssrg_debug_fileTextErrorDebug",
        "fileTextErrorDebug"
    ),
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/http::HttpBuildError>",
        runtime_feature: "http-client.build-error.show",
        local_name: "_ssrg_show_httpBuildErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "httpBuildErrorShow",
        source_map_name: "httpBuildErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/http::HttpBuildError>",
        runtime_feature: "http-client.build-error.debug",
        local_name: "_ssrg_debug_httpBuildErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "httpBuildErrorDebug",
        source_map_name: "httpBuildErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/http::HttpError>",
        runtime_feature: "http-client.error.show",
        local_name: "_ssrg_show_httpErrorShow",
        module: "@seseragi/runtime/show",
        export_name: "httpErrorShow",
        source_map_name: "httpErrorShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/http::HttpError>",
        runtime_feature: "http-client.error.debug",
        local_name: "_ssrg_debug_httpErrorDebug",
        module: "@seseragi/runtime/show",
        export_name: "httpErrorDebug",
        source_map_name: "httpErrorDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "@seseragi/internal::boundedShow",
        runtime_feature: "core.show.bounded",
        local_name: "_ssrg_show_boundedShow",
        module: "@seseragi/runtime/show",
        export_name: "boundedShow",
        source_map_name: "boundedShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "@seseragi/internal::boundedDebug",
        runtime_feature: "core.debug.bounded",
        local_name: "_ssrg_debug_boundedDebug",
        module: "@seseragi/runtime/show",
        export_name: "boundedDebug",
        source_map_name: "boundedDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::Bool>",
        runtime_feature: "core.bool.show",
        local_name: "_ssrg_show_boolShow",
        module: "@seseragi/runtime/show",
        export_name: "boolShow",
        source_map_name: "boolShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::Unit>",
        runtime_feature: "core.unit.show",
        local_name: "_ssrg_show_unitShow",
        module: "@seseragi/runtime/show",
        export_name: "unitShow",
        source_map_name: "unitShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Show<std/prelude::Char>",
        runtime_feature: "core.char.show",
        local_name: "_ssrg_show_charShow",
        module: "@seseragi/runtime/show",
        export_name: "charShow",
        source_map_name: "charShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/prelude::String>",
        runtime_feature: "core.string.debug",
        local_name: "_ssrg_debug_stringDebug",
        module: "@seseragi/runtime/show",
        export_name: "stringDebug",
        source_map_name: "stringDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/prelude::Bool>",
        runtime_feature: "core.bool.debug",
        local_name: "_ssrg_debug_boolDebug",
        module: "@seseragi/runtime/show",
        export_name: "boolDebug",
        source_map_name: "boolDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/prelude::Unit>",
        runtime_feature: "core.unit.debug",
        local_name: "_ssrg_debug_unitDebug",
        module: "@seseragi/runtime/show",
        export_name: "unitDebug",
        source_map_name: "unitDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "Debug<std/prelude::Char>",
        runtime_feature: "core.char.debug",
        local_name: "_ssrg_debug_charDebug",
        module: "@seseragi/runtime/show",
        export_name: "charDebug",
        source_map_name: "charDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/array::Show",
        runtime_feature: "core.array.show",
        local_name: "_ssrg_show_arrayShow",
        module: "@seseragi/runtime/show",
        export_name: "arrayShow",
        source_map_name: "arrayShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/array::Debug",
        runtime_feature: "core.array.debug",
        local_name: "_ssrg_debug_arrayDebug",
        module: "@seseragi/runtime/show",
        export_name: "arrayDebug",
        source_map_name: "arrayDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/list::Show",
        runtime_feature: "core.list.show",
        local_name: "_ssrg_show_listShow",
        module: "@seseragi/runtime/show",
        export_name: "listShow",
        source_map_name: "listShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/list::Debug",
        runtime_feature: "core.list.debug",
        local_name: "_ssrg_debug_listDebug",
        module: "@seseragi/runtime/show",
        export_name: "listDebug",
        source_map_name: "listDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/non-empty-list::Show",
        runtime_feature: "core.non-empty-list.show",
        local_name: "_ssrg_show_nonEmptyListShow",
        module: "@seseragi/runtime/show",
        export_name: "nonEmptyListShow",
        source_map_name: "nonEmptyListShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/non-empty-list::Debug",
        runtime_feature: "core.non-empty-list.debug",
        local_name: "_ssrg_debug_nonEmptyListDebug",
        module: "@seseragi/runtime/show",
        export_name: "nonEmptyListDebug",
        source_map_name: "nonEmptyListDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/maybe::Show",
        runtime_feature: "core.maybe.show",
        local_name: "_ssrg_show_maybeShow",
        module: "@seseragi/runtime/show",
        export_name: "maybeShow",
        source_map_name: "maybeShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/maybe::Debug",
        runtime_feature: "core.maybe.debug",
        local_name: "_ssrg_debug_maybeDebug",
        module: "@seseragi/runtime/show",
        export_name: "maybeDebug",
        source_map_name: "maybeDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/either::Show",
        runtime_feature: "core.either.show",
        local_name: "_ssrg_show_eitherShow",
        module: "@seseragi/runtime/show",
        export_name: "eitherShow",
        source_map_name: "eitherShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/either::Debug",
        runtime_feature: "core.either.debug",
        local_name: "_ssrg_debug_eitherDebug",
        module: "@seseragi/runtime/show",
        export_name: "eitherDebug",
        source_map_name: "eitherDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/range::Show",
        runtime_feature: "core.range.show",
        local_name: "_ssrg_show_rangeShow",
        module: "@seseragi/runtime/show",
        export_name: "rangeShow",
        source_map_name: "rangeShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/range::Debug",
        runtime_feature: "core.range.debug",
        local_name: "_ssrg_debug_rangeDebug",
        module: "@seseragi/runtime/show",
        export_name: "rangeDebug",
        source_map_name: "rangeDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/tuple::Show",
        runtime_feature: "core.tuple.show",
        local_name: "_ssrg_show_tupleShow",
        module: "@seseragi/runtime/show",
        export_name: "tupleShow",
        source_map_name: "tupleShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/tuple::Debug",
        runtime_feature: "core.tuple.debug",
        local_name: "_ssrg_debug_tupleDebug",
        module: "@seseragi/runtime/show",
        export_name: "tupleDebug",
        source_map_name: "tupleDebug",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/record::Show",
        runtime_feature: "core.record.show",
        local_name: "_ssrg_show_recordShow",
        module: "@seseragi/runtime/show",
        export_name: "recordShow",
        source_map_name: "recordShow",
    },
    RuntimeDisplayDictionary {
        semantic_identity: "std/record::Debug",
        runtime_feature: "core.record.debug",
        local_name: "_ssrg_debug_recordDebug",
        module: "@seseragi/runtime/show",
        export_name: "recordDebug",
        source_map_name: "recordDebug",
    },
];

pub(crate) fn runtime_display_dictionary_for_feature(
    feature: &str,
) -> Option<RuntimeDisplayDictionary> {
    RUNTIME_DISPLAY_DICTIONARIES
        .iter()
        .copied()
        .find(|dictionary| dictionary.runtime_feature == feature)
}

pub(crate) fn runtime_display_dictionary_for_identity(
    identity: &str,
) -> Option<RuntimeDisplayDictionary> {
    RUNTIME_DISPLAY_DICTIONARIES
        .iter()
        .copied()
        .find(|dictionary| dictionary.semantic_identity == identity)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_the_complete_standard_display_dictionary_family() {
        for (identity, feature, local_name, export_name) in [
            (
                "Show<std/int::IntParseError>",
                "core.int.parse-error.show",
                "_ssrg_intParseErrorShow",
                "intParseErrorShow",
            ),
            (
                "Show<std/prelude::Int>",
                "core.int.show",
                "_ssrg_show_intShow",
                "intShow",
            ),
            (
                "Show<std/prelude::String>",
                "core.string.show",
                "_ssrg_show_stringShow",
                "stringShow",
            ),
            (
                "Debug<std/prelude::Int>",
                "core.int.debug",
                "_ssrg_debug_intDebug",
                "intDebug",
            ),
            (
                "Show<std/prelude::Float>",
                "core.float64.show",
                "_ssrg_show_floatShow",
                "floatShow",
            ),
            (
                "Debug<std/prelude::Float>",
                "core.float64.debug",
                "_ssrg_debug_floatDebug",
                "floatDebug",
            ),
            (
                "Show<std/prelude::Never>",
                "core.never.show",
                "_ssrg_show_neverShow",
                "neverShow",
            ),
            (
                "Debug<std/prelude::Never>",
                "core.never.debug",
                "_ssrg_debug_neverDebug",
                "neverDebug",
            ),
            (
                "Show<std/prelude::ConsoleError>",
                "effect.console.error.show",
                "_ssrg_show_consoleErrorShow",
                "consoleErrorShow",
            ),
            (
                "Debug<std/prelude::ConsoleError>",
                "effect.console.error.debug",
                "_ssrg_debug_consoleErrorDebug",
                "consoleErrorDebug",
            ),
            (
                "Show<std/prelude::StdinError>",
                "effect.stdin.error.show",
                "_ssrg_show_stdinErrorShow",
                "stdinErrorShow",
            ),
            (
                "Debug<std/prelude::StdinError>",
                "effect.stdin.error.debug",
                "_ssrg_debug_stdinErrorDebug",
                "stdinErrorDebug",
            ),
            (
                "Show<std/web/dom::DomError>",
                "web.dom.error.show",
                "_ssrg_show_domErrorShow",
                "domErrorShow",
            ),
            (
                "Debug<std/web/dom::DomError>",
                "web.dom.error.debug",
                "_ssrg_debug_domErrorDebug",
                "domErrorDebug",
            ),
            (
                "std/web/dom::DomRuntimeError::Show",
                "web.dom.runtime-error.show",
                "_ssrg_show_domRuntimeErrorShow",
                "domRuntimeErrorShow",
            ),
            (
                "std/web/dom::DomRuntimeError::Debug",
                "web.dom.runtime-error.debug",
                "_ssrg_debug_domRuntimeErrorDebug",
                "domRuntimeErrorDebug",
            ),
            (
                "Show<std/web/html::HtmlBuildError>",
                "web.html.build-error.show",
                "_ssrg_show_htmlBuildErrorShow",
                "htmlBuildErrorShow",
            ),
            (
                "Debug<std/web/html::HtmlBuildError>",
                "web.html.build-error.debug",
                "_ssrg_debug_htmlBuildErrorDebug",
                "htmlBuildErrorDebug",
            ),
            (
                "@seseragi/internal::boundedShow",
                "core.show.bounded",
                "_ssrg_show_boundedShow",
                "boundedShow",
            ),
            (
                "@seseragi/internal::boundedDebug",
                "core.debug.bounded",
                "_ssrg_debug_boundedDebug",
                "boundedDebug",
            ),
            (
                "Show<std/prelude::Bool>",
                "core.bool.show",
                "_ssrg_show_boolShow",
                "boolShow",
            ),
            (
                "Show<std/prelude::Unit>",
                "core.unit.show",
                "_ssrg_show_unitShow",
                "unitShow",
            ),
            (
                "Show<std/prelude::Char>",
                "core.char.show",
                "_ssrg_show_charShow",
                "charShow",
            ),
            (
                "Debug<std/prelude::String>",
                "core.string.debug",
                "_ssrg_debug_stringDebug",
                "stringDebug",
            ),
            (
                "Debug<std/prelude::Bool>",
                "core.bool.debug",
                "_ssrg_debug_boolDebug",
                "boolDebug",
            ),
            (
                "Debug<std/prelude::Unit>",
                "core.unit.debug",
                "_ssrg_debug_unitDebug",
                "unitDebug",
            ),
            (
                "Debug<std/prelude::Char>",
                "core.char.debug",
                "_ssrg_debug_charDebug",
                "charDebug",
            ),
            (
                "std/array::Show",
                "core.array.show",
                "_ssrg_show_arrayShow",
                "arrayShow",
            ),
            (
                "std/array::Debug",
                "core.array.debug",
                "_ssrg_debug_arrayDebug",
                "arrayDebug",
            ),
            (
                "std/list::Show",
                "core.list.show",
                "_ssrg_show_listShow",
                "listShow",
            ),
            (
                "std/list::Debug",
                "core.list.debug",
                "_ssrg_debug_listDebug",
                "listDebug",
            ),
            (
                "std/maybe::Show",
                "core.maybe.show",
                "_ssrg_show_maybeShow",
                "maybeShow",
            ),
            (
                "std/maybe::Debug",
                "core.maybe.debug",
                "_ssrg_debug_maybeDebug",
                "maybeDebug",
            ),
            (
                "std/either::Show",
                "core.either.show",
                "_ssrg_show_eitherShow",
                "eitherShow",
            ),
            (
                "std/either::Debug",
                "core.either.debug",
                "_ssrg_debug_eitherDebug",
                "eitherDebug",
            ),
            (
                "std/range::Show",
                "core.range.show",
                "_ssrg_show_rangeShow",
                "rangeShow",
            ),
            (
                "std/range::Debug",
                "core.range.debug",
                "_ssrg_debug_rangeDebug",
                "rangeDebug",
            ),
            (
                "std/tuple::Show",
                "core.tuple.show",
                "_ssrg_show_tupleShow",
                "tupleShow",
            ),
            (
                "std/tuple::Debug",
                "core.tuple.debug",
                "_ssrg_debug_tupleDebug",
                "tupleDebug",
            ),
            (
                "std/record::Show",
                "core.record.show",
                "_ssrg_show_recordShow",
                "recordShow",
            ),
            (
                "std/record::Debug",
                "core.record.debug",
                "_ssrg_debug_recordDebug",
                "recordDebug",
            ),
        ] {
            let dictionary = runtime_display_dictionary_for_feature(feature).unwrap();
            assert_eq!(dictionary.local_name, local_name);
            assert_eq!(dictionary.module, "@seseragi/runtime/show");
            assert_eq!(dictionary.export_name, export_name);
            assert_eq!(dictionary.source_map_name, export_name);
            assert_eq!(
                runtime_display_dictionary_for_identity(identity),
                Some(dictionary)
            );
        }
    }

    #[test]
    fn rejects_unknown_display_dictionary_features() {
        assert!(runtime_display_dictionary_for_feature("core.rational.show").is_none());
        assert!(runtime_display_dictionary_for_identity("Show<fixture/local::Detail>").is_none());
    }
}
