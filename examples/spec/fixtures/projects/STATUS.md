# Project fixture status

このfileは `inventory.json` から生成します。directoryの存在だけを実装済みの根拠にせず、
`current` は通常product routeのtest evidenceを持つfixtureだけを表します。

## Current product-route fixtures (101)

| Fixture | Phase | Runner | Evidence |
| --- | --- | --- | --- |
| `array-index` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `benchmark-discovery` | `tooling` | `cli-benchmark` | `crates/seseragi-cli/tests/benchmark.rs` |
| `callable-values` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `char-literal` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `child-process-captured` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `cli-build-nested` | `run` | `cli-build`, `cli-run` | `crates/seseragi-cli/tests/build.rs` |
| `combined-re-exports` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `doc-tests` | `tooling` | `cli-doc` | `crates/seseragi-cli/tests/doc.rs` |
| `dom-hydration-mismatch` | `run` | `cli-build` | `apps/playground/tests/dom-lifecycle-browser.test.ts` |
| `dom-reactive-bindings` | `run` | `cli-build` | `apps/playground/tests/dom-lifecycle-browser.test.ts` |
| `dom-signal-lifecycle` | `run` | `cli-build` | `apps/playground/tests/dom-lifecycle-browser.test.ts` |
| `dts-basic-conversion` | `convert` | `cli-dts` | `crates/seseragi-cli/tests/dts.rs` |
| `dts-callback-during-call` | `convert` | `cli-dts` | `crates/seseragi-cli/tests/dts.rs` |
| `dts-callback-missing-release` | `diagnostic` | `cli-dts` | `crates/seseragi-cli/tests/dts.rs` |
| `dts-declaration-merge` | `convert` | `cli-dts` | `crates/seseragi-cli/tests/dts.rs` |
| `dts-generated-name` | `convert` | `cli-dts` | `crates/seseragi-cli/tests/dts.rs` |
| `dts-generic-schema` | `run` | `cli-dts`, `cli-build`, `cli-run` | `crates/seseragi-cli/tests/generic_schema.rs` |
| `dts-namespace-runtime` | `convert` | `cli-dts`, `cli-run` | `crates/seseragi-cli/tests/dts.rs` |
| `dts-overload-selection` | `convert` | `cli-dts` | `crates/seseragi-cli/tests/dts.rs` |
| `dts-unsupported-any` | `diagnostic` | `cli-dts` | `crates/seseragi-cli/tests/dts.rs` |
| `effect-concurrency-primitives` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `effect-match` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `effect-resource-scope` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `effect-stream-simultaneous-failure` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `effect-tail-recursion` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `effect-temporal-control` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `effect-until` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `entry-rooted-runtime` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `file-multipart-browser-e2e` | `run` | `cli-build` | `apps/playground/tests/file-multipart-browser.test.ts` |
| `file-target-mismatch` | `diagnostic` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `filesystem-temporary-cleanup` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `foreign-failure-phases` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `foreign-pure-load` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `foreign-string-scalars` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `foreign-task-load` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `foreign-task-single-flight` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `foreign-web-load` | `run` | `cli-build` | `crates/seseragi-cli/tests/build.rs` |
| `hkt-erasure` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `http-non-success-response` | `run` | `cli-run` | `crates/seseragi-cli/tests/http_fixtures.rs` |
| `http-stream-events` | `run` | `cli-run` | `crates/seseragi-cli/tests/http_fixtures.rs` |
| `imported-derived-json-codecs` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `imported-derived-show-debug` | `run` | `cli-run` | `crates/seseragi-cli/tests/project_fixtures.rs` |
| `imported-derived-structural` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `inline-polymorphic-inference` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `list-cons` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `local-effect-fn` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `local-rec` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `log-correlation` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `logical-short-circuit` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `maybe-fallback` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `module-generic-nominal-identity` | `run` | `wasm-project` | `apps/playground/tests/playground.integration.test.ts` |
| `modules-cycle` | `diagnostic` | `cli-lint` | `crates/seseragi-cli/tests/project_fixtures.rs` |
| `modules-private-access` | `diagnostic` | `cli-lint` | `crates/seseragi-cli/tests/project_fixtures.rs` |
| `modules-reexport-run` | `run` | `cli-run` | `crates/seseragi-cli/tests/project_fixtures.rs` |
| `monoid-wrappers` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `namespaced-reduce-rejection` | `diagnostic` | `cli-build`, `wasm-project` | `crates/seseragi-cli/tests/build.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `opaque-struct` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `package-invalid-manifest` | `diagnostic` | `cli-lint` | `crates/seseragi-cli/tests/project_fixtures.rs` |
| `package-path-dependency` | `run` | `project-loader` | `crates/seseragi-project/src/local_project/tests.rs` |
| `package-path-dependency-basic` | `run` | `cli-run`, `project-loader` | `crates/seseragi-cli/tests/run.rs`<br>`crates/seseragi-driver/src/local_project.rs` |
| `package-stale-lock` | `diagnostic` | `project-loader` | `crates/seseragi-project/src/lockfile/tests.rs` |
| `package-undeclared-dependency` | `diagnostic` | `cli-lint` | `crates/seseragi-cli/tests/project_fixtures.rs` |
| `performance-profile-equivalence` | `run` | `cli-build`, `cli-run` | `crates/seseragi-cli/tests/profiles.rs` |
| `performance-release-shapes` | `compile` | `cli-build`, `cli-run` | `crates/seseragi-cli/tests/profiles.rs` |
| `performance-stack-safety` | `run` | `cli-build`, `cli-run` | `crates/seseragi-cli/tests/profiles.rs` |
| `postgres-application` | `run` | `cli-build`, `cli-run` | `crates/seseragi-cli/tests/build.rs`<br>`crates/seseragi-cli/tests/run.rs` |
| `prelude-reduce-lambda` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `process-shutdown-cancel` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `process-shutdown-forward` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `production-reachability` | `run` | `cli-build` | `crates/seseragi-cli/tests/production.rs` |
| `provider-http-client-e2e` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `provider-http-server-e2e` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `provider-websocket-e2e` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `random-seed` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `random-shuffle` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `signal-transaction-lifetime` | `run` | `cli-run` | `crates/seseragi-cli/tests/project_fixtures.rs` |
| `source-map-rejection` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `sqlite-application` | `run` | `cli-build`, `cli-run` | `crates/seseragi-cli/tests/build.rs`<br>`crates/seseragi-cli/tests/run.rs` |
| `sse-server-client-e2e` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `standard-evidence-parity` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `std-parity-portable` | `run` | `cli-build`, `cli-run`, `lsp-project`, `wasm-project` | `crates/seseragi-cli/tests/build.rs`<br>`crates/seseragi-cli/tests/run.rs`<br>`crates/seseragi-lsp/tests/stdio.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `std-parity-target` | `diagnostic` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `stdin-lines` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `stream-cold-resource` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `struct-field-generic-identity` | `run` | `wasm-project` | `apps/playground/tests/playground.integration.test.ts` |
| `target-capabilities` | `tooling` | `cli-target` | `crates/seseragi-cli/tests/tool_schema.rs` |
| `test-discovery` | `test` | `cli-test` | `crates/seseragi-cli/tests/project_fixtures.rs` |
| `timezones-dst` | `run` | `cli-run` | `crates/seseragi-cli/tests/run.rs` |
| `transformers` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `typeclass-operator-parity` | `run` | `cli-run`, `wasm-project` | `crates/seseragi-cli/tests/run.rs`<br>`apps/playground/tests/playground.integration.test.ts` |
| `typescript-abi-constrained` | `diagnostic` | `cli-build` | `crates/seseragi-cli/tests/library.rs` |
| `typescript-abi-generic` | `tooling` | `cli-build` | `crates/seseragi-cli/tests/library.rs` |
| `web-assets` | `run` | `cli-build` | `crates/seseragi-cli/tests/build.rs`<br>`crates/seseragi-cli/tests/dev.rs` |
| `web-form-reset` | `compile` | `cli-build` | `apps/playground/tests/web-form-reset-browser.test.ts` |
| `web-kept-elements` | `compile` | `cli-build` | `apps/playground/tests/web-kept-elements-browser.test.ts` |
| `web-mount-edges` | `compile` | `cli-build` | `apps/playground/tests/web-mount-edges-browser.test.ts` |
| `web-nested-handlers` | `compile` | `cli-build` | `apps/playground/tests/web-nested-handlers-browser.test.ts` |
| `web-nested-scroll` | `compile` | `cli-build` | `apps/playground/tests/web-nested-scroll-browser.test.ts` |
| `web-region-select` | `compile` | `cli-build` | `apps/playground/tests/web-region-select-browser.test.ts` |
| `web-scene-interaction` | `compile` | `cli-build` | `apps/playground/tests/web-scene-interaction-browser.test.ts` |
| `web-split-input` | `compile` | `cli-build` | `apps/playground/tests/web-split-input-browser.test.ts` |

## Contract-only fixtures (0)

| Fixture | Phase | Runner | Evidence |
| --- | --- | --- | --- |

## Promotion rule

`contract-only` を `current` へ昇格する変更は、planned runnerを通常の CLI / LSP / project loader / WASM routeへ置き換え、
fixture directoryを直接参照するtest evidenceを同じ変更で追加します。inventory checkerはevidence fileの存在とfixture参照を検証します。
