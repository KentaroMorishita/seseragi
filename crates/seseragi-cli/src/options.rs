//! `seseragi options --json` (spec 12.19): the options each command accepts.
//! It lists only what this binary accepts, so an option that the
//! specification names and a command rejects does not appear.

use serde_json::{json, Value as Json};

struct Command {
    name: &'static str,
    options: &'static [CommandOption],
}

struct CommandOption {
    /// Stable within a language major version.
    id: &'static str,
    flags: &'static [&'static str],
    value: Value,
    repeatable: bool,
    /// Used when neither the command line, the manifest nor the target
    /// decides.
    default: Default,
    manifest_key: Option<&'static str>,
}

#[derive(Clone, Copy)]
enum Value {
    Boolean,
    Integer,
    Float,
    String,
    Enum(&'static [&'static str]),
    Path,
}

#[derive(Clone, Copy)]
enum Default {
    None,
    Boolean(bool),
    Integer(i64),
    Float(f64),
    String(&'static str),
}

impl CommandOption {
    const fn new(id: &'static str, flags: &'static [&'static str], value: Value) -> Self {
        let default = match value {
            Value::Boolean => Default::Boolean(false),
            _ => Default::None,
        };
        Self {
            id,
            flags,
            value,
            repeatable: false,
            default,
            manifest_key: None,
        }
    }

    const fn default(mut self, default: Default) -> Self {
        self.default = default;
        self
    }

    const fn manifest(mut self, key: &'static str) -> Self {
        self.manifest_key = Some(key);
        self
    }

    const fn repeatable(mut self) -> Self {
        self.repeatable = true;
        self
    }

    fn is_experimental(&self) -> bool {
        self.id.starts_with("experimental-")
    }

    fn json(&self) -> Json {
        let (value, enum_values) = match self.value {
            Value::Boolean => ("Boolean", None),
            Value::Integer => ("Integer", None),
            Value::Float => ("Float", None),
            Value::String => ("String", None),
            Value::Enum(values) => ("Enum", Some(values)),
            Value::Path => ("Path", None),
        };
        let mut option = json!({
            "id": self.id,
            "flags": self.flags,
            "value": value,
            "repeatable": self.repeatable,
            "default": match self.default {
                Default::None => Json::Null,
                Default::Boolean(value) => value.into(),
                Default::Integer(value) => value.into(),
                Default::Float(value) => value.into(),
                Default::String(value) => value.into(),
            },
            "manifestKey": self.manifest_key,
            "stability": if self.is_experimental() { "Experimental" } else { "Stable" },
        });
        if let Some(values) = enum_values {
            option["enumValues"] = values.into();
        }
        option
    }
}

use CommandOption as O;

const PROFILES: Value = Value::Enum(&["development", "release"]);
const HELP: O = O::new("help", &["--help", "-h"], Value::Boolean);
const PROFILE: O = O::new("profile", &["--profile"], PROFILES)
    .default(Default::String("development"))
    .manifest("build.profile");
const DIAGNOSTIC_FORMAT: O = O::new(
    "diagnostic-format",
    &["--diagnostic-format"],
    Value::Enum(&["text", "json"]),
)
.default(Default::String("text"));
const DENY_WARNINGS: O = O::new("deny-warnings", &["--deny-warnings"], Value::Boolean);
const LOCKED: O = O::new("locked", &["--locked"], Value::Boolean);
const FILTER: O = O::new("filter", &["--filter"], Value::String);
const EXACT: O = O::new("exact", &["--exact"], Value::String);
const SEED: O = O::new("seed", &["--seed"], Value::Integer).default(Default::Integer(0));
const JSON: O = O::new("json", &["--json"], Value::Boolean);

const TEST_TARGETS: Value = Value::Enum(crate::target::TEST_TARGETS);
const TIMEOUT_FLAGS: &[&str] = &["--timeout", "--timeout-ms"];

const EXPERIMENTAL_ENTRY: O = O::new("experimental-entry", &["--entry"], Value::String);
const EXPERIMENTAL_OUT_DIR: O = O::new("experimental-out-dir", &["--out-dir"], Value::Path);
const EXPERIMENTAL_PROVIDER: O =
    O::new("experimental-provider", &["--provider"], Value::String).repeatable();
const EXPERIMENTAL_PROFILE: O = O::new("experimental-profile", &["--profile"], PROFILES)
    .default(Default::String("development"));

const COMMANDS: &[Command] = &[
    Command {
        name: "benchmark",
        options: &[
            O::new("baseline", &["--baseline"], Value::Path),
            O::new("cleanup-grace-ms", &["--cleanup-grace-ms"], Value::Integer)
                .default(Default::Integer(5000)),
            EXACT,
            FILTER,
            HELP,
            JSON,
            O::new(
                "minimum-sample-ms",
                &["--minimum-sample-ms"],
                Value::Integer,
            )
            .default(Default::Integer(100))
            .manifest("benchmark.minimum_sample_ms"),
            O::new(
                "regression-threshold-percent",
                &["--regression-threshold-percent"],
                Value::Float,
            )
            .default(Default::Float(5.0))
            .manifest("benchmark.regression_threshold_percent"),
            O::new("samples", &["--samples"], Value::Integer)
                .default(Default::Integer(50))
                .manifest("benchmark.samples"),
            O::new("save-baseline", &["--save-baseline"], Value::Path),
            SEED,
            O::new("target", &["--target"], TEST_TARGETS).manifest("benchmark.target"),
            O::new("timeout-ms", TIMEOUT_FLAGS, Value::Integer).default(Default::Integer(30000)),
            O::new("warmup", &["--warmup"], Value::Integer)
                .default(Default::Integer(10))
                .manifest("benchmark.warmup"),
        ],
    },
    Command {
        name: "build",
        options: &[
            DENY_WARNINGS,
            DIAGNOSTIC_FORMAT,
            O::new(
                "emit",
                &["--emit"],
                Value::Enum(&[
                    "javascript",
                    "library",
                    "embedding",
                    "declarations",
                    "interface",
                    "none",
                ]),
            )
            .default(Default::String("javascript")),
            HELP,
            O::new(
                "host-target",
                &["--host-target"],
                Value::Enum(&["bun-process", "node-process", "workers"]),
            )
            .default(Default::String("bun-process")),
            LOCKED,
            O::new("out-dir", &["--out-dir"], Value::Path).default(Default::String("dist")),
            PROFILE,
            O::new(
                "source-map",
                &["--source-map"],
                Value::Enum(&["emit", "omit"]),
            ),
            O::new(
                "target",
                &["--target"],
                Value::Enum(&["process", "web", "wasm", "native"]),
            )
            .manifest("run.target"),
        ],
    },
    Command {
        name: "dev",
        options: &[
            HELP,
            O::new("host", &["--host"], Value::String).default(Default::String("127.0.0.1")),
            O::new("open", &["--open"], Value::Boolean),
            O::new("port", &["--port"], Value::Integer).default(Default::Integer(3000)),
            O::new(
                "target",
                &["--target"],
                Value::Enum(&["web", "wasm", "native"]),
            )
            .default(Default::String("web"))
            .manifest("run.target"),
        ],
    },
    Command {
        name: "doc",
        options: &[
            HELP,
            O::new("include-private", &["--include-private"], Value::Boolean),
            O::new("output", &["--output"], Value::Path).default(Default::String("dist/doc")),
            O::new(
                "target",
                &["--target"],
                Value::Enum(crate::target::DOC_TARGETS),
            )
            .default(Default::String("node")),
            O::new("test", &["--test"], Value::Boolean),
        ],
    },
    Command {
        name: "dts convert",
        options: &[O::new("entry", &["--entry"], Value::String), HELP],
    },
    Command {
        name: "experimental build-native",
        options: &[
            EXPERIMENTAL_ENTRY,
            EXPERIMENTAL_OUT_DIR,
            EXPERIMENTAL_PROFILE,
            EXPERIMENTAL_PROVIDER,
            HELP,
        ],
    },
    Command {
        name: "experimental build-wasm",
        options: &[
            O::new("experimental-export", &["--export"], Value::String).repeatable(),
            EXPERIMENTAL_OUT_DIR,
            EXPERIMENTAL_PROFILE,
            HELP,
        ],
    },
    Command {
        name: "experimental emit-rust",
        options: &[
            EXPERIMENTAL_ENTRY,
            O::new("experimental-output", &["--output"], Value::Path),
            EXPERIMENTAL_PROVIDER,
            HELP,
        ],
    },
    Command {
        name: "format",
        options: &[
            O::new("check", &["--check"], Value::Boolean),
            DIAGNOSTIC_FORMAT,
            HELP,
            O::new("range-end-byte", &["--range-end-byte"], Value::Integer),
            O::new("range-start-byte", &["--range-start-byte"], Value::Integer),
            O::new("stdin-file", &["--stdin-file"], Value::Path),
        ],
    },
    Command {
        name: "lint",
        options: &[
            DENY_WARNINGS,
            DIAGNOSTIC_FORMAT,
            O::new("explain", &["--explain"], Value::String),
            HELP,
        ],
    },
    Command {
        name: "lock update",
        options: &[HELP],
    },
    Command {
        name: "new",
        options: &[HELP],
    },
    Command {
        name: "options",
        options: &[HELP, JSON],
    },
    Command {
        name: "run",
        options: &[
            DENY_WARNINGS,
            DIAGNOSTIC_FORMAT,
            O::new("hash-seed", &["--hash-seed"], Value::String)
                .default(Default::String("entropy"))
                .manifest("run.hash_seed"),
            HELP,
            LOCKED,
            PROFILE,
            O::new("random-seed", &["--random-seed"], Value::String)
                .default(Default::String("entropy"))
                .manifest("run.random_seed"),
            O::new("show-internals", &["--show-internals"], Value::Boolean),
            O::new(
                "shutdown-grace-ms",
                &["--shutdown-grace-ms"],
                Value::Integer,
            )
            .default(Default::Integer(10000))
            .manifest("run.shutdown_grace_ms"),
            O::new(
                "signal-mode",
                &["--signal-mode"],
                Value::Enum(&["cancel", "forward"]),
            )
            .default(Default::String("cancel"))
            .manifest("run.signal_mode"),
            O::new("target", &["--target"], Value::Enum(&["process", "native"]))
                .default(Default::String("process"))
                .manifest("run.target"),
        ],
    },
    Command {
        name: "target capabilities",
        options: &[HELP, JSON],
    },
    Command {
        name: "test",
        options: &[
            EXACT,
            FILTER,
            HELP,
            O::new("jobs", &["--jobs"], Value::Integer)
                .default(Default::Integer(1))
                .manifest("test.jobs"),
            SEED.manifest("test.seed"),
            O::new("target", &["--target"], TEST_TARGETS).manifest("test.target"),
            O::new("timeout-ms", TIMEOUT_FLAGS, Value::Integer)
                .default(Default::Integer(30000))
                .manifest("test.timeout_ms"),
        ],
    },
    Command {
        name: "upgrade",
        options: &[O::new("check", &["--check"], Value::Boolean), HELP],
    },
];

pub(crate) fn options(arguments: &[String]) -> Result<i32, String> {
    if !matches!(arguments, [flag] if flag == "--json") {
        return Err("options requires `--json`".to_owned());
    }
    println!("{}", schema());
    Ok(0)
}

fn schema() -> Json {
    json!({
        "schema": 1,
        "toolVersion": seseragi_release::TOOLCHAIN_VERSION,
        "languageVersion": seseragi_project::IMPLEMENTED_LANGUAGE_VERSION,
        "unicodeVersion": seseragi_project::UNICODE_VERSION,
        "commands": COMMANDS
            .iter()
            .map(|command| json!({
                "name": command.name,
                "options": command.options.iter().map(CommandOption::json).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn commands_and_options_are_sorted_and_unique() {
        assert!(COMMANDS.windows(2).all(|pair| pair[0].name < pair[1].name));
        for command in COMMANDS {
            assert!(
                command
                    .options
                    .windows(2)
                    .all(|pair| pair[0].id < pair[1].id),
                "{}",
                command.name
            );
        }
    }

    /// The help page and the schema describe the same options. One page
    /// covers the `experimental` commands.
    #[test]
    fn the_help_pages_and_the_schema_list_the_same_flags() {
        for (page, documented) in crate::help::documented_flags() {
            let options = COMMANDS
                .iter()
                .filter(|command| {
                    command.name == page || command.name.split(' ').next() == Some(page)
                })
                .flat_map(|command| command.options)
                .filter(|option| option.id != "help")
                .collect::<Vec<_>>();
            for option in &options {
                assert!(
                    option.flags.iter().any(|flag| documented.contains(flag)),
                    "{page}: {}",
                    option.id
                );
            }
            let accepted = options
                .iter()
                .flat_map(|option| option.flags.iter().copied())
                .collect::<BTreeSet<_>>();
            for flag in documented {
                assert!(accepted.contains(flag), "{page}: {flag}");
            }
        }
    }

    /// An option that falls back to the manifest says so in its help page,
    /// together with the value used when the manifest has none.
    #[test]
    fn the_help_pages_name_the_manifest_keys_and_defaults() {
        for command in COMMANDS {
            for option in command.options {
                let Some((section, key)) = option.manifest_key.and_then(|key| key.split_once('.'))
                else {
                    continue;
                };
                let documented = option
                    .flags
                    .iter()
                    .find_map(|flag| crate::help::documented_default(command.name, flag))
                    .unwrap_or_default();
                let name = format!("{} {}: {documented}", command.name, option.id);
                assert!(
                    documented.contains(&format!("the manifest's [{section}].{key}")),
                    "{name}"
                );
                let default = match option.default {
                    Default::None => continue,
                    Default::Boolean(value) => value.to_string(),
                    Default::Integer(value) => value.to_string(),
                    Default::Float(value) => format!("{value:?}"),
                    Default::String(value) => value.to_owned(),
                };
                assert!(documented.ends_with(&format!(", else {default}")), "{name}");
            }
        }
    }
}
