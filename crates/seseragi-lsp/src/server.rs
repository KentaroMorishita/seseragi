use crate::capabilities::{negotiate_position_encoding, position_encoding_name};
use crate::diagnostics;
use crate::features::{self, DocumentState, SEMANTIC_TOKEN_TYPES};
use crate::model::{
    CodeActionParams, DidChangeParams, DidChangeWatchedFilesParams,
    DidChangeWorkspaceFoldersParams, DidCloseParams, DidOpenParams, DocumentFormattingParams,
    DocumentSymbolParams, ExecuteCommandParams, ExplainDiagnosticArgument, InitializeParams,
    InlayHintParams, MarkupKind, ReferencesParams, RenameParams, SelectionRangeParams,
    SemanticTokensParams, TextDocumentPositionParams, WorkspaceSymbolParams,
};
use crate::protocol::{self, ProtocolError};
use crate::workspace::{
    self, file_path, project_key_for, workspace_folder_paths, OpenDocument, ProjectKey,
    ProjectSnapshot,
};
use serde::Deserialize;
use serde_json::{json, Value};
use seseragi_source::{LineIndexError, PositionEncoding};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::{BufRead, Write};

#[derive(Debug)]
pub enum ServerError {
    Protocol(ProtocolError),
    InvalidCompilerRange(LineIndexError),
}

impl fmt::Display for ServerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protocol(error) => error.fmt(formatter),
            Self::InvalidCompilerRange(error) => {
                write!(
                    formatter,
                    "compiler emitted an invalid diagnostic range: {error}"
                )
            }
        }
    }
}

impl std::error::Error for ServerError {}

impl From<ProtocolError> for ServerError {
    fn from(error: ProtocolError) -> Self {
        Self::Protocol(error)
    }
}

impl From<LineIndexError> for ServerError {
    fn from(error: LineIndexError) -> Self {
        Self::InvalidCompilerRange(error)
    }
}

#[derive(Default)]
struct State {
    encoding: Option<PositionEncoding>,
    hover_markup: MarkupKind,
    hierarchical_symbols: bool,
    completion_markup: MarkupKind,
    signature_markup: MarkupKind,
    workspace_folders: Vec<std::path::PathBuf>,
    open_documents: BTreeMap<String, OpenDocument>,
    scratch_documents: BTreeMap<String, DocumentState>,
    projects: BTreeMap<ProjectKey, ProjectSnapshot>,
    documents: BTreeMap<String, DocumentState>,
    /// The last diagnostics of the documents that point into another one. They
    /// can change with that document.
    linked_diagnostics: BTreeMap<String, Value>,
    inlay_hints: features::InlayHintSettings,
    shutdown_requested: bool,
}

pub fn run(reader: impl BufRead, writer: impl Write) -> Result<(), ServerError> {
    run_with_exit_code(reader, writer).map(|_| ())
}

pub fn run_with_exit_code(
    mut reader: impl BufRead,
    mut writer: impl Write,
) -> Result<i32, ServerError> {
    let mut state = State::default();
    while let Some(message) = protocol::read_message(&mut reader)? {
        let method = message.get("method").and_then(Value::as_str);
        if method == Some("exit") {
            return Ok(if state.shutdown_requested { 0 } else { 1 });
        }
        for outgoing in state.handle(message)? {
            protocol::write_message(&mut writer, &outgoing)?;
        }
    }
    Ok(0)
}

impl State {
    fn handle(&mut self, message: Value) -> Result<Vec<Value>, ServerError> {
        let method = message.get("method").and_then(Value::as_str);
        let id = message.get("id").cloned();
        if self.shutdown_requested {
            return Ok(if id.is_some() {
                vec![error_response(
                    id,
                    -32600,
                    "Invalid Request: server is shutting down".to_owned(),
                )]
            } else {
                Vec::new()
            });
        }
        match method {
            Some("initialize") => {
                let params: InitializeParams = parse_params(&message).unwrap_or_default();
                self.workspace_folders = workspace_folder_paths(
                    params
                        .workspace_folders
                        .as_ref()
                        .into_iter()
                        .flatten()
                        .map(|folder| folder.uri.clone()),
                    params.root_uri.clone(),
                );
                if let Some(settings) = message
                    .pointer("/params/initializationOptions/inlayHints")
                    .and_then(features::InlayHintSettings::from_json)
                {
                    self.inlay_hints = settings;
                }
                let encoding =
                    negotiate_position_encoding(&params.capabilities.general.position_encodings);
                self.encoding = Some(encoding);
                self.hierarchical_symbols = params
                    .capabilities
                    .text_document
                    .document_symbol
                    .hierarchical_document_symbol_support;
                self.hover_markup =
                    MarkupKind::negotiate(&params.capabilities.text_document.hover.content_format);
                self.completion_markup = MarkupKind::negotiate(
                    &params
                        .capabilities
                        .text_document
                        .completion
                        .completion_item
                        .documentation_format,
                );
                self.signature_markup = MarkupKind::negotiate(
                    &params
                        .capabilities
                        .text_document
                        .signature_help
                        .signature_information
                        .documentation_format,
                );
                Ok(vec![response(
                    id,
                    json!({
                        "capabilities": {
                            "positionEncoding": position_encoding_name(encoding),
                            "textDocumentSync": {"openClose": true, "change": 1},
                            "workspace": {
                                "workspaceFolders": {
                                    "supported": true,
                                    "changeNotifications": true
                                }
                            },
                            "hoverProvider": true,
                            "completionProvider": {
                                "resolveProvider": false,
                                "triggerCharacters": ["."]
                            },
                            "signatureHelpProvider": {
                                "triggerCharacters": [" ", "(", ","]
                            },
                            "definitionProvider": true,
                            "referencesProvider": true,
                            "renameProvider": {"prepareProvider": true},
                            "workspaceSymbolProvider": true,
                            "documentSymbolProvider": true,
                            "codeActionProvider": true,
                            "executeCommandProvider": {
                                "commands": [features::EXPLAIN_DIAGNOSTIC]
                            },
                            "documentFormattingProvider": true,
                            "documentRangeFormattingProvider": true,
                            "inlayHintProvider": true,
                            "documentHighlightProvider": true,
                            "foldingRangeProvider": true,
                            "selectionRangeProvider": true,
                            "typeDefinitionProvider": true,
                            "implementationProvider": true,
                            "semanticTokensProvider": {
                                "legend": {
                                    "tokenTypes": SEMANTIC_TOKEN_TYPES,
                                    "tokenModifiers": ["deprecated"]
                                },
                                "full": true,
                                "range": false
                            }
                        },
                        "serverInfo": {
                            "name": crate::SERVER_NAME,
                            "version": crate::SERVER_VERSION
                        },
                        "experimental": {
                            "seseragi": {
                                "protocolVersion": crate::PROTOCOL_VERSION,
                                "analysisSchemaVersion": crate::ANALYSIS_SCHEMA_VERSION,
                                "build": seseragi_release::build_metadata(crate::SERVER_NAME)
                            }
                        }
                    }),
                )])
            }
            Some("initialized") => Ok(Vec::new()),
            Some("shutdown") => {
                self.shutdown_requested = true;
                Ok(vec![response(id, Value::Null)])
            }
            Some("textDocument/didOpen") => {
                let params: DidOpenParams = match parse_params(&message) {
                    Some(params) => params,
                    None => return Ok(Vec::new()),
                };
                let uri = params.text_document.uri;
                self.open_documents.insert(
                    uri.clone(),
                    OpenDocument {
                        version: params.text_document.version,
                        source: params.text_document.text,
                        path: file_path(&uri),
                    },
                );
                self.reanalyze_document(&uri)
            }
            Some("textDocument/didChange") => {
                let params: DidChangeParams = match parse_params(&message) {
                    Some(params) => params,
                    None => return Ok(Vec::new()),
                };
                let Some(change) = params.content_changes.into_iter().last() else {
                    return Ok(Vec::new());
                };
                let uri = params.text_document.uri;
                let path = self
                    .open_documents
                    .get(&uri)
                    .and_then(|document| document.path.clone())
                    .or_else(|| file_path(&uri));
                self.open_documents.insert(
                    uri.clone(),
                    OpenDocument {
                        version: params.text_document.version,
                        source: change.text,
                        path,
                    },
                );
                self.reanalyze_document(&uri)
            }
            Some("textDocument/didClose") => {
                let params: DidCloseParams = match parse_params(&message) {
                    Some(params) => params,
                    None => return Ok(Vec::new()),
                };
                self.close_document(&params.text_document.uri)
            }
            Some("workspace/didChangeWatchedFiles") => {
                let params: DidChangeWatchedFilesParams = match parse_params(&message) {
                    Some(params) => params,
                    None => return Ok(Vec::new()),
                };
                self.reanalyze_watched_files(params)
            }
            Some("workspace/didChangeWorkspaceFolders") => {
                let params: DidChangeWorkspaceFoldersParams = match parse_params(&message) {
                    Some(params) => params,
                    None => return Ok(Vec::new()),
                };
                self.change_workspace_folders(params)
            }
            Some("workspace/didChangeConfiguration") => {
                if let Some(settings) = message
                    .pointer("/params/settings/seseragi/inlayHints")
                    .and_then(features::InlayHintSettings::from_json)
                {
                    self.inlay_hints = settings;
                }
                Ok(Vec::new())
            }
            Some("textDocument/inlayHint") => {
                let settings = self.inlay_hints;
                let result = parse_params::<InlayHintParams>(&message)
                    .and_then(|params| {
                        let document = self.documents.get(&params.text_document.uri)?;
                        let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
                        let (start, end) = document.inlay_hint_bounds(params.range, encoding)?;
                        Some(features::inlay_hints(
                            document, start, end, settings, encoding,
                        ))
                    })
                    .unwrap_or_else(|| json!([]));
                Ok(vec![response(id, result)])
            }
            Some("textDocument/documentHighlight") => Ok(vec![self.position_response(
                id,
                &message,
                |document, params, encoding| {
                    features::document_highlights(document, params, encoding, &|key| {
                        self.declared_keys(key)
                    })
                },
                json!([]),
            )]),
            Some("textDocument/foldingRange") => {
                let result = parse_params::<DocumentSymbolParams>(&message)
                    .and_then(|params| self.document_source(&params.text_document.uri))
                    .map(crate::structure::folding_ranges)
                    .unwrap_or_else(|| json!([]));
                Ok(vec![response(id, result)])
            }
            Some("textDocument/selectionRange") => {
                let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
                let result = parse_params::<SelectionRangeParams>(&message)
                    .and_then(|params| {
                        let source = self.document_source(&params.text_document.uri)?;
                        let index = seseragi_source::LineIndex::new(source);
                        let positions = params
                            .positions
                            .iter()
                            .map(|position| {
                                index
                                    .try_offset_encoded(
                                        seseragi_source::EncodedPosition {
                                            line: position.line,
                                            character: position.character,
                                        },
                                        encoding,
                                    )
                                    .ok()
                            })
                            .collect::<Option<Vec<_>>>()?;
                        Some(crate::structure::selection_ranges(
                            source, &index, &positions, encoding,
                        ))
                    })
                    .unwrap_or(Value::Null);
                Ok(vec![response(id, result)])
            }
            Some("textDocument/typeDefinition") => {
                Ok(vec![self.type_definition_response(id, &message)])
            }
            Some("textDocument/implementation") => {
                Ok(vec![self.implementation_response(id, &message)])
            }
            Some("textDocument/hover") => {
                let markup = self.hover_markup;
                Ok(vec![self.position_response(
                    id,
                    &message,
                    |document, params, encoding| {
                        features::hover(document, params, encoding, markup)
                    },
                    Value::Null,
                )])
            }
            Some("textDocument/completion") => {
                let markup = self.completion_markup;
                Ok(vec![self.position_response(
                    id,
                    &message,
                    |document, params, encoding| {
                        features::completion(document, params, encoding, markup)
                    },
                    json!([]),
                )])
            }
            Some("textDocument/signatureHelp") => {
                let markup = self.signature_markup;
                Ok(vec![self.position_response(
                    id,
                    &message,
                    |document, params, encoding| {
                        features::signature_help(document, params, encoding, markup)
                    },
                    Value::Null,
                )])
            }
            Some("textDocument/definition") => Ok(vec![self.definition_response(id, &message)]),
            Some("textDocument/references") => Ok(vec![self.references_response(id, &message)]),
            Some("textDocument/prepareRename") => {
                Ok(vec![self.prepare_rename_response(id, &message)])
            }
            Some("textDocument/rename") => Ok(vec![self.rename_response(id, &message)]),
            Some("workspace/symbol") => Ok(vec![self.workspace_symbol_response(id, &message)]),
            Some("textDocument/documentSymbol") => {
                let result = parse_params::<DocumentSymbolParams>(&message)
                    .and_then(|params| {
                        self.documents
                            .get(&params.text_document.uri)
                            .map(|document| {
                                let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
                                if self.hierarchical_symbols {
                                    return features::document_outline(document, encoding);
                                }
                                features::document_symbols(
                                    document,
                                    &params.text_document.uri,
                                    encoding,
                                )
                            })
                    })
                    .unwrap_or_else(|| json!([]));
                Ok(vec![response(id, result)])
            }
            Some("textDocument/codeAction") => {
                let result = parse_params::<CodeActionParams>(&message)
                    .and_then(|params| {
                        self.documents
                            .get(&params.text_document.uri)
                            .map(|document| {
                                features::code_actions(
                                    document,
                                    &params,
                                    self.encoding.unwrap_or(PositionEncoding::Utf16),
                                )
                            })
                    })
                    .unwrap_or_else(|| json!([]));
                Ok(vec![response(id, result)])
            }
            Some("workspace/executeCommand") => {
                Ok(vec![self.execute_command_response(id, &message)])
            }
            Some("textDocument/rangeFormatting") => {
                let result = parse_params::<crate::model::DocumentRangeFormattingParams>(&message)
                    .and_then(|params| {
                        self.documents
                            .get(&params.text_document.uri)
                            .map(|document| {
                                features::range_formatting(
                                    document,
                                    params.range,
                                    self.encoding.unwrap_or(PositionEncoding::Utf16),
                                )
                            })
                    })
                    .unwrap_or_else(|| json!([]));
                Ok(vec![response(id, result)])
            }
            Some("textDocument/formatting") => {
                let result = parse_params::<DocumentFormattingParams>(&message)
                    .and_then(|params| self.documents.get(&params.text_document.uri))
                    .map(|document| {
                        features::document_formatting(
                            document,
                            self.encoding.unwrap_or(PositionEncoding::Utf16),
                        )
                    })
                    .unwrap_or_else(|| json!([]));
                Ok(vec![response(id, result)])
            }
            Some("textDocument/semanticTokens/full") => {
                let result = parse_params::<SemanticTokensParams>(&message)
                    .and_then(|params| self.documents.get(&params.text_document.uri))
                    .map(|document| {
                        features::semantic_tokens(
                            document,
                            self.encoding.unwrap_or(PositionEncoding::Utf16),
                        )
                    })
                    .unwrap_or_else(|| json!({"data": []}));
                Ok(vec![response(id, result)])
            }
            Some(_) if id.is_some() => Ok(vec![json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": -32601, "message": "Method not found"}
            })]),
            _ => Ok(Vec::new()),
        }
    }

    fn reanalyze_document(&mut self, uri: &str) -> Result<Vec<Value>, ServerError> {
        self.refresh_open_document(uri);
        self.rebuild_documents()
    }

    fn refresh_open_document(&mut self, uri: &str) {
        let path = self
            .open_documents
            .get(uri)
            .and_then(|document| document.path.clone());
        // Every project that reads the file has to see its new text.
        let mut keys = self
            .projects
            .iter()
            .filter(|(key, snapshot)| {
                snapshot.documents.contains_key(uri)
                    || path
                        .as_deref()
                        .is_some_and(|path| key.is_package() && snapshot.reads_package_of(path))
            })
            .map(|(key, _)| key.clone())
            .collect::<BTreeSet<_>>();
        let own = path
            .as_deref()
            .and_then(|path| project_key_for(path, &self.workspace_folders));
        // A file outside every package is answered by a project that imports
        // it, when there is one.
        keys.extend(own.filter(|own| own.is_package() || keys.is_empty()));
        if keys.is_empty() {
            self.refresh_scratch_document(uri);
            return;
        }
        self.scratch_documents.remove(uri);
        for key in keys {
            self.refresh_project(key, uri);
        }
    }

    fn refresh_project(&mut self, key: ProjectKey, preferred_uri: &str) {
        let (mut cache, mut packages) = self
            .projects
            .get_mut(&key)
            .map(|snapshot| {
                (
                    std::mem::take(&mut snapshot.cache),
                    std::mem::take(&mut snapshot.packages),
                )
            })
            .unwrap_or_default();
        match workspace::analyze(&key, &self.open_documents, &mut cache, &mut packages) {
            Ok(documents) => {
                self.projects.insert(
                    key,
                    ProjectSnapshot {
                        documents,
                        packages,
                        cache,
                    },
                );
            }
            Err(_) => {
                let fallback_uri = self
                    .open_documents
                    .contains_key(preferred_uri)
                    .then(|| preferred_uri.to_owned())
                    .or_else(|| self.open_uri_for_project(&key));
                match fallback_uri {
                    Some(uri) => {
                        // The files that did not change keep their answers.
                        let mut documents = self
                            .projects
                            .remove(&key)
                            .map(|snapshot| snapshot.documents)
                            .unwrap_or_default();
                        documents.retain(|uri, document| match self.open_documents.get(uri) {
                            Some(open) => document.version == Some(open.version),
                            None => {
                                document.version.is_none()
                                    && workspace::file_path(uri).is_some_and(|path| path.is_file())
                            }
                        });
                        if let Some(document) = self.open_documents.get(&uri) {
                            documents.insert(
                                uri.clone(),
                                DocumentState::analyze(
                                    &uri,
                                    document.version,
                                    document.source.clone(),
                                ),
                            );
                        }
                        self.projects.insert(
                            key,
                            ProjectSnapshot {
                                documents,
                                packages,
                                cache,
                            },
                        );
                    }
                    None => {
                        self.projects.remove(&key);
                    }
                }
            }
        }
    }

    fn refresh_scratch_document(&mut self, uri: &str) {
        let Some(document) = self.open_documents.get(uri) else {
            self.scratch_documents.remove(uri);
            return;
        };
        self.scratch_documents.insert(
            uri.to_owned(),
            DocumentState::analyze(uri, document.version, document.source.clone()),
        );
    }

    fn open_uri_for_project(&self, key: &ProjectKey) -> Option<String> {
        self.open_documents.iter().find_map(|(uri, document)| {
            document
                .path
                .as_deref()
                .filter(|path| key.contains_path(path))
                .map(|_| uri.clone())
        })
    }

    fn close_document(&mut self, uri: &str) -> Result<Vec<Value>, ServerError> {
        let closed = self.open_documents.remove(uri);
        self.scratch_documents.remove(uri);
        let closed_path = closed
            .as_ref()
            .and_then(|document| document.path.as_deref());
        let keys = self
            .projects
            .iter()
            .filter_map(|(key, snapshot)| {
                (snapshot.documents.contains_key(uri)
                    || closed_path.is_some_and(|path| {
                        key.contains_path(path) || snapshot.reads_package_of(path)
                    }))
                .then(|| key.clone())
            })
            .collect::<Vec<_>>();
        for key in keys {
            if key.entry().is_some_and(|entry| closed_path == Some(entry)) {
                self.projects.remove(&key);
                continue;
            }
            if let Some(fallback_uri) = self.open_uri_for_project(&key) {
                self.refresh_project(key, &fallback_uri);
            } else {
                self.projects.remove(&key);
            }
        }
        let unrepresented = self
            .open_documents
            .keys()
            .filter(|uri| {
                !self
                    .projects
                    .values()
                    .any(|snapshot| snapshot.documents.contains_key(*uri))
            })
            .cloned()
            .collect::<Vec<_>>();
        for uri in unrepresented {
            self.refresh_open_document(&uri);
        }
        self.rebuild_documents()
    }

    fn reanalyze_watched_files(
        &mut self,
        params: DidChangeWatchedFilesParams,
    ) -> Result<Vec<Value>, ServerError> {
        let changed_paths = params
            .changes
            .into_iter()
            .filter_map(|event| {
                let _ = event.change_type;
                file_path(&event.uri)
            })
            .collect::<Vec<_>>();
        if changed_paths.is_empty() {
            return Ok(Vec::new());
        }
        // A manifest can add a package to a project that did not read it, so
        // every package is loaded again.
        let manifest_changed = changed_paths
            .iter()
            .any(|path| path.file_name().is_some_and(|name| name == "seseragi.toml"));
        let affected = self
            .projects
            .iter()
            .filter(|(key, snapshot)| {
                (manifest_changed && key.is_package())
                    || changed_paths
                        .iter()
                        .any(|path| key.contains_path(path) || snapshot.reads_package_of(path))
            })
            .map(|(key, _)| key.clone())
            .collect::<Vec<_>>();
        for key in affected {
            if manifest_changed {
                self.projects.remove(&key);
                continue;
            }
            if let Some(uri) = self.open_uri_for_project(&key) {
                self.refresh_project(key, &uri);
            }
        }
        let unrepresented = self
            .open_documents
            .iter()
            .filter_map(|(uri, document)| {
                let path = document.path.as_deref()?;
                (manifest_changed
                    || changed_paths
                        .iter()
                        .any(|changed| path.starts_with(changed.parent().unwrap_or(changed))))
                .then(|| uri.clone())
            })
            .filter(|uri| {
                !self
                    .projects
                    .values()
                    .any(|snapshot| snapshot.documents.contains_key(uri))
            })
            .collect::<Vec<_>>();
        for uri in unrepresented {
            self.refresh_open_document(&uri);
        }
        self.rebuild_documents()
    }

    fn change_workspace_folders(
        &mut self,
        params: DidChangeWorkspaceFoldersParams,
    ) -> Result<Vec<Value>, ServerError> {
        let removed = params
            .event
            .removed
            .into_iter()
            .filter_map(|folder| file_path(&folder.uri))
            .collect::<BTreeSet<_>>();
        self.workspace_folders
            .retain(|folder| !removed.contains(folder));
        self.workspace_folders.extend(
            params
                .event
                .added
                .into_iter()
                .filter_map(|folder| file_path(&folder.uri)),
        );
        self.workspace_folders.sort();
        self.workspace_folders.dedup();
        self.projects.clear();
        self.scratch_documents.clear();
        let open = self.open_documents.keys().cloned().collect::<Vec<_>>();
        for uri in open {
            self.refresh_open_document(&uri);
        }
        self.rebuild_documents()
    }

    fn rebuild_documents(&mut self) -> Result<Vec<Value>, ServerError> {
        let previous = std::mem::take(&mut self.documents);
        let mut chosen = self
            .scratch_documents
            .iter()
            .map(|(uri, document)| (uri, ((document.version.is_some(), 0), document)))
            .collect::<BTreeMap<_, _>>();
        for (key, snapshot) in &self.projects {
            for (uri, document) in &snapshot.documents {
                // The package that a file belongs to answers for it, not one
                // that depends on it: only the former shows its lint warnings.
                let depth = workspace::file_path(uri)
                    .filter(|path| key.contains_path(path))
                    .map_or(0, |_| key.root().components().count());
                let rank = (document.version.is_some(), depth);
                if chosen.get(uri).is_none_or(|(other, _)| *other <= rank) {
                    chosen.insert(uri, (rank, document));
                }
            }
        }
        let documents = chosen
            .into_iter()
            .map(|(uri, (_, document))| (uri.clone(), document.clone()))
            .collect::<BTreeMap<_, _>>();
        let uris = previous
            .keys()
            .chain(documents.keys())
            .cloned()
            .collect::<BTreeSet<_>>();
        self.documents = documents;
        let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
        let mut messages = Vec::new();
        for uri in uris {
            let Some(document) = self.documents.get(&uri) else {
                self.linked_diagnostics.remove(&uri);
                messages.push(clear_diagnostics(&uri));
                continue;
            };
            // A client keeps the diagnostics of a document until new ones come.
            let last = self.linked_diagnostics.remove(&uri);
            if last.is_none()
                && previous
                    .get(&uri)
                    .is_some_and(|previous| document.publishes_the_same(previous))
            {
                continue;
            }
            let linked = Cell::new(false);
            let message = publish_with_sources(&uri, document, encoding, |source| {
                linked.set(linked.get() || document.analysis.diagnostics.source != source);
                self.documents.iter().find_map(|(uri, document)| {
                    (document.analysis.diagnostics.source == source).then_some(
                        diagnostics::RelatedSource {
                            uri,
                            lines: document.lines(),
                        },
                    )
                })
            })?;
            let changed = last.as_ref() != Some(&message);
            if linked.get() {
                self.linked_diagnostics.insert(uri, message.clone());
            }
            if changed {
                messages.push(message);
            }
        }
        Ok(messages)
    }

    fn definition_response(&self, id: Option<Value>, message: &Value) -> Value {
        let result = parse_params::<TextDocumentPositionParams>(message)
            .and_then(|params| {
                let document = self.documents.get(&params.text_document.uri)?;
                let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
                let key = features::definition_key(document, &params, encoding, &|key| {
                    self.declared_keys(key)
                })?;
                self.definition_location(&key)
                    .and_then(|(uri, document, start, end)| {
                        features::range_json(document.lines(), start, end, encoding)
                            .map(|range| json!({"uri": uri, "range": range}))
                    })
                    .or_else(|| Some(features::definition(document, &params, encoding)))
            })
            .unwrap_or(Value::Null);
        response(id, result)
    }

    fn definition_location(
        &self,
        key: &features::SymbolKey,
    ) -> Option<(&str, &DocumentState, usize, usize)> {
        self.documents.iter().find_map(|(uri, document)| {
            let prefix = format!("{}::", document.analysis.module);
            document
                .analysis
                .symbols
                .iter()
                .find(|symbol| {
                    symbol.identity == key.identity
                        && symbol.namespace == key.namespace
                        && symbol.identity.starts_with(&prefix)
                        && symbol.definition.end > symbol.definition.start
                })
                .map(|symbol| {
                    (
                        uri.as_str(),
                        document,
                        symbol.definition.start,
                        symbol.definition.end,
                    )
                })
        })
    }

    /// The keys that the declaration of `key` names. A newtype writes one name
    /// for both its type and its constructor, so a rename has to change both.
    /// The constructor of a `type` has a name of its own.
    fn declared_keys(&self, key: &features::SymbolKey) -> Vec<features::SymbolKey> {
        let mut keys = vec![key.clone()];
        if let Some((_, document, start, end)) = self.definition_location(key) {
            keys.extend(
                document
                    .analysis
                    .symbols
                    .iter()
                    .filter(|symbol| {
                        symbol.identity == key.identity
                            && symbol.namespace != key.namespace
                            && symbol.definition.start == start
                            && symbol.definition.end == end
                    })
                    .map(features::symbol_key),
            );
        }
        keys
    }

    /// The latest text of a document, analysed or not. Folding and selection
    /// ranges use it so they keep working while the source is unfinished.
    fn document_source(&self, uri: &str) -> Option<&str> {
        self.documents
            .get(uri)
            .map(|document| document.source.as_str())
            .or_else(|| {
                self.open_documents
                    .get(uri)
                    .map(|document| document.source.as_str())
            })
    }

    fn type_definition_response(&self, id: Option<Value>, message: &Value) -> Value {
        let result = parse_params::<TextDocumentPositionParams>(message)
            .and_then(|params| {
                let document = self.documents.get(&params.text_document.uri)?;
                let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
                let types = features::nominal_types_at(document, &params, encoding);
                let locations = types
                    .iter()
                    .filter_map(|nominal| {
                        let (uri, defining, start, end) = match &nominal.canonical {
                            Some(identity) => self.definition_location(&features::SymbolKey {
                                identity: identity.clone(),
                                namespace: "type".to_owned(),
                            })?,
                            None => {
                                let span =
                                    features::local_type_definition(document, &nominal.name)?;
                                (
                                    params.text_document.uri.as_str(),
                                    document,
                                    span.start,
                                    span.end,
                                )
                            }
                        };
                        let range = features::range_json(defining.lines(), start, end, encoding)?;
                        Some(json!({"uri": uri, "range": range}))
                    })
                    .collect::<Vec<_>>();
                (!locations.is_empty()).then_some(Value::Array(locations))
            })
            .unwrap_or(Value::Null);
        response(id, result)
    }

    /// From a trait, lists its instances. From a trait method, lists the
    /// instance methods; at a call whose argument type is known, only the
    /// instance for that type.
    fn implementation_response(&self, id: Option<Value>, message: &Value) -> Value {
        let result = parse_params::<TextDocumentPositionParams>(message)
            .and_then(|params| {
                let document = self.documents.get(&params.text_document.uri)?;
                let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
                let (trait_key, method, argument) =
                    match features::implementation_target(document, &params, encoding, &|key| {
                        self.declared_keys(key)
                    })? {
                        features::ImplementationTarget::Trait(key) => (key, None, None),
                        features::ImplementationTarget::Method {
                            method,
                            name,
                            argument,
                        } => {
                            let (_, defining, start, _) = self.definition_location(&method)?;
                            let trait_key = features::trait_declaring(defining, start)?;
                            // Narrow by the argument only when the method's
                            // first parameter is typed by one trait parameter.
                            let argument =
                                features::dispatch_parameter(defining, start, &name).zip(argument);
                            (trait_key, Some(name), argument)
                        }
                    };
                let mut found = Vec::new();
                for (uri, document) in &self.documents {
                    for (span, matches) in features::implementations_in(
                        document,
                        &trait_key,
                        method.as_deref(),
                        argument
                            .as_ref()
                            .map(|(position, name)| (*position, name.as_str())),
                    ) {
                        found.push((uri, document, span, matches));
                    }
                }
                // At a call whose argument type picks an instance, show only it.
                if found.iter().any(|(.., matches)| *matches) {
                    found.retain(|(.., matches)| *matches);
                }
                Some(Value::Array(
                    found
                        .into_iter()
                        .filter_map(|(uri, document, span, _)| {
                            let range = features::range_json(
                                document.lines(),
                                span.start,
                                span.end,
                                encoding,
                            )?;
                            Some(json!({"uri": uri, "range": range}))
                        })
                        .collect(),
                ))
            })
            .unwrap_or_else(|| json!([]));
        response(id, result)
    }

    fn references_response(&self, id: Option<Value>, message: &Value) -> Value {
        let result = parse_params::<ReferencesParams>(message)
            .and_then(|params| {
                let document = self.documents.get(&params.text_document.uri)?;
                let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
                let key = features::definition_key(
                    document,
                    &TextDocumentPositionParams {
                        text_document: params.text_document,
                        position: params.position,
                    },
                    encoding,
                    &|key| self.declared_keys(key),
                )?;
                Some(self.reference_locations(&key, params.context.include_declaration, encoding))
            })
            .unwrap_or_else(|| json!([]));
        response(id, result)
    }

    fn reference_locations(
        &self,
        symbol_key: &features::SymbolKey,
        include_declaration: bool,
        encoding: PositionEncoding,
    ) -> Value {
        let keys = self.declared_keys(symbol_key);
        let mut locations = Vec::new();
        let mut seen = BTreeSet::new();
        for (uri, document) in &self.documents {
            let local_identity_prefix = format!("{}::", document.analysis.module);
            for occurrence in &document.analysis.symbol_occurrences {
                let Some(symbol) = document.analysis.symbols.get(occurrence.symbol as usize) else {
                    continue;
                };
                if !keys.contains(&features::symbol_key(symbol)) {
                    continue;
                }
                let is_declaration = symbol.identity.starts_with(&local_identity_prefix)
                    && symbol.definition.start == occurrence.range.start
                    && symbol.definition.end == occurrence.range.end;
                if !include_declaration && is_declaration {
                    continue;
                }
                let range = features::precise_symbol_range(document, occurrence.range, symbol);
                let key = (uri, range.start, range.end);
                if !seen.insert(key) {
                    continue;
                }
                let Some(range) =
                    features::range_json(document.lines(), range.start, range.end, encoding)
                else {
                    continue;
                };
                locations.push(json!({"uri": uri, "range": range}));
            }
            for occurrence in features::imported_name_ranges(document, &keys) {
                let key = (uri, occurrence.start, occurrence.end);
                if !seen.insert(key) {
                    continue;
                }
                let Some(range) = features::range_json(
                    document.lines(),
                    occurrence.start,
                    occurrence.end,
                    encoding,
                ) else {
                    continue;
                };
                locations.push(json!({"uri": uri, "range": range}));
            }
        }
        Value::Array(locations)
    }

    fn prepare_rename_response(&self, id: Option<Value>, message: &Value) -> Value {
        let result = parse_params::<TextDocumentPositionParams>(message)
            .and_then(|params| {
                let document = self.documents.get(&params.text_document.uri)?;
                let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
                let (symbol, range) =
                    features::rename_target(document, &params, encoding, &|key| {
                        self.declared_keys(key)
                    })?;
                if symbol.kind == "operator-implementation" {
                    return None;
                }
                self.definition_location(&features::symbol_key(symbol))?;
                let placeholder = document.source.get(range.start..range.end)?;
                features::range_json(document.lines(), range.start, range.end, encoding)
                    .map(|range| json!({"range": range, "placeholder": placeholder}))
            })
            .unwrap_or(Value::Null);
        response(id, result)
    }

    fn execute_command_response(&self, id: Option<Value>, message: &Value) -> Value {
        let Some(params) = parse_params::<ExecuteCommandParams>(message) else {
            return error_response(id, -32602, "invalid command parameters".to_owned());
        };
        if params.command != features::EXPLAIN_DIAGNOSTIC {
            return error_response(id, -32602, format!("unknown command {}", params.command));
        }
        let Some(argument) = params
            .arguments
            .into_iter()
            .next()
            .and_then(|value| serde_json::from_value::<ExplainDiagnosticArgument>(value).ok())
        else {
            return error_response(
                id,
                -32602,
                "expected the uri and the diagnostic id to explain".to_owned(),
            );
        };
        let Some(document) = self.documents.get(&argument.uri) else {
            return error_response(id, -32602, format!("{} is not open", argument.uri));
        };
        // The same id can be another diagnostic after an edit.
        if argument.version.is_some() && argument.version != document.version {
            return error_response(
                id,
                -32801,
                "the document changed after the diagnostic was reported".to_owned(),
            );
        }
        let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
        match features::explain_diagnostic(document, &argument, encoding) {
            Ok(explanation) => response(id, explanation),
            Err(reason) => error_response(id, -32803, reason),
        }
    }

    fn rename_response(&self, id: Option<Value>, message: &Value) -> Value {
        let Some(params) = parse_params::<RenameParams>(message) else {
            return response(id, Value::Null);
        };
        let Some(document) = self.documents.get(&params.text_document.uri) else {
            return response(id, Value::Null);
        };
        let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
        let position_params = TextDocumentPositionParams {
            text_document: params.text_document,
            position: params.position,
        };
        let Some((symbol, _)) =
            features::rename_target(document, &position_params, encoding, &|key| {
                self.declared_keys(key)
            })
        else {
            return response(id, Value::Null);
        };
        let symbol_key = features::symbol_key(symbol);
        if symbol.kind == "operator-implementation" {
            return response(id, Value::Null);
        }
        if self.definition_location(&symbol_key).is_none() {
            return response(id, Value::Null);
        }
        if !features::valid_rename_name(symbol, &params.new_name) {
            return error_response(
                id,
                -32602,
                format!(
                    "{} is not a valid {} name",
                    params.new_name, symbol.namespace
                ),
            );
        }
        let keys = self.declared_keys(&symbol_key);
        for candidate in self.documents.values() {
            if let Some(conflict) = keys.iter().find_map(|key| {
                candidate
                    .analysis
                    .rename_conflict(&key.identity, &key.namespace, &params.new_name)
            }) {
                return error_response(
                    id,
                    -32803,
                    format!(
                        "renaming {} to {} conflicts with {} in {}",
                        symbol.name, params.new_name, conflict.name, conflict.module
                    ),
                );
            }
        }
        let mut document_changes = Vec::new();
        for (uri, candidate) in &self.documents {
            let imported = features::imported_rename_edits(candidate, &keys, &params.new_name);
            let mut edits = candidate
                .analysis
                .symbol_occurrences
                .iter()
                .filter_map(|occurrence| {
                    let occurrence_symbol =
                        candidate.analysis.symbols.get(occurrence.symbol as usize)?;
                    keys.contains(&features::symbol_key(occurrence_symbol))
                        .then(|| {
                            features::precise_symbol_range(
                                candidate,
                                occurrence.range,
                                occurrence_symbol,
                            )
                        })
                })
                .filter(|span| !imported.preserved_spans.contains(span))
                .map(|span| features::rename_edit(candidate, span, &symbol.name, &params.new_name))
                .chain(imported.edits)
                .collect::<Vec<_>>();
            edits.sort_by(|left, right| {
                (left.0.start, left.0.end, &left.1).cmp(&(right.0.start, right.0.end, &right.1))
            });
            edits.dedup();
            let edits = edits
                .into_iter()
                .filter_map(|(span, text)| {
                    features::range_json(candidate.lines(), span.start, span.end, encoding)
                        .map(|range| json!({"range": range, "newText": text}))
                })
                .collect::<Vec<_>>();
            if edits.is_empty() {
                continue;
            }
            document_changes.push(json!({
                "textDocument": {"uri": uri, "version": candidate.version},
                "edits": edits
            }));
        }
        response(id, json!({"documentChanges": document_changes}))
    }

    fn workspace_symbol_response(&self, id: Option<Value>, message: &Value) -> Value {
        let Some(params) = parse_params::<WorkspaceSymbolParams>(message) else {
            return response(id, json!([]));
        };
        let query = seseragi_syntax::unicode::lowercase(&params.query);
        let encoding = self.encoding.unwrap_or(PositionEncoding::Utf16);
        let mut symbols = self
            .documents
            .iter()
            .flat_map(|(uri, document)| {
                document
                    .analysis
                    .workspace_symbols()
                    .into_iter()
                    .filter(|symbol| {
                        seseragi_syntax::unicode::lowercase(&symbol.name).contains(&query)
                    })
                    .filter_map(move |symbol| {
                        let range = features::range_json(
                            document.lines(),
                            symbol.definition.start,
                            symbol.definition.end,
                            encoding,
                        )?;
                        Some((
                            seseragi_syntax::unicode::lowercase(&symbol.name),
                            symbol.module.clone(),
                            symbol.namespace.clone(),
                            symbol.identity.clone(),
                            uri.clone(),
                            symbol.definition.start,
                            json!({
                                "name": symbol.name,
                                "kind": features::workspace_symbol_kind(symbol),
                                "location": {"uri": uri, "range": range},
                                "containerName": symbol.module,
                                "data": {
                                    "identity": symbol.identity,
                                    "namespace": symbol.namespace
                                }
                            }),
                        ))
                    })
            })
            .collect::<Vec<_>>();
        symbols.sort_by(|left, right| {
            left.0
                .cmp(&right.0)
                .then_with(|| left.1.cmp(&right.1))
                .then_with(|| left.2.cmp(&right.2))
                .then_with(|| left.3.cmp(&right.3))
                .then_with(|| left.4.cmp(&right.4))
                .then_with(|| left.5.cmp(&right.5))
        });
        response(
            id,
            Value::Array(symbols.into_iter().map(|entry| entry.6).collect()),
        )
    }

    fn position_response<F>(
        &self,
        id: Option<Value>,
        message: &Value,
        feature: F,
        fallback: Value,
    ) -> Value
    where
        F: FnOnce(&DocumentState, &TextDocumentPositionParams, PositionEncoding) -> Value,
    {
        let result = parse_params::<TextDocumentPositionParams>(message)
            .and_then(|params| {
                self.documents
                    .get(&params.text_document.uri)
                    .map(|document| {
                        feature(
                            document,
                            &params,
                            self.encoding.unwrap_or(PositionEncoding::Utf16),
                        )
                    })
            })
            .unwrap_or(fallback);
        response(id, result)
    }
}

#[cfg(test)]
fn publish(
    uri: &str,
    document: &DocumentState,
    encoding: PositionEncoding,
) -> Result<Value, LineIndexError> {
    publish_with_sources(uri, document, encoding, |_| None)
}

fn publish_with_sources<'a>(
    uri: &str,
    document: &DocumentState,
    encoding: PositionEncoding,
    related_source: impl Fn(&str) -> Option<diagnostics::RelatedSource<'a>>,
) -> Result<Value, LineIndexError> {
    let artifact = if document.lint_enabled {
        document.analysis.authoring_diagnostics()
    } else {
        document.analysis.diagnostics.clone()
    };
    let mut diagnostics =
        diagnostics::convert_with_sources(&artifact, document.lines(), encoding, related_source)?;
    for diagnostic in &document.target_diagnostics {
        diagnostics.push(diagnostics::convert_target(
            diagnostic,
            document.lines(),
            encoding,
        )?);
    }
    let mut params = json!({"uri": uri, "diagnostics": diagnostics});
    if let Some(version) = document.version {
        params["version"] = json!(version);
    }
    Ok(json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": params
    }))
}

fn clear_diagnostics(uri: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "textDocument/publishDiagnostics",
        "params": {"uri": uri, "diagnostics": []}
    })
}

fn response(id: Option<Value>, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id.unwrap_or(Value::Null), "result": result})
}

fn error_response(id: Option<Value>, code: i64, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id.unwrap_or(Value::Null),
        "error": {"code": code, "message": message}
    })
}

fn parse_params<T: for<'de> Deserialize<'de>>(message: &Value) -> Option<T> {
    serde_json::from_value(message.get("params")?.clone()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol;
    use std::fs;
    use std::io::Cursor;
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};
    use url::Url;

    fn framed(messages: &[Value]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for message in messages {
            protocol::write_message(&mut bytes, message).unwrap();
        }
        bytes
    }

    #[test]
    fn open_document_publishes_shared_driver_diagnostics() {
        let input = framed(&[
            json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"capabilities": {"general": {"positionEncodings": ["utf-8"]}}}
            }),
            json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": {"textDocument": {
                    "uri": "file:///app.ssrg", "languageId": "seseragi", "version": 7,
                    "text": "pub let broken: Int =\n"
                }}
            }),
            json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
        ]);
        let mut output = Vec::new();
        run(Cursor::new(input), &mut output).unwrap();

        let mut reader = Cursor::new(output);
        let initialize = protocol::read_message(&mut reader).unwrap().unwrap();
        let published = protocol::read_message(&mut reader).unwrap().unwrap();
        let shutdown = protocol::read_message(&mut reader).unwrap().unwrap();
        assert_eq!(
            initialize["result"]["capabilities"]["positionEncoding"],
            "utf-8"
        );
        assert_eq!(published["method"], "textDocument/publishDiagnostics");
        assert_eq!(published["params"]["uri"], "file:///app.ssrg");
        assert_eq!(published["params"]["version"], 7);
        assert!(!published["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty());
        assert_eq!(shutdown["id"], 2);
    }

    #[test]
    fn publishes_resolver_and_type_diagnostics_from_the_driver() {
        let unresolved = publish(
            "file:///unresolved.ssrg",
            &DocumentState::analyze(
                "file:///unresolved.ssrg",
                1,
                "pub fn useMissing value: Int -> Int = missing\n".to_owned(),
            ),
            PositionEncoding::Utf16,
        )
        .unwrap();
        let mismatch = publish(
            "file:///mismatch.ssrg",
            &DocumentState::analyze(
                "file:///mismatch.ssrg",
                1,
                "pub fn bad value: Int -> String = value\n".to_owned(),
            ),
            PositionEncoding::Utf16,
        )
        .unwrap();
        let structured = publish(
            "file:///structured-mismatch.ssrg",
            &DocumentState::analyze(
                "file:///structured-mismatch.ssrg",
                1,
                "pub fn bad value: (String -> Int) -> (Int -> String) = value\n".to_owned(),
            ),
            PositionEncoding::Utf16,
        )
        .unwrap();

        assert_eq!(unresolved["params"]["diagnostics"][0]["code"], "SES-N0001");
        assert_eq!(mismatch["params"]["diagnostics"][0]["code"], "SES-T0101");
        assert_eq!(
            unresolved["params"]["diagnostics"][0]["message"],
            "Name could not be resolved"
        );
        assert_ne!(
            unresolved["params"]["diagnostics"][0]["message"],
            unresolved["params"]["diagnostics"][0]["data"]["messageKey"]
        );
        assert!(unresolved["params"]["diagnostics"][0]["relatedInformation"]
            .as_array()
            .is_some_and(|items| !items.is_empty()));
        assert_eq!(
            mismatch["params"]["diagnostics"][0]["data"]["expectedType"],
            "String"
        );
        assert_eq!(
            mismatch["params"]["diagnostics"][0]["data"]["actualType"],
            "Int"
        );
        assert_eq!(
            structured["params"]["diagnostics"][0]["data"]["typeDifference"]["entries"][0]
                ["message"],
            "parameter 1: expected Int, actual String"
        );
        assert_eq!(
            structured["params"]["diagnostics"][0]["data"]["typeDifference"]["entries"][1]
                ["message"],
            "return type: expected String, actual Int"
        );
    }

    #[test]
    fn publishes_shared_standard_html_prop_diagnostics() {
        let source = r#"import * as html from "std/web/html"

pub fn view -> html.Html<Never> =
  html.div { clas: "hero", children: "Typo" }
"#;
        let published = publish(
            "file:///html-props.ssrg",
            &DocumentState::analyze("file:///html-props.ssrg", 1, source.to_owned()),
            PositionEncoding::Utf16,
        )
        .unwrap();
        let diagnostics = published["params"]["diagnostics"].as_array().unwrap();

        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0]["code"], "SES-L0101");
        assert_eq!(
            diagnostics[0]["data"]["messageKey"],
            "web.html.unknown-prop"
        );
        assert_eq!(
            diagnostics[0]["data"]["fixes"][0]["edits"][0]["replacement"],
            "class"
        );
    }

    #[test]
    fn publishes_and_clears_shared_lint_diagnostics_after_edits() {
        let uri = "file:///lint.ssrg";
        let unused = "pub fn value -> Int = {\n  let unused = 1\n  let used = 2\n  used\n}\n";
        let used = "pub fn value -> Int = {\n  let used = 1\n  used\n}\n";
        let mut state = State::default();
        state
            .handle(json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"capabilities": {"general": {"positionEncodings": ["utf-8"]}}}
            }))
            .unwrap();
        let opened = state
            .handle(json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": {"textDocument": {
                    "uri": uri, "languageId": "seseragi", "version": 1, "text": unused
                }}
            }))
            .unwrap();
        let diagnostic = &opened[0]["params"]["diagnostics"][0];
        let artifact = state.documents[uri].analysis.authoring_diagnostics();
        assert_eq!(artifact.diagnostics.len(), 1);
        assert_eq!(diagnostic["code"], artifact.diagnostics[0].code);
        assert_eq!(diagnostic["severity"], 2);
        assert_eq!(
            diagnostic["data"]["messageKey"],
            artifact.diagnostics[0].message_key
        );
        assert_eq!(
            diagnostic["range"]["start"],
            json!({"line": 1, "character": 6})
        );
        assert_eq!(
            diagnostic["range"]["end"],
            json!({"line": 1, "character": 12})
        );

        let changed = state
            .handle(json!({
                "jsonrpc": "2.0", "method": "textDocument/didChange",
                "params": {
                    "textDocument": {"uri": uri, "version": 2},
                    "contentChanges": [{"text": used}]
                }
            }))
            .unwrap();
        assert_eq!(changed[0]["params"]["version"], 2);
        assert_eq!(changed[0]["params"]["diagnostics"], json!([]));

        let broken = publish(
            uri,
            &DocumentState::analyze(
                uri,
                3,
                "pub fn value -> Int = {\n  let unused = missing\n  1\n}\n".to_owned(),
            ),
            PositionEncoding::Utf8,
        )
        .unwrap();
        let diagnostics = broken["params"]["diagnostics"].as_array().unwrap();
        assert!(diagnostics.iter().any(|item| item["severity"] == 1));
        assert!(diagnostics.iter().all(|item| item["code"] != "SES-L0301"));
    }

    /// The diagnostics that a client shows: the last ones of each document.
    fn shown(before: &[Value], after: Vec<Value>) -> Vec<Value> {
        before
            .iter()
            .cloned()
            .chain(after)
            .filter(|message| message["method"] == "textDocument/publishDiagnostics")
            .map(|message| (message["params"]["uri"].to_string(), message))
            .collect::<BTreeMap<_, _>>()
            .into_values()
            .collect()
    }

    #[test]
    fn selected_programs_publish_overlays_and_preserve_the_ui_and_shared_definitions() {
        for encoding in ["utf-8", "utf-16"] {
            let workspace = TempWorkspace::new();
            workspace.write(
                "seseragi.toml",
                concat!(
                    "[package]\nname = \"fixture/program-lsp\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n",
                    "[run]\nentry = \"main\"\ntarget = \"web\"\n",
                    "[web.programs.calculation]\nmodule = \"calculation\"\nexports = [\"amount\"]\n",
                    "[web.programs.other]\nmodule = \"other\"\nexports = [\"count\"]\n",
                    "[dependencies]\ndomain = { package = \"fixture/program-domain\", path = \"vendor/domain\" }\n",
                ),
            );
            let main = "import { base } from \"domain\"\npub fn main -> Int = base\n";
            let calculation = "import { base } from \"domain\"\npub fn amount -> Int = base\n";
            workspace.write("src/main.ssrg", main);
            workspace.write("src/calculation.ssrg", calculation);
            workspace.write("vendor/domain/seseragi.toml", concat!(
                "[package]\nname = \"fixture/program-domain\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n",
                "[exports]\n\".\" = \"lib\"\n",
            ));
            workspace.write("vendor/domain/src/lib.ssrg", "pub let base: Int = 42\n");
            workspace.write("src/other.ssrg", "pub fn count -> Int = 1\n");
            let main_uri = file_uri(&workspace.path().join("src/main.ssrg"));
            let calculation_uri = file_uri(&workspace.path().join("src/calculation.ssrg"));
            let shared_uri = file_uri(&workspace.path().join("vendor/domain/src/lib.ssrg"));
            let other_uri = file_uri(&workspace.path().join("src/other.ssrg"));
            let mut state = State::default();
            state
                .handle(json!({
                    "jsonrpc": "2.0", "id": 1, "method": "initialize",
                    "params": {"rootUri": file_uri(workspace.path()),
                        "capabilities": {"general": {"positionEncodings": [encoding]}}}
                }))
                .unwrap();
            let opened = state
                .handle(json!({
                    "jsonrpc": "2.0", "method": "textDocument/didOpen",
                    "params": {"textDocument": {"uri": calculation_uri,
                        "languageId": "seseragi", "version": 1, "text": calculation}}
                }))
                .unwrap();
            for uri in [&main_uri, &calculation_uri, &shared_uri, &other_uri] {
                assert!(
                    state.documents.contains_key(uri),
                    "selected graph omitted {uri}"
                );
            }
            assert!(opened.iter().any(|v| v["params"]["uri"] == calculation_uri
                && v["params"]["version"] == 1
                && v["params"]["diagnostics"] == json!([])));

            let broken = state
                .handle(json!({
                    "jsonrpc": "2.0", "method": "textDocument/didOpen",
                    "params": {"textDocument": {"uri": main_uri,
                        "languageId": "seseragi", "version": 10,
                        "text": "pub fn main -> Int = \"ui wrong\"\n"}}
                }))
                .unwrap();
            let wrong = format!("{calculation}\nfn takesInt value: Int -> Int = value\npub fn wrong -> Int = {{ let prefix = \"雫🙂\"; takesInt \"wrong\" }}\n");
            let changed = state
                .handle(json!({
                    "jsonrpc": "2.0", "method": "textDocument/didChange",
                    "params": {"textDocument": {"uri": calculation_uri, "version": 2},
                        "contentChanges": [{"text": wrong}]}
                }))
                .unwrap();
            let changed = shown(&broken, changed);
            let publication = changed
                .iter()
                .find(|v| v["params"]["uri"] == calculation_uri)
                .unwrap();
            assert_eq!(publication["params"]["version"], 2);
            let diagnostics = publication["params"]["diagnostics"].as_array().unwrap();
            assert_eq!(diagnostics.len(), 1);
            assert_eq!(diagnostics[0]["code"], "SES-T0101");
            assert_eq!(diagnostics[0]["data"]["expectedType"], "Int");
            assert_eq!(diagnostics[0]["data"]["actualType"], "String");
            let prefix = &wrong[..wrong.rfind("\"wrong\"").unwrap()];
            let line = prefix.lines().count() - 1;
            let tail = prefix.rsplit('\n').next().unwrap();
            let column = if encoding == "utf-8" {
                tail.len()
            } else {
                tail.encode_utf16().count()
            };
            assert_eq!(
                diagnostics[0]["range"],
                json!({
                    "start": {"line": line, "character": column},
                    "end": {"line": line, "character": column + 7}
                })
            );
            assert!(changed.iter().any(|v| v["params"]["uri"] == main_uri
                && v["params"]["version"] == 10
                && v["params"]["diagnostics"][0]["code"] == "SES-T0101"));
            let repaired = state
                .handle(json!({
                    "jsonrpc": "2.0", "method": "textDocument/didChange",
                    "params": {"textDocument": {"uri": calculation_uri, "version": 3},
                        "contentChanges": [{"text": calculation}]}
                }))
                .unwrap();
            let repaired = shown(&changed, repaired);
            assert!(repaired
                .iter()
                .any(|v| v["params"]["uri"] == calculation_uri
                    && v["params"]["version"] == 3
                    && v["params"]["diagnostics"] == json!([])));
            assert!(repaired.iter().any(|v| v["params"]["uri"] == main_uri
                && v["params"]["diagnostics"][0]["code"] == "SES-T0101"));
            let definition = state.handle(json!({
                "jsonrpc": "2.0", "id": 2, "method": "textDocument/definition",
                "params": {"textDocument": {"uri": calculation_uri},
                    "position": {"line": 1, "character": calculation.lines().nth(1).unwrap().rfind("base").unwrap()}}
            })).unwrap();
            assert_eq!(definition[0]["result"]["uri"], shared_uri);
            assert_eq!(
                definition[0]["result"]["range"]["start"],
                json!({"line": 0, "character": 8})
            );
        }
    }

    #[test]
    fn selected_programs_report_a_failed_link_and_recover_without_losing_other_documents() {
        let workspace = TempWorkspace::new();
        workspace.write("seseragi.toml", concat!(
            "[package]\nname = \"fixture/program-lsp-import\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n",
            "[run]\nentry = \"main\"\ntarget = \"web\"\n",
            "[web.programs.calculation]\nmodule = \"calculation\"\nexports = [\"amount\"]\n",
            "[web.programs.other]\nmodule = \"other\"\nexports = [\"count\"]\n",
        ));
        let main = "import { base } from \"./shared\"\npub fn main -> Int = base\n";
        let broken = "import { missing } from \"./missing\"\npub fn amount -> Int = missing\n";
        workspace.write("src/main.ssrg", main);
        workspace.write("src/shared.ssrg", "pub let base: Int = 42\n");
        workspace.write("src/calculation.ssrg", broken);
        workspace.write("src/other.ssrg", "pub fn count -> Int = \"wrong\"\n");
        let main_uri = file_uri(&workspace.path().join("src/main.ssrg"));
        let calculation_uri = file_uri(&workspace.path().join("src/calculation.ssrg"));
        let other_uri = file_uri(&workspace.path().join("src/other.ssrg"));
        let mut state = State::default();
        state
            .handle(json!({"jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"rootUri":file_uri(workspace.path()),"capabilities":{}}}))
            .unwrap();
        let opened = state.handle(json!({"jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":main}}})).unwrap();
        let failed = opened
            .iter()
            .find(|v| v["params"]["uri"] == calculation_uri)
            .unwrap();
        assert!(failed["params"].get("version").is_none());
        assert!(failed["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["severity"] == 1));
        assert!(opened
            .iter()
            .any(|v| v["params"]["uri"] == main_uri && v["params"]["diagnostics"] == json!([])));
        assert!(opened.iter().any(|v| v["params"]["uri"] == other_uri
            && v["params"]["diagnostics"][0]["code"] == "SES-T0101"));
        let fixed = "import { base } from \"./shared\"\npub fn amount -> Int = base\n";
        let repaired = state.handle(json!({"jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":calculation_uri,"languageId":"seseragi","version":7,"text":fixed}}})).unwrap();
        let repaired = shown(&opened, repaired);
        assert!(repaired
            .iter()
            .any(|v| v["params"]["uri"] == calculation_uri
                && v["params"]["version"] == 7
                && v["params"]["diagnostics"] == json!([])));
        assert!(repaired
            .iter()
            .any(|v| v["params"]["uri"] == main_uri && v["params"]["diagnostics"] == json!([])));
        assert!(repaired.iter().any(|v| v["params"]["uri"] == other_uri
            && v["params"]["diagnostics"][0]["code"] == "SES-T0101"));
    }

    #[test]
    fn selected_program_cycles_do_not_discard_ui_or_other_program_diagnostics() {
        let workspace = TempWorkspace::new();
        workspace.write("seseragi.toml", concat!(
            "[package]\nname = \"fixture/program-lsp-cycle\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n",
            "[run]\nentry = \"main\"\ntarget = \"web\"\n",
            "[web.programs.calculation]\nmodule = \"calculation\"\nexports = [\"amount\"]\n",
            "[web.programs.other]\nmodule = \"other\"\nexports = [\"count\"]\n",
        ));
        let main = "pub fn main -> Int = 42\n";
        workspace.write("src/main.ssrg", main);
        workspace.write(
            "src/calculation.ssrg",
            "import { value } from \"./cycle\"\npub fn amount -> Int = value\n",
        );
        workspace.write(
            "src/cycle.ssrg",
            "import { amount } from \"./calculation\"\npub let value: Int = 1\n",
        );
        workspace.write("src/other.ssrg", "pub fn count -> Int = \"wrong\"\n");
        let main_uri = file_uri(&workspace.path().join("src/main.ssrg"));
        let calculation_uri = file_uri(&workspace.path().join("src/calculation.ssrg"));
        let other_uri = file_uri(&workspace.path().join("src/other.ssrg"));
        let cycle_uri = file_uri(&workspace.path().join("src/cycle.ssrg"));
        let mut state = State::default();
        state
            .handle(json!({"jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"rootUri":file_uri(workspace.path()),"capabilities":{}}}))
            .unwrap();
        let opened = state.handle(json!({"jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":main}}})).unwrap();
        assert!(opened
            .iter()
            .any(|v| v["params"]["uri"] == main_uri && v["params"]["diagnostics"] == json!([])));
        assert!(
            opened.iter().any(|v| v["params"]["uri"] == other_uri
                && v["params"]["diagnostics"][0]["code"] == "SES-T0101"),
            "{opened:#?}"
        );
        assert!(
            opened.iter().any(|v| v["params"]["uri"] == calculation_uri
                && v["params"].get("version").is_none()
                && v["params"]["diagnostics"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|d| d["severity"] == 1)),
            "{opened:#?}"
        );
        assert!(!opened.iter().any(|v| v["params"]["uri"] == cycle_uri));
        let fixed = "pub fn amount -> Int = 42\n";
        let repaired = state.handle(json!({"jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":calculation_uri,"languageId":"seseragi","version":7,"text":fixed}}})).unwrap();
        let repaired = shown(&opened, repaired);
        assert!(repaired
            .iter()
            .any(|v| v["params"]["uri"] == calculation_uri
                && v["params"]["version"] == 7
                && v["params"]["diagnostics"] == json!([])));
        assert!(repaired
            .iter()
            .any(|v| v["params"]["uri"] == main_uri && v["params"]["diagnostics"] == json!([])));
        assert!(repaired.iter().any(|v| v["params"]["uri"] == other_uri
            && v["params"]["diagnostics"][0]["code"] == "SES-T0101"));
    }

    #[test]
    fn selected_programs_keep_other_roots_when_one_program_module_is_missing() {
        let workspace = TempWorkspace::new();
        workspace.write("seseragi.toml", concat!(
            "[package]\nname = \"fixture/program-lsp-missing\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n",
            "[run]\nentry = \"main\"\ntarget = \"web\"\n",
            "[web.programs.missing]\nmodule = \"missing\"\nexports = [\"amount\"]\n",
            "[web.programs.valid]\nmodule = \"calculation\"\nexports = [\"amount\"]\n",
        ));
        let main = "import { base } from \"./shared\"\npub fn main -> Int = base\n";
        workspace.write("src/main.ssrg", main);
        workspace.write("src/shared.ssrg", "pub let base: Int = 42\n");
        workspace.write("src/calculation.ssrg", "pub fn amount -> Int = \"wrong\"\n");
        let main_uri = file_uri(&workspace.path().join("src/main.ssrg"));
        let calculation_uri = file_uri(&workspace.path().join("src/calculation.ssrg"));
        let mut state = State::default();
        state
            .handle(json!({"jsonrpc":"2.0","id":1,"method":"initialize",
            "params":{"rootUri":file_uri(workspace.path()),"capabilities":{}}}))
            .unwrap();
        let notifications = state.handle(json!({"jsonrpc":"2.0","method":"textDocument/didOpen",
            "params":{"textDocument":{"uri":main_uri,"languageId":"seseragi","version":1,"text":main}}})).unwrap();
        assert!(notifications
            .iter()
            .any(|v| v["params"]["uri"] == main_uri && v["params"]["diagnostics"] == json!([])));
        assert!(notifications
            .iter()
            .any(|v| v["params"]["uri"] == calculation_uri
                && v["params"]["diagnostics"][0]["code"] == "SES-T0101"));
    }

    #[test]
    fn self_import_uses_nearest_package_above_workspace_folder() {
        let workspace = TempWorkspace::new();
        workspace.write("seseragi.toml", "invalid outer manifest");
        workspace.write(
            "inner/seseragi.toml",
            "[package]\nname = \"fixture/demo\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n[run]\nentry = \"sub/main\"\ntarget = \"web\"\n",
        );
        workspace.write("inner/src/shared.ssrg", "pub let base: Int = 42\n");
        let source = "import { base } from \"self/shared\"\npub fn main -> Int = base\n";
        workspace.write("inner/src/sub/main.ssrg", source);
        let package = workspace.path().join("inner");
        let sub = package.join("src/sub");
        let uri = file_uri(&sub.join("main.ssrg"));
        assert!(
            project_key_for(&package.join("src/shared.ssrg"), std::slice::from_ref(&sub)).is_none()
        );
        for params in [
            json!({"capabilities": {}, "rootUri": file_uri(&package)}),
            json!({"capabilities": {}, "rootUri": file_uri(&sub)}),
            json!({"capabilities": {}, "workspaceFolders": [
                {"uri": file_uri(workspace.path()), "name": "outer"},
                {"uri": file_uri(&sub), "name": "sub"}
            ]}),
        ] {
            let mut state = State::default();
            state
                .handle(json!({
                    "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": params
                }))
                .unwrap();
            let notifications = state
                .handle(json!({
                    "jsonrpc": "2.0", "method": "textDocument/didOpen",
                    "params": {"textDocument": {
                        "uri": uri, "languageId": "seseragi", "version": 1, "text": source
                    }}
                }))
                .unwrap();
            assert!(
                notifications
                    .iter()
                    .any(|n| n["params"]["uri"] == uri && n["params"]["diagnostics"] == json!([])),
                "{params}: {notifications:?}"
            );
        }
    }

    #[test]
    fn package_lint_excludes_dependency_warnings() {
        let workspace = TempWorkspace::new();
        workspace.write(
            "seseragi.toml",
            "[package]\nname = \"fixture/lint-root\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n\n[run]\nentry = \"main\"\ntarget = \"process\"\n\n[dependencies]\ndomain = { package = \"fixture/lint-domain\", path = \"vendor/domain\" }\n",
        );
        workspace.write(
            "src/main.ssrg",
            "import { answer } from \"domain\"\n\npub fn main -> Int = {\n  let unusedRoot = 1\n  answer\n}\n",
        );
        workspace.write(
            "vendor/domain/seseragi.toml",
            "[package]\nname = \"fixture/lint-domain\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n\n[exports]\n\".\" = \"lib\"\n",
        );
        workspace.write(
            "vendor/domain/src/lib.ssrg",
            "pub let answer: Int = {\n  let unusedDependency = 1\n  42\n}\n",
        );
        let main_uri = file_uri(&workspace.path().join("src/main.ssrg"));
        let dependency_uri = file_uri(&workspace.path().join("vendor/domain/src/lib.ssrg"));
        let mut state = State::default();
        state
            .handle(json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"capabilities": {}, "workspaceFolders": [{
                    "uri": file_uri(workspace.path()), "name": "fixture"
                }]}
            }))
            .unwrap();
        let key =
            project_key_for(&file_path(&main_uri).unwrap(), &state.workspace_folders).unwrap();
        let analyzed = workspace::analyze(
            &key,
            &state.open_documents,
            &mut Default::default(),
            &mut Default::default(),
        );
        assert!(analyzed.is_ok(), "{:?}", analyzed.err());
        let notifications = state
            .handle(json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": {"textDocument": {
                    "uri": main_uri, "languageId": "seseragi", "version": 1,
                    "text": fs::read_to_string(workspace.path().join("src/main.ssrg")).unwrap()
                }}
            }))
            .unwrap();
        let diagnostics_for = |uri: &str| {
            notifications
                .iter()
                .find(|notification| notification["params"]["uri"] == uri)
                .map(|notification| notification["params"]["diagnostics"].clone())
                .unwrap()
        };
        let root_diagnostics = diagnostics_for(&main_uri);
        assert_eq!(root_diagnostics[0]["code"], "SES-L0301");
        assert_eq!(diagnostics_for(&dependency_uri), json!([]));
    }

    /// An application and a library that it depends on, in `library` below the
    /// workspace. Opens the files in the given order and returns their URIs.
    fn open_application_and_library(
        workspace: &TempWorkspace,
        library: &str,
        library_first: bool,
    ) -> (State, String, String) {
        let from_app = library
            .strip_prefix("app/")
            .map_or_else(|| format!("../{library}"), str::to_owned);
        workspace.write(
            "app/seseragi.toml",
            &format!(
                "[package]\nname = \"fixture/app\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[run]\nentry = \"main\"\n\n[dependencies]\nlib = {{ path = \"{from_app}\", package = \"fixture/lib\" }}\n"
            ),
        );
        workspace.write("app/src/main.ssrg", SHARED_MAIN);
        workspace.write(
            &format!("{library}/seseragi.toml"),
            "[package]\nname = \"fixture/lib\"\nversion = \"0.0.0\"\nlanguage = \">=0.1.0 <0.2.0\"\n\n[exports]\n\".\" = \"lib\"\n",
        );
        workspace.write(&format!("{library}/src/lib.ssrg"), SHARED_LIB);
        let main = file_uri(&workspace.path().join("app/src/main.ssrg"));
        let lib = file_uri(&workspace.path().join(format!("{library}/src/lib.ssrg")));
        let mut state = State::default();
        state
            .handle(json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"capabilities": {}, "workspaceFolders": [{
                    "uri": file_uri(workspace.path()), "name": "fixture"
                }]}
            }))
            .unwrap();
        let mut files = [(&main, SHARED_MAIN), (&lib, SHARED_LIB)];
        if library_first {
            files.reverse();
        }
        for (uri, text) in files {
            state
                .handle(json!({
                    "jsonrpc": "2.0", "method": "textDocument/didOpen",
                    "params": {"textDocument": {
                        "uri": uri, "languageId": "seseragi", "version": 1, "text": text
                    }}
                }))
                .unwrap();
        }
        (state, main, lib)
    }

    const SHARED_MAIN: &str = "import { one } from \"lib\"\npub let two: Int = one\n";
    const SHARED_LIB: &str = "pub let one: Int = 1\n";

    fn edit(state: &mut State, uri: &str, version: i64, text: &str) {
        state
            .handle(json!({
                "jsonrpc": "2.0", "method": "textDocument/didChange",
                "params": {
                    "textDocument": {"uri": uri, "version": version},
                    "contentChanges": [{"text": text}]
                }
            }))
            .unwrap();
    }

    fn codes(state: &State, uri: &str) -> Vec<String> {
        state.documents[uri]
            .analysis
            .diagnostics
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.code.clone())
            .collect()
    }

    #[test]
    fn a_dependency_shows_the_same_diagnostics_in_every_opening_order() {
        for library in ["app/vendor/lib", "lib"] {
            for library_first in [false, true] {
                let context = format!("{library}, library first: {library_first}");
                let workspace = TempWorkspace::new();
                let (mut state, main, lib) =
                    open_application_and_library(&workspace, library, library_first);
                assert!(codes(&state, &main).is_empty(), "{context}");
                assert!(codes(&state, &lib).is_empty(), "{context}");

                edit(&mut state, &main, 2, &format!("{SHARED_MAIN}\n"));
                edit(&mut state, &lib, 2, "pub let one: Int = \"s\"\n");
                assert_eq!(codes(&state, &lib), ["SES-T0101"], "{context}");

                // The application sees the text that is not saved yet.
                edit(&mut state, &lib, 3, "pub let one: String = \"s\"\n");
                assert!(codes(&state, &lib).is_empty(), "{context}");
                assert_eq!(codes(&state, &main), ["SES-T0101"], "{context}");

                // An import that fails takes the library out of the
                // application until it is fixed.
                edit(
                    &mut state,
                    &lib,
                    4,
                    "import { x } from \"./gone\"\npub let one: Int = x\n",
                );
                assert!(!codes(&state, &lib).is_empty(), "{context}");
                edit(&mut state, &lib, 5, SHARED_LIB);
                assert!(codes(&state, &lib).is_empty(), "{context}");
                assert!(codes(&state, &main).is_empty(), "{context}");

                let references = state
                    .handle(json!({
                        "jsonrpc": "2.0", "id": 2, "method": "textDocument/references",
                        "params": {
                            "textDocument": {"uri": lib},
                            "position": {"line": 0, "character": 8},
                            "context": {"includeDeclaration": true}
                        }
                    }))
                    .unwrap();
                assert_eq!(
                    references[0]["result"].as_array().unwrap().len(),
                    3,
                    "{context}: {references:?}"
                );
            }
        }
    }

    #[test]
    fn a_saved_change_in_a_dependency_reaches_the_application() {
        for library in ["app/vendor/lib", "lib"] {
            let workspace = TempWorkspace::new();
            let (mut state, main, lib) = open_application_and_library(&workspace, library, true);
            state
                .handle(json!({
                    "jsonrpc": "2.0", "method": "textDocument/didClose",
                    "params": {"textDocument": {"uri": lib}}
                }))
                .unwrap();
            for (text, expected) in [
                ("pub let one: String = \"s\"\n", vec!["SES-T0101"]),
                (SHARED_LIB, vec![]),
            ] {
                workspace.write(&format!("{library}/src/lib.ssrg"), text);
                state
                    .handle(json!({
                        "jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles",
                        "params": {"changes": [{"uri": lib, "type": 2}]}
                    }))
                    .unwrap();
                assert_eq!(codes(&state, &main), expected, "{library}");
            }
        }
    }

    #[test]
    fn watched_source_events_refresh_missing_and_restored_workspace_imports() {
        let workspace = TempWorkspace::new();
        let main = concat!(
            "import { increment } from \"./domain\"\n",
            "pub fn run value: Int -> Int = increment value\n",
        );
        let domain = "pub fn increment value: Int -> Int = value + 1\n";
        workspace.write("main.ssrg", main);
        workspace.write("domain.ssrg", domain);
        let root_uri = file_uri(workspace.path());
        let main_uri = file_uri(&workspace.path().join("main.ssrg"));
        let domain_uri = file_uri(&workspace.path().join("domain.ssrg"));
        let mut state = State::default();

        state
            .handle(json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"capabilities": {}, "workspaceFolders": [{"uri": root_uri, "name": "fixture"}]}
            }))
            .unwrap();
        state
            .handle(json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": {"textDocument": {
                    "uri": main_uri, "languageId": "seseragi", "version": 1, "text": main
                }}
            }))
            .unwrap();
        assert!(state.documents[&main_uri]
            .analysis
            .diagnostics
            .diagnostics
            .is_empty());

        fs::remove_file(workspace.path().join("domain.ssrg")).unwrap();
        state
            .handle(json!({
                "jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles",
                "params": {"changes": [{"uri": domain_uri, "type": 3}]}
            }))
            .unwrap();
        assert!(state.documents[&main_uri]
            .analysis
            .diagnostics
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == "SES-N0104"));

        workspace.write("domain.ssrg", domain);
        state
            .handle(json!({
                "jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles",
                "params": {"changes": [{"uri": domain_uri, "type": 1}]}
            }))
            .unwrap();
        assert!(state.documents[&main_uri]
            .analysis
            .diagnostics
            .diagnostics
            .is_empty());
    }

    #[test]
    fn deleted_unsaved_package_import_keeps_definition_and_rename_until_closed() {
        let workspace = TempWorkspace::new();
        workspace.write(
            "seseragi.toml",
            "[package]\nname=\"fixture/unsaved-delete\"\nversion=\"0.0.0\"\nlanguage=\">=0.1.0 <0.2.0\"\n\n[run]\nentry=\"main\"\ntarget=\"process\"\n",
        );
        let relay_disk = "pub fn other x: Int -> Int = 1\n";
        let relay_unsaved = "\npub fn pk x: Int -> Int = 1\n";
        let main = "import { pk } from \"./relay\"\npub let w: Int = pk 2\n";
        workspace.write("src/relay.ssrg", relay_disk);
        workspace.write("src/main.ssrg", main);
        let root_uri = file_uri(workspace.path());
        let relay_uri = file_uri(&workspace.path().join("src/relay.ssrg"));
        let main_uri = file_uri(&workspace.path().join("src/main.ssrg"));
        let mut state = State::default();

        state
            .handle(json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "capabilities": {"workspace": {"workspaceEdit": {"documentChanges": true}}},
                    "rootUri": root_uri
                }
            }))
            .unwrap();
        state
            .handle(json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": {"textDocument": {
                    "uri": relay_uri, "languageId": "seseragi", "version": 1, "text": relay_disk
                }}
            }))
            .unwrap();
        state
            .handle(json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": {"textDocument": {
                    "uri": main_uri, "languageId": "seseragi", "version": 1, "text": main
                }}
            }))
            .unwrap();
        state
            .handle(json!({
                "jsonrpc": "2.0", "method": "textDocument/didChange",
                "params": {
                    "textDocument": {"uri": relay_uri, "version": 2},
                    "contentChanges": [{"text": relay_unsaved}]
                }
            }))
            .unwrap();

        // Delete relay.ssrg on disk while it remains open with unsaved edits.
        fs::remove_file(workspace.path().join("src/relay.ssrg")).unwrap();
        state
            .handle(json!({
                "jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles",
                "params": {"changes": [{"uri": relay_uri, "type": 3}]}
            }))
            .unwrap();
        assert!(
            state.documents[&main_uri]
                .analysis
                .diagnostics
                .diagnostics
                .is_empty(),
            "unexpected diagnostics after delete: {:?}",
            state.documents[&main_uri].analysis.diagnostics.diagnostics
        );
        let def = state
            .handle(json!({
                "jsonrpc": "2.0", "id": 2, "method": "textDocument/definition",
                "params": {"textDocument": {"uri": main_uri}, "position": {"line": 1, "character": 18}}
            }))
            .unwrap();
        assert_eq!(def[0]["result"]["uri"], relay_uri);
        assert_eq!(def[0]["result"]["range"]["start"]["line"], 1);
        assert_eq!(def[0]["result"]["range"]["start"]["character"], 7);
        let ren = state
            .handle(json!({
                "jsonrpc": "2.0", "id": 3, "method": "textDocument/rename",
                "params": {"textDocument": {"uri": main_uri}, "position": {"line": 1, "character": 18}, "newName": "fresh"}
            }))
            .unwrap();
        let changes = ren[0]["result"]["documentChanges"].as_array().unwrap();
        assert_eq!(changes.len(), 2, "{ren:?}");
        let total_edits: usize = changes
            .iter()
            .map(|c| c["edits"].as_array().unwrap().len())
            .sum();
        assert_eq!(total_edits, 3, "{ren:?}");

        // Recreating relay.ssrg keeps the unsaved overlay active.
        workspace.write("src/relay.ssrg", relay_disk);
        state
            .handle(json!({
                "jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles",
                "params": {"changes": [{"uri": relay_uri, "type": 1}]}
            }))
            .unwrap();
        assert!(state.documents[&main_uri]
            .analysis
            .diagnostics
            .diagnostics
            .is_empty());
        let def2 = state
            .handle(json!({
                "jsonrpc": "2.0", "id": 4, "method": "textDocument/definition",
                "params": {"textDocument": {"uri": main_uri}, "position": {"line": 1, "character": 18}}
            }))
            .unwrap();
        assert_eq!(def2[0]["result"]["uri"], relay_uri);
        assert_eq!(def2[0]["result"]["range"]["start"]["line"], 1);

        // Closing relay.ssrg switches back to the recreated disk content (`other`).
        state
            .handle(json!({
                "jsonrpc": "2.0", "method": "textDocument/didClose",
                "params": {"textDocument": {"uri": relay_uri}}
            }))
            .unwrap();
        assert!(!state.documents[&main_uri]
            .analysis
            .diagnostics
            .diagnostics
            .is_empty());
    }

    fn file_uri(path: &Path) -> String {
        Url::from_file_path(path.canonicalize().unwrap())
            .unwrap()
            .into()
    }

    #[test]
    fn target_diagnostics_follow_manifest_changes_and_unsaved_source_versions() {
        let workspace = TempWorkspace::new();
        let manifest = "[package]\nname = \"fixture/target-refresh\"\nversion = \"0.1.0\"\nlanguage = \"^0.1.0\"\n[run]\nentry = \"main\"\n";
        workspace.write(
            "seseragi.toml",
            &(manifest.to_owned() + "target = \"process\"\n"),
        );
        let source = "import * as nav from \"std/web/navigation\"\npub let saved: nav.Url -> String = nav.renderUrl\npub fn main -> Int = 1\n";
        workspace.write("src/main.ssrg", source);
        let uri = file_uri(&workspace.path().join("src/main.ssrg"));
        let manifest_uri = file_uri(&workspace.path().join("seseragi.toml"));
        let diagnostics = |messages: Vec<Value>| {
            messages
                .into_iter()
                .find(|message| message["params"]["uri"] == uri)
                .unwrap()["params"]["diagnostics"]
                .clone()
        };
        let mut state = State::default();
        state
            .handle(json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"rootUri": file_uri(workspace.path())}
            }))
            .unwrap();
        let opened = state.handle(json!({
            "jsonrpc": "2.0", "method": "textDocument/didOpen",
            "params": {"textDocument": {"uri": uri, "languageId": "seseragi", "version": 1, "text": source}}
        })).unwrap();
        assert_eq!(diagnostics(opened), json!([]));
        workspace.write(
            "seseragi.toml",
            &(manifest.to_owned() + "target = \"native\"\n"),
        );
        let watch = json!({
            "jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles",
            "params": {"changes": [{"uri": manifest_uri, "type": 2}]}
        });
        let native = diagnostics(state.handle(watch.clone()).unwrap());
        assert_eq!(native.as_array().unwrap().len(), 1, "{native:?}");
        assert_eq!(
            native[0]["data"]["messageKey"],
            "target.unsupported-feature"
        );
        for (version, text, expected) in [
            (2, "pub fn main -> Int = 42\n", json!([])),
            (3, source, native.clone()),
        ] {
            let publications = state.handle(json!({
                "jsonrpc": "2.0", "method": "textDocument/didChange",
                "params": {"textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}]}
            })).unwrap();
            assert_eq!(
                publications
                    .iter()
                    .find(|message| message["params"]["uri"] == uri)
                    .unwrap()["params"]["version"],
                version
            );
            assert_eq!(diagnostics(publications), expected);
        }
        workspace.write(
            "seseragi.toml",
            &(manifest.to_owned() + "target = \"process\"\n"),
        );
        assert_eq!(diagnostics(state.handle(watch).unwrap()), json!([]));
    }

    #[test]
    fn exit_without_shutdown_returns_error_exit_code() {
        let mut input = Vec::new();
        protocol::write_message(
            &mut input,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
        )
        .unwrap();
        protocol::write_message(&mut input, &json!({"jsonrpc": "2.0", "method": "exit"})).unwrap();

        let mut output = Vec::new();
        assert_eq!(
            run_with_exit_code(Cursor::new(input), &mut output).unwrap(),
            1
        );
    }

    #[test]
    fn requests_after_shutdown_fail_with_invalid_request() {
        let mut input = Vec::new();
        for message in [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"capabilities": {}}}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "textDocument/hover", "params": {"textDocument": {"uri": "file:///a.ssrg"}, "position": {"line": 0, "character": 0}}}),
            json!({"jsonrpc": "2.0", "id": 4, "method": "shutdown"}),
            json!({"jsonrpc": "2.0", "method": "textDocument/didClose", "params": {"textDocument": {"uri": "file:///a.ssrg"}}}),
            json!({"jsonrpc": "2.0", "method": "exit"}),
        ] {
            protocol::write_message(&mut input, &message).unwrap();
        }

        let mut output = Vec::new();
        assert_eq!(
            run_with_exit_code(Cursor::new(input), &mut output).unwrap(),
            0
        );

        let mut reader = Cursor::new(output);
        let _initialize = protocol::read_message(&mut reader).unwrap().unwrap();
        let shutdown = protocol::read_message(&mut reader).unwrap().unwrap();
        let hover = protocol::read_message(&mut reader).unwrap().unwrap();
        let second_shutdown = protocol::read_message(&mut reader).unwrap().unwrap();
        assert!(protocol::read_message(&mut reader).unwrap().is_none());

        assert_eq!(shutdown["id"], 2);
        assert!(shutdown.get("error").is_none());
        assert_eq!(hover["id"], 3);
        assert_eq!(hover["error"]["code"], -32600);
        assert_eq!(second_shutdown["id"], 4);
        assert_eq!(second_shutdown["error"]["code"], -32600);
    }

    struct TempWorkspace {
        path: PathBuf,
    }

    impl TempWorkspace {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "seseragi-lsp-watched-workspace-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn write(&self, relative: &str, source: &str) {
            let path = self.path.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        }
    }

    impl Drop for TempWorkspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}
