//! `seseragi target capabilities TARGET --json` (spec 12.19): what a build
//! for the target may require. The answer comes from the same service profile
//! and provider catalog that a build checks a program's requirements against.

use serde_json::{json, Value};
use seseragi_driver::ProjectProviderConfiguration;
use std::collections::BTreeSet;

/// The name of each service in the answer and its identity in a program.
const SERVICES: &[(&str, &str)] = &[
    ("childProcesses", "std/child-process::ChildProcesses"),
    ("clock", "std/clock::Clock"),
    ("console", "std/prelude::Console"),
    ("entropy", "std/entropy::Entropy"),
    ("fileSystem", "std/fs::FileSystem"),
    ("http", "std/http::HttpClient"),
    ("httpServer", "std/http/server::HttpServer"),
    ("logger", "std/log::Logger"),
    ("navigation", "std/web/navigation::Navigation"),
    ("postgres", "seseragi/postgres::Postgres"),
    ("process", "std/process::Process"),
    ("random", "std/random::Random"),
    ("sqlite", "seseragi/sqlite::Sqlite"),
    ("stdin", "std/prelude::Stdin"),
    ("storage", "std/web/storage::Storage"),
    ("timeZones", "std/time::TimeZones"),
    ("webDom", "std/web/dom::Dom"),
    ("webSocketClient", "std/websocket::WebSocketClient"),
    ("webSocketServer", "std/websocket/server::WebSocketServer"),
];

pub(crate) fn target(arguments: &[String]) -> Result<i32, String> {
    let name = match arguments {
        [command, name, json] if command == "capabilities" && json == "--json" => name,
        [command, json, name] if command == "capabilities" && json == "--json" => name,
        _ => return Err("target requires `capabilities TARGET --json`".to_owned()),
    };
    match capabilities(name) {
        Ok(answer) => {
            println!("{answer}");
            Ok(0)
        }
        Err(message) => {
            let diagnostic = json!({
                "schema": 1,
                "diagnostics": [{
                    "code": "SES-K0203",
                    "severity": "Error",
                    "message": message,
                }],
            });
            eprintln!("{diagnostic}");
            Ok(2)
        }
    }
}

fn capabilities(name: &str) -> Result<Value, String> {
    let (configuration, family, javascript) = match name {
        "process" => (
            seseragi_runtime::bun_process_provider_configuration()?,
            "javascript",
            true,
        ),
        "web" => (
            seseragi_runtime::browser_provider_configuration()?,
            "javascript",
            true,
        ),
        "native" => (
            seseragi_runtime::native_process_provider_configuration()?,
            "native",
            false,
        ),
        _ => {
            return Err(format!(
                "unknown target `{name}`; expected `process`, `web` or `native`"
            ))
        }
    };
    Ok(json!({
        "schema": 1,
        "target": {
            "id": name,
            "adapterVersion": seseragi_release::TOOLCHAIN_VERSION,
            "runtimeFamily": family,
            "runtimeVersion": seseragi_release::TOOLCHAIN_VERSION,
        },
        "services": services(&configuration)?,
        "features": {
            "foreign.pure-load": javascript,
            "foreign.task-load": javascript,
            "runtime.threads": false,
            "runtime.wasm": name == "web",
            "source-map.cross-language": javascript,
        },
    }))
}

fn services(configuration: &ProjectProviderConfiguration) -> Result<Vec<Value>, String> {
    let context = &configuration.context;
    let builtin = seseragi_driver::builtin_services(&context.target)
        .ok_or_else(|| format!("no service profile for {}", context.target))?;
    // A Contract without a default provider needs one from a dependency.
    let contracts = configuration
        .contracts
        .iter()
        .map(|contract| contract.identity.as_str())
        .collect::<BTreeSet<_>>();
    Ok(SERVICES
        .iter()
        .map(|(name, identity)| {
            let availability =
                if builtin.contains(identity) || context.defaults.contains_key(*identity) {
                    "Required"
                } else if contracts.contains(identity) {
                    "Optional"
                } else {
                    "Unavailable"
                };
            let details = if availability == "Unavailable" {
                json!({})
            } else {
                details(name)
            };
            json!({ "name": name, "availability": availability, "details": details })
        })
        .collect())
}

/// What the standard library promises for a service on every target that
/// provides it.
fn details(name: &str) -> Value {
    match name {
        "fileSystem" => json!({ "atomicReplace": true, "symlink": true }),
        "http" => json!({ "streaming": true }),
        "process" => json!({ "gracefulShutdown": true, "signals": true }),
        "webDom" => json!({ "hydration": true }),
        _ => json!({}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_service_of_a_catalog_has_a_name() {
        for configuration in [
            seseragi_runtime::bun_process_provider_configuration().unwrap(),
            seseragi_runtime::browser_provider_configuration().unwrap(),
            seseragi_runtime::native_process_provider_configuration().unwrap(),
        ] {
            let builtin = seseragi_driver::builtin_services(&configuration.context.target).unwrap();
            let contracts = configuration.contracts.iter().map(|c| c.identity.as_str());
            for service in builtin.iter().copied().chain(contracts) {
                assert!(
                    SERVICES.iter().any(|(_, identity)| *identity == service),
                    "{service}"
                );
            }
        }
        assert!(SERVICES.is_sorted());
    }
}
