//! The protocol: reads messages, keeps the open documents, and answers.

use crate::document::{Document, Encoding};
use crate::features;
use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response};
use lsp_types::notification::{
    DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Notification as _,
    PublishDiagnostics,
};
use lsp_types::request::{
    Completion, DocumentHighlightRequest, GotoDefinition, HoverRequest, PrepareRenameRequest,
    References, Rename, Request as _,
};
use lsp_types::{
    CompletionOptions, CompletionResponse, DidChangeTextDocumentParams, DidCloseTextDocumentParams,
    DidOpenTextDocumentParams, GotoDefinitionResponse, HoverProviderCapability, InitializeParams,
    InitializeResult, Location, OneOf, Position, PositionEncodingKind, PrepareRenameResponse,
    PublishDiagnosticsParams, Range, RenameOptions, ServerCapabilities, ServerInfo,
    TextDocumentPositionParams, TextDocumentSyncCapability, TextDocumentSyncKind, Uri,
    WorkspaceEdit,
};
use serde::{Deserialize, de::DeserializeOwned};
use std::collections::HashMap;
use std::error::Error;

type Result<T, E = Box<dyn Error + Send + Sync>> = std::result::Result<T, E>;

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Options {
    /// Report rules that are used but not defined. Turn this off for a grammar
    /// that is split across files.
    undefined_rules: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { undefined_rules: true }
    }
}

/// Serves one client until it asks to shut down or goes away.
pub fn run(connection: Connection) -> Result<()> {
    let (id, params) = connection.initialize_start()?;
    let params: InitializeParams = serde_json::from_value(params)?;
    let utf8 = params
        .capabilities
        .general
        .and_then(|general| general.position_encodings)
        .is_some_and(|encodings| encodings.contains(&PositionEncodingKind::UTF8));
    let encoding = if utf8 { Encoding::Utf8 } else { Encoding::Utf16 };
    let options = params
        .initialization_options
        .and_then(|options| serde_json::from_value(options).ok())
        .unwrap_or_default();

    let result = InitializeResult {
        capabilities: capabilities(encoding),
        server_info: Some(ServerInfo {
            name: env!("CARGO_PKG_NAME").into(),
            version: Some(env!("CARGO_PKG_VERSION").into()),
        }),
    };
    connection.initialize_finish(id, serde_json::to_value(result)?)?;

    Server { connection: &connection, encoding, options, documents: HashMap::new() }.serve()
}

fn capabilities(encoding: Encoding) -> ServerCapabilities {
    ServerCapabilities {
        position_encoding: Some(match encoding {
            Encoding::Utf8 => PositionEncodingKind::UTF8,
            Encoding::Utf16 => PositionEncodingKind::UTF16,
        }),
        text_document_sync: Some(TextDocumentSyncCapability::Kind(
            TextDocumentSyncKind::INCREMENTAL,
        )),
        definition_provider: Some(OneOf::Left(true)),
        references_provider: Some(OneOf::Left(true)),
        document_highlight_provider: Some(OneOf::Left(true)),
        hover_provider: Some(HoverProviderCapability::Simple(true)),
        completion_provider: Some(CompletionOptions::default()),
        rename_provider: Some(OneOf::Right(RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: Default::default(),
        })),
        ..ServerCapabilities::default()
    }
}

struct OpenDocument {
    uri: Uri,
    document: Document,
    /// The text changed since diagnostics were last published.
    stale: bool,
}

struct Server<'a> {
    connection: &'a Connection,
    encoding: Encoding,
    options: Options,
    documents: HashMap<String, OpenDocument>,
}

impl Server<'_> {
    fn serve(mut self) -> Result<()> {
        loop {
            // Publish only once the queue is empty, so fast typing does not
            // produce diagnostics that are out of date on arrival.
            let message = match self.connection.receiver.try_recv() {
                Ok(message) => message,
                Err(_) => {
                    self.publish_stale()?;
                    match self.connection.receiver.recv() {
                        Ok(message) => message,
                        Err(_) => return Ok(()),
                    }
                }
            };
            match message {
                Message::Request(request) => {
                    if self.connection.handle_shutdown(&request)? {
                        return Ok(());
                    }
                    let response = self.respond(request);
                    self.connection.sender.send(response.into())?;
                }
                Message::Notification(notification) => self.notify(notification)?,
                Message::Response(_) => {}
            }
        }
    }

    fn notify(&mut self, notification: Notification) -> Result<()> {
        match notification.method.as_str() {
            DidOpenTextDocument::METHOD => {
                let DidOpenTextDocumentParams { text_document: item } =
                    serde_json::from_value(notification.params)?;
                let document = Document::new(item.text, item.version, self.encoding);
                self.documents.insert(
                    item.uri.as_str().to_owned(),
                    OpenDocument { uri: item.uri, document, stale: true },
                );
            }
            DidChangeTextDocument::METHOD => {
                let DidChangeTextDocumentParams { text_document, content_changes } =
                    serde_json::from_value(notification.params)?;
                if let Some(open) = self.documents.get_mut(text_document.uri.as_str()) {
                    for change in content_changes {
                        open.document.apply(change);
                    }
                    open.document.version = text_document.version;
                    open.stale = true;
                }
            }
            DidCloseTextDocument::METHOD => {
                let DidCloseTextDocumentParams { text_document } =
                    serde_json::from_value(notification.params)?;
                self.documents.remove(text_document.uri.as_str());
                self.publish(text_document.uri, Vec::new(), None)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn publish_stale(&mut self) -> Result<()> {
        let mut ready = Vec::new();
        for open in self.documents.values_mut().filter(|open| open.stale) {
            open.stale = false;
            let diagnostics =
                features::diagnostics(&open.document, &open.uri, self.options.undefined_rules);
            ready.push((open.uri.clone(), diagnostics, open.document.version));
        }
        for (uri, diagnostics, version) in ready {
            self.publish(uri, diagnostics, Some(version))?;
        }
        Ok(())
    }

    fn publish(
        &self,
        uri: Uri,
        diagnostics: Vec<lsp_types::Diagnostic>,
        version: Option<i32>,
    ) -> Result<()> {
        let params = PublishDiagnosticsParams { uri, diagnostics, version };
        let notification = Notification::new(PublishDiagnostics::METHOD.into(), params);
        self.connection.sender.send(notification.into())?;
        Ok(())
    }

    fn respond(&self, request: Request) -> Response {
        let Request { id, method, params } = request;
        match method.as_str() {
            GotoDefinition::METHOD => answer::<GotoDefinition>(id, params, |params| {
                let at = params.text_document_position_params;
                Ok(self.at(&at, |document, position| {
                    let ranges = features::definitions(document, position);
                    GotoDefinitionResponse::Array(locations(&at.text_document.uri, ranges))
                }))
            }),
            References::METHOD => answer::<References>(id, params, |params| {
                let at = params.text_document_position;
                let with_definitions = params.context.include_declaration;
                Ok(self.at(&at, |document, position| {
                    let ranges = features::references(document, position, with_definitions);
                    locations(&at.text_document.uri, ranges)
                }))
            }),
            DocumentHighlightRequest::METHOD => {
                answer::<DocumentHighlightRequest>(id, params, |params| {
                    Ok(self.at(&params.text_document_position_params, features::highlights))
                })
            }
            HoverRequest::METHOD => answer::<HoverRequest>(id, params, |params| {
                Ok(self.at(&params.text_document_position_params, features::hover).flatten())
            }),
            Completion::METHOD => answer::<Completion>(id, params, |params| {
                let items = self.at(&params.text_document_position, features::completions);
                Ok(items.map(CompletionResponse::Array))
            }),
            PrepareRenameRequest::METHOD => answer::<PrepareRenameRequest>(id, params, |at| {
                let range = self.at(&at, features::prepare_rename).flatten();
                Ok(range.map(PrepareRenameResponse::Range))
            }),
            Rename::METHOD => answer::<Rename>(id, params, |params| {
                let at = params.text_document_position;
                let edits = self
                    .at(&at, |document, position| {
                        features::rename(document, position, &params.new_name)
                    })
                    .transpose()?;
                // `Uri` is only mutable through a cache that its hash ignores.
                #[allow(clippy::mutable_key_type)]
                let changes = edits.map(|edits| HashMap::from([(at.text_document.uri, edits)]));
                Ok(changes.map(WorkspaceEdit::new))
            }),
            _ => Response::new_err(
                id,
                ErrorCode::MethodNotFound as i32,
                format!("Unsupported request: {method}"),
            ),
        }
    }

    fn at<T>(
        &self,
        at: &TextDocumentPositionParams,
        feature: impl FnOnce(&Document, Position) -> T,
    ) -> Option<T> {
        let open = self.documents.get(at.text_document.uri.as_str())?;
        Some(feature(&open.document, at.position))
    }
}

fn answer<R: lsp_types::request::Request>(
    id: RequestId,
    params: serde_json::Value,
    handle: impl FnOnce(R::Params) -> Result<R::Result, String>,
) -> Response
where
    R::Params: DeserializeOwned,
{
    match serde_json::from_value(params) {
        Ok(params) => match handle(params) {
            Ok(result) => Response::new_ok(id, result),
            Err(message) => Response::new_err(id, ErrorCode::RequestFailed as i32, message),
        },
        Err(error) => Response::new_err(id, ErrorCode::InvalidParams as i32, error.to_string()),
    }
}

fn locations(uri: &Uri, ranges: Vec<Range>) -> Vec<Location> {
    ranges.into_iter().map(|range| Location::new(uri.clone(), range)).collect()
}
