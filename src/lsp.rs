//! Incremental Language Server Protocol over stdio. An editor revision is checked
//! through the same package, HIR, and checking path as a compiler invocation.
use crate::checked::{CheckedProgram, Declaration, FnId, TraitId, inspect};
use crate::db::{
    CompilerDb, CompilerHost, SelectionKey, SelectionMode, VerifiedSelection as Analysis,
};
use crate::diag::{Diagnostic, FileId, Source, SourceMap, Span};
use crate::hir::Overlay;
use crate::pkg::{self, Mode, PackageGraph, Target};
use crate::syntax::{
    self,
    lexer::{self, Kind, Token},
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

mod completion;
mod locals;
mod outline;
mod rename;

const FRAME_LIMIT: usize = 32 * 1024 * 1024;
const HEADER_LIMIT: u64 = 8192;

pub fn serve(mut input: impl BufRead, mut output: impl Write) -> io::Result<u8> {
    let host = CompilerHost::default();
    let mut server = Server {
        db: host.database(SelectionMode::Test),
        state: State::Starting,
        roots: BTreeSet::new(),
        watch: false,
        documents: BTreeMap::new(),
        previous: BTreeMap::new(),
        published: BTreeMap::new(),
    };
    while let Some(bytes) = read_frame(&mut input)? {
        let Ok(message) = serde_json::from_slice::<Value>(&bytes) else {
            send(&mut output, failure(Value::Null, -32700, "Parse error"))?;
            continue;
        };
        let id = message.get("id");
        let method = message.get("method").and_then(Value::as_str);
        if id.and_then(Value::as_str) == Some("vero.watch") && method.is_none() {
            continue; // Response to our dynamic watcher registration.
        }
        if message["jsonrpc"] != "2.0"
            || method.is_none()
            || id.is_some_and(|id| !id.is_string() && !id.is_i64() && !id.is_u64() && !id.is_null())
        {
            send(&mut output, failure(Value::Null, -32600, "Invalid request"))?;
            continue;
        }
        let method = method.unwrap();
        let params = &message["params"];
        if let Some(id) = id {
            let result = match (server.state, method) {
                (State::Starting, "initialize") => {
                    server.state = State::Running;
                    server.watch = params["capabilities"]["workspace"]["didChangeWatchedFiles"]["dynamicRegistration"]
                        == true;
                    server.roots.extend(
                        params["workspaceFolders"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|folder| file_path(folder["uri"].as_str()?)),
                    );
                    if server.roots.is_empty() {
                        server.roots.extend(
                            params["rootUri"]
                                .as_str()
                                .and_then(file_path)
                                .or_else(|| std::env::current_dir().ok()),
                        );
                    }
                    Ok(json!({"capabilities": {
                        "positionEncoding": "utf-16",
                        "textDocumentSync": {"openClose": true, "change": 2, "save": {"includeText": true}},
                        "hoverProvider": true, "definitionProvider": true,
                        "referencesProvider": true, "renameProvider": {"prepareProvider": true},
                        "completionProvider": {"triggerCharacters": ["."]},
                        "workspaceSymbolProvider": true,
                        "documentSymbolProvider": true, "documentFormattingProvider": true
                    }, "serverInfo": {"name": "vero", "version": env!("CARGO_PKG_VERSION")}}))
                }
                (State::Running, "shutdown") => {
                    server.state = State::Shutdown;
                    Ok(Value::Null)
                }
                (State::Starting, _) => Err((-32002, "Server not initialized")),
                (State::Shutdown, _) | (_, "initialize") => {
                    Err((-32600, "Invalid lifecycle request"))
                }
                _ => server.query(method, params),
            };
            send(
                &mut output,
                match result {
                    Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
                    Err((code, message)) => failure(id.clone(), code, message),
                },
            )?;
        } else if method == "exit" {
            return Ok(u8::from(server.state != State::Shutdown));
        } else if server.state == State::Running {
            server.notify(method, params, &mut output)?;
        }
    }
    Ok(u8::from(server.state != State::Shutdown))
}

fn read_frame(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let malformed = || io::Error::new(io::ErrorKind::InvalidData, "invalid LSP frame header");
    let mut length = None;
    let mut header = Read::take(input, HEADER_LIMIT);
    let mut line = String::new();
    loop {
        line.clear();
        if header.read_line(&mut line)? == 0 {
            return if header.limit() == HEADER_LIMIT {
                Ok(None)
            } else {
                Err(malformed())
            };
        }
        if matches!(line.as_str(), "\r\n" | "\n") {
            break;
        }
        let (name, value) = line.split_once(':').ok_or_else(malformed)?;
        if name.eq_ignore_ascii_case("Content-Length") {
            if length.is_some() {
                return Err(malformed());
            }
            length = value
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|&n| n <= FRAME_LIMIT);
            if length.is_none() {
                return Err(malformed());
            }
        }
    }
    let mut bytes = vec![0; length.ok_or_else(malformed)?];
    header.into_inner().read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

fn send(output: &mut impl Write, message: Value) -> io::Result<()> {
    let bytes = message.to_string();
    write!(output, "Content-Length: {}\r\n\r\n", bytes.len())?;
    output.write_all(bytes.as_bytes())?;
    output.flush()
}

fn failure(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum State {
    #[default]
    Starting,
    Running,
    Shutdown,
}

struct Server<'a> {
    db: CompilerDb<'a>,
    state: State,
    roots: BTreeSet<PathBuf>,
    watch: bool,
    documents: BTreeMap<PathBuf, String>,
    // Never consulted for diagnostics, navigation or edits.
    previous: BTreeMap<SelectionKey, completion::Snapshot>,
    // Diagnostics can target an unopened dependency, shared by multiple roots.
    published: BTreeMap<String, Vec<Value>>,
}

impl Server<'_> {
    fn analysis(&self, path: &Path) -> &Analysis {
        self.db.snapshot().get(path).expect("analyzed target")
    }

    fn notify(&mut self, method: &str, params: &Value, output: &mut impl Write) -> io::Result<()> {
        if method == "initialized" && self.watch {
            return send(
                output,
                json!({"jsonrpc":"2.0", "id":"vero.watch", "method":"client/registerCapability",
                "params":{"registrations":[{"id":"vero.watch", "method":"workspace/didChangeWatchedFiles",
                "registerOptions":{"watchers":[{"globPattern":"**/*.vro"},{"globPattern":"**/vero.toml"}]}}]}}),
            );
        }
        if method == "workspace/didChangeWatchedFiles" {
            let changes: Vec<_> = params["changes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|change| matches!(change["type"].as_u64(), Some(1..=3)))
                .filter_map(|change| file_path(change["uri"].as_str()?))
                .filter(|path| {
                    path.ends_with("vero.toml") || path.extension().is_some_and(|ext| ext == "vro")
                })
                .collect();
            let stale = self.db.notify_fs_change(&changes);
            return self.refresh(&changes, stale, output);
        }
        if !matches!(
            method,
            "textDocument/didOpen"
                | "textDocument/didChange"
                | "textDocument/didSave"
                | "textDocument/didClose"
        ) {
            return Ok(());
        }
        let Some(uri) = params["textDocument"]["uri"].as_str() else {
            return Ok(());
        };
        let Some(path) = uri_to_path(uri) else {
            return Ok(());
        };
        let version = params["textDocument"]["version"].as_i64();
        let stale = match method {
            "textDocument/didOpen" => {
                let Some(text) = params["textDocument"]["text"].as_str() else {
                    return Ok(());
                };
                self.documents.insert(path.clone(), uri.into());
                self.db.set_overlay(path.clone(), text.into(), version)
            }
            "textDocument/didChange" => {
                let Some(mut text) = self.db.overlays().get(&path).cloned() else {
                    return Ok(());
                };
                if self
                    .db
                    .snapshot()
                    .source
                    .version(&path)
                    .zip(version)
                    .is_some_and(|(old, new)| new <= old)
                {
                    return Ok(());
                }
                let Some(changes) = params["contentChanges"]
                    .as_array()
                    .filter(|c| !c.is_empty())
                else {
                    return Ok(());
                };
                // Incremental clients send UTF-16 ranges against the text
                // produced by the previous change in this notification;
                // apply them sequentially. A malformed or out-of-bounds
                // range drops the whole notification, keeping the last
                // coherent overlay rather than a half-applied splice.
                for change in changes {
                    let Some(insert) = change["text"].as_str() else {
                        return Ok(());
                    };
                    match change.get("range") {
                        None => text = insert.to_owned(),
                        Some(range) => {
                            let position = |side: &str| {
                                let point = &range[side];
                                Some((
                                    point["line"].as_u64()? as usize,
                                    point["character"].as_u64()? as usize,
                                ))
                            };
                            let Some((start_line, start_char)) = position("start") else {
                                return Ok(());
                            };
                            let Some((end_line, end_char)) = position("end") else {
                                return Ok(());
                            };
                            let Some(start) = edit_offset(&text, start_line, start_char) else {
                                return Ok(());
                            };
                            let Some(end) = edit_offset(&text, end_line, end_char) else {
                                return Ok(());
                            };
                            if start > end {
                                return Ok(());
                            }
                            text.replace_range(start..end, insert);
                        }
                    }
                }
                self.db.set_overlay(path.clone(), text, version)
            }
            "textDocument/didSave" => {
                if !self.documents.contains_key(&path) {
                    return Ok(());
                }
                if let Some(text) = params["text"].as_str() {
                    let version = self.db.snapshot().source.version(&path);
                    self.db.set_overlay(path.clone(), text.into(), version)
                } else {
                    self.db.notify_fs_change(std::slice::from_ref(&path))
                }
            }
            "textDocument/didClose" => {
                let Some(uri) = self.documents.remove(&path) else {
                    return Ok(());
                };
                self.published.remove(&uri);
                send(output, diagnostics(&uri, None, &[]))?;
                self.db.remove_overlay(&path)
            }
            _ => unreachable!(),
        };
        self.refresh(&[path], stale, output)
    }

    fn refresh(
        &mut self,
        changed: &[PathBuf],
        mut stale: BTreeMap<SelectionKey, Analysis>,
        output: &mut impl Write,
    ) -> io::Result<()> {
        let paths: Vec<_> = self.documents.keys().cloned().collect();
        let recomputed: Vec<_> = paths
            .iter()
            .filter(|path| self.db.snapshot().get(path).is_none())
            .collect();
        for &path in &recomputed {
            let failed = self.db.verified_selection(path).checked.is_err();
            let key = self.db.snapshot().key(path).unwrap();
            if !failed {
                self.previous.remove(key);
            } else if let Some(old) = stale.remove(key).and_then(completion::Snapshot::last) {
                self.previous.insert(key.clone(), old);
            }
        }
        for key in stale.keys() {
            self.previous.remove(key);
        }
        let snapshot = self.db.snapshot();
        let mut reports = BTreeMap::<_, Vec<Value>>::new();
        // Reuse all still-live analyses when grouping reports. A stale
        // producer must not leave a diagnostic behind, or clear another
        // producer's error on the same file.
        for path in &paths {
            let doc = &self.documents[path];
            reports.entry(doc.clone()).or_default();
            let analysis = snapshot.get(path).unwrap();
            for error in analysis.diagnostics() {
                let (uri, diagnostic) = self.diagnostic(error, &analysis.sources, doc);
                let entries = reports.entry(uri).or_default();
                if !entries.contains(&diagnostic) {
                    entries.push(diagnostic);
                }
            }
        }
        let previous = std::mem::replace(&mut self.published, reports);
        let mut pending: BTreeSet<_> = previous
            .keys()
            .chain(self.published.keys())
            .filter(|uri| previous.get(*uri) != self.published.get(*uri))
            .collect();
        pending.extend(recomputed.into_iter().map(|path| &self.documents[path]));
        if let Some(path) = changed.first()
            && let Some(uri) = self.documents.get(path)
            && pending.remove(uri)
        {
            send(
                output,
                diagnostics(uri, snapshot.source.version(path), &self.published[uri]),
            )?;
        }
        let versions: BTreeMap<_, _> = self
            .documents
            .iter()
            .map(|(path, uri)| (uri, snapshot.source.version(path)))
            .collect();
        for uri in pending {
            let report = self
                .published
                .get(uri)
                .map(Vec::as_slice)
                .unwrap_or_default();
            send(
                output,
                diagnostics(uri, versions.get(uri).copied().flatten(), report),
            )?;
        }
        Ok(())
    }

    fn uri(&self, source: &Source) -> String {
        if source.bundled {
            return path_to_uri_with_scheme(&source.path, "vero-stdlib");
        }
        self.documents
            .get(&source.path)
            .cloned()
            .unwrap_or_else(|| path_to_uri(&source.path))
    }

    fn diagnostic(
        &self,
        error: &Diagnostic,
        sources: &SourceMap,
        fallback: &str,
    ) -> (String, Value) {
        let (uri, range) = error
            .primary
            .and_then(|span| {
                let source = sources.try_get(span.file)?;
                // Manifest failures block every open target. Keep the report
                // on that document rather than publishing only to a TOML URI.
                if source.path.ends_with("vero.toml") {
                    return None;
                }
                Some((self.uri(source), span_range(source, span)))
            })
            .unwrap_or_else(|| {
                (
                    fallback.into(),
                    json!({"start": position(0, 0), "end": position(0, 0)}),
                )
            });
        let related: Vec<_> = error.related.iter().filter_map(|(span, label)| {
            let source = sources.try_get(span.file)?;
            Some(json!({"location": {"uri": self.uri(source), "range": span_range(source, *span)}, "message": label}))
        }).collect();
        (
            uri,
            json!({"range": range, "severity": 1, "source": "vero", "code": error.code, "message": error.message,
            "relatedInformation": related, "data": {"class": error.class, "hint": error.hint}}),
        )
    }

    fn query(
        &mut self,
        method: &str,
        params: &Value,
    ) -> std::result::Result<Value, (i32, &'static str)> {
        #[cfg(candidate_facts)]
        if method == "vero/candidateRecovery" {
            let absent = (-32602, "no published analysis for document");
            let path = params["textDocument"]["uri"]
                .as_str()
                .and_then(uri_to_path)
                .ok_or(absent)?;
            let snapshot = self.db.snapshot();
            let analysis = snapshot.get(&path).ok_or(absent)?;
            let file = analysis.sources.find(&path).ok_or(absent)?;
            let uri = self.documents.get(&path).ok_or(absent)?;
            let version = snapshot.source.version(&path);
            let decls = analysis.declarations.get(&file).ok_or(absent)?;
            let syntax=analysis.syntax_errors.iter().filter_map(|e| {
                let s=e.primary?;
                (s.file==file).then(||json!({"primary":[s.start,s.end],"message":e.message,"code":e.code,"related":e.related.iter().map(|(s,_)|[s.start,s.end]).collect::<Vec<_>>()}))
            }).collect::<Vec<_>>();
            return Ok(
                json!({"uri":uri,"version":version,"decls":decls,"syntax":syntax,"facts":analysis.recovery.get(&file).ok_or(absent)?.observe()}),
            );
        }
        if method == "workspace/symbol" {
            return Ok(self.workspace_symbols(params["query"].as_str().unwrap_or_default()));
        }
        if !matches!(
            method,
            "textDocument/completion"
                | "textDocument/hover"
                | "textDocument/definition"
                | "textDocument/references"
                | "textDocument/prepareRename"
                | "textDocument/rename"
                | "textDocument/documentSymbol"
                | "textDocument/formatting"
        ) {
            return Err((-32601, "Method not found"));
        }
        let bad_params = (
            -32602,
            "Expected a Vero file URI and, where required, a UTF-16 position",
        );
        let path = params["textDocument"]["uri"]
            .as_str()
            .and_then(uri_to_path)
            .ok_or(bad_params)?;
        if method == "textDocument/formatting" {
            let text = self
                .db
                .overlays()
                .get(&path)
                .cloned()
                .or_else(|| fs::read_to_string(&path).ok());
            return Ok(text
                .and_then(|text| format_document(path, text))
                .unwrap_or_else(|| json!([])));
        }
        let cursor = if method == "textDocument/documentSymbol" {
            None
        } else {
            let pos = &params["position"];
            let coordinate = |key| {
                pos[key]
                    .as_u64()
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or(bad_params)
            };
            Some((coordinate("line")?, coordinate("character")?))
        };
        self.db.verified_selection(&path);
        let analysis = self.analysis(&path);
        if method == "textDocument/completion" {
            return Ok(self.complete(&path, analysis, cursor.unwrap()));
        }
        let Some((line, character)) = cursor else {
            return Ok(self.outline(&path));
        };
        let (Some(program), Some(file)) = (analysis.navigation(), analysis.sources.find(&path))
        else {
            return Ok(if method == "textDocument/references" {
                json!([])
            } else {
                Value::Null
            });
        };
        let source = analysis.sources.get(file);
        let tokens = lexer::lex(&source.text, file).unwrap_or_default();
        let Some(offset) = source.utf16_offset(line, character) else {
            return Ok(if method == "textDocument/references" {
                json!([])
            } else {
                Value::Null
            });
        };
        let expression = inspect::expression_at(program, file, offset);
        let (target, span) = target_at(program, file, offset, &tokens, expression);
        if matches!(method, "textDocument/prepareRename" | "textDocument/rename") {
            if !analysis.syntax_errors.is_empty() {
                return Ok(Value::Null);
            }
            let replacement = if method == "textDocument/rename" {
                let new = params["newName"].as_str().ok_or(bad_params)?;
                if !lexer::is_identifier(new) || !crate::checked::binds_local(new) {
                    return Ok(Value::Null);
                }
                Some(new)
            } else {
                None
            };
            let Some(inspect::SourceTarget::Local(decl, name)) = target else {
                return Ok(self
                    .rename(&path, analysis, target.as_ref(), offset, replacement)
                    .unwrap_or(Value::Null));
            };
            let Some(spans) = local_rename_spans(program, &tokens, decl, &name, replacement) else {
                return Ok(Value::Null);
            };
            let Some(selection) = spans.iter().find(|s| (s.start..s.end).contains(&offset)) else {
                return Ok(Value::Null);
            };
            let Some(new) = replacement else {
                return Ok(span_range(source, *selection));
            };
            return Ok(self
                .rename_local(analysis, source, decl, &spans, &name, new)
                .unwrap_or(Value::Null));
        }
        if method == "textDocument/definition" {
            let location = target.and_then(|target| {
                let (name, span) = target.site(program)?;
                let source = analysis.sources.try_get(span.file)?;
                // Bundled sources have no editor-openable file URI.
                if source.bundled {
                    return None;
                }
                let tokens = lexer::lex(&source.text, span.file).unwrap_or_default();
                let name = name_span(&tokens, span, name).unwrap_or(span);
                Some(json!({"uri": self.uri(source), "range": span_range(source, name)}))
            });
            return Ok(location.unwrap_or(Value::Null));
        }
        if method == "textDocument/references" {
            let include_declaration = params["context"]["includeDeclaration"]
                .as_bool()
                .unwrap_or(false);
            let Some(target) = target else {
                return Ok(json!([]));
            };
            let Some(key) = target_identity(&analysis.sources, program, &target) else {
                return Ok(json!([]));
            };
            return Ok(self.references(&key, include_declaration));
        }
        let details = target.and_then(|target| target.details(program, file));
        Ok(hover(
            program,
            &analysis.sources,
            source,
            expression,
            details.as_ref(),
            span,
        ))
    }

    fn references(&self, key: &TargetKey, include_declaration: bool) -> Value {
        let mut found: BTreeMap<(String, usize, usize, usize, usize), Value> = BTreeMap::new();
        let mut insert = |source: &Source, span: Span| {
            let uri = self.uri(source);
            let (sl, sc) = source.utf16_position(span.start);
            let (el, ec) = source.utf16_position(span.end);
            found.entry((uri.clone(), sl, sc, el, ec)).or_insert_with(|| {
                json!({"uri": uri, "range": {"start": position(sl, sc), "end": position(el, ec)}})
            });
        };
        if include_declaration {
            for analysis in self.db.snapshot().selections() {
                if let Some(file) = analysis.sources.find(&key.path) {
                    let source = analysis.sources.get(file);
                    if source.bundled {
                        continue;
                    }
                    let decl_span = Span {
                        file,
                        start: key.start,
                        end: key.end,
                    };
                    let tokens = lexer::lex(&source.text, file).unwrap_or_default();
                    let span = if key.name.is_empty() {
                        decl_span
                    } else {
                        name_span(&tokens, decl_span, &key.name).unwrap_or(decl_span)
                    };
                    insert(source, span);
                    break;
                }
            }
        }
        for analysis in self.db.snapshot().selections() {
            let Some(program) = analysis.navigation() else {
                continue;
            };
            let mut lexed: BTreeMap<FileId, Vec<Token>> = BTreeMap::new();
            for reference in &program.source_index.references {
                if target_identity(&analysis.sources, program, &reference.target).as_ref()
                    != Some(key)
                {
                    continue;
                }
                let Some(source) = analysis.sources.try_get(reference.span.file) else {
                    continue;
                };
                if source.bundled {
                    continue;
                }
                let span = match &reference.spelling {
                    Some(name) => {
                        let tokens = lexed.entry(reference.span.file).or_insert_with(|| {
                            lexer::lex(&source.text, reference.span.file).unwrap_or_default()
                        });
                        if matches!(reference.target, inspect::SourceTarget::StructField(..)) {
                            let start =
                                tokens.partition_point(|t| t.span.start < reference.span.start);
                            let end = tokens.partition_point(|t| t.span.start < reference.span.end);
                            tokens
                                .get(start..end)
                                .and_then(|slice| rename::field_name(slice, name))
                                .map(|t| t.span)
                                .or_else(|| name_span(tokens, reference.span, name))
                                .unwrap_or(reference.span)
                        } else {
                            name_span(tokens, reference.span, name).unwrap_or(reference.span)
                        }
                    }
                    None => reference.span,
                };
                insert(source, span);
            }
        }
        json!(found.into_values().collect::<Vec<_>>())
    }
}

/// Only plain let/var bindings. Within one checked file the local's span and
/// name identify it directly; never turn a navigation fallback into an edit.
fn local_rename_spans(
    program: &CheckedProgram,
    tokens: &[Token],
    decl: Span,
    name: &str,
    replacement: Option<&str>,
) -> Option<Vec<Span>> {
    let owner = program
        .functions
        .iter()
        .map(|f| f.span)
        .chain(program.tests.iter().map(|t| t.span))
        .find(|s| s.file == decl.file && s.start <= decl.start && decl.end <= s.end)?;
    let index = tokens.partition_point(|t| t.span.start < decl.start);
    if !matches!(
        tokens.get(index.checked_sub(1)?)?.kind,
        Kind::Keyword("let" | "var")
    ) {
        return None;
    }
    let mut sites = BTreeMap::from([(decl.start, decl)]);
    for reference in &program.source_index.references {
        if let inspect::SourceTarget::Local(span, spelling) = &reference.target
            && *span == decl
            && spelling == name
        {
            sites.insert(reference.span.start, reference.span);
        }
    }
    // Require complete coverage. An unindexed use or a second binding with
    // the same spelling makes this conservative first slice unavailable.
    // A fresh name throughout the owner cannot capture or shadow another use.
    let mut edits = Vec::new();
    let mut pending: Vec<_> = tokens_in(tokens, owner).collect();
    while let Some(token) = pending.pop() {
        match &token.kind {
            Kind::Interpolated(parts) => {
                for part in parts {
                    if let lexer::Fragment::Expression(inner) = part {
                        pending.extend(inner);
                    }
                }
            }
            Kind::Ident(id) if id == name => {
                if !sites.contains_key(&token.span.start) {
                    // A projection or explicit field label isn't a local use.
                    let i = tokens.partition_point(|t| t.span.start < token.span.start);
                    if tokens.get(i).is_some_and(|t| t.span == token.span)
                        && (i > 0 && tokens[i - 1].kind == Kind::Symbol(".")
                            || tokens
                                .get(i + 1)
                                .is_some_and(|t| t.kind == Kind::Symbol(":")))
                    {
                        continue;
                    }
                    return None;
                }
                if sites.remove(&token.span.start)? != token.span {
                    return None;
                }
                edits.push(token.span);
            }
            Kind::Ident(id) if Some(id.as_str()) == replacement => return None,
            _ => {}
        }
    }
    edits.sort_by_key(|s| s.start);
    sites.is_empty().then_some(edits)
}

#[derive(Clone, PartialEq, Eq)]
struct TargetKey {
    path: PathBuf,
    start: u32,
    end: u32,
    name: String,
}

fn target_identity(
    sources: &SourceMap,
    program: &CheckedProgram,
    target: &inspect::SourceTarget,
) -> Option<TargetKey> {
    let (name, span) = target.site(program)?;
    let source = sources.try_get(span.file)?;
    if source.bundled {
        return None;
    }
    Some(TargetKey {
        path: source.path.clone(),
        start: span.start,
        end: span.end,
        name: name.to_owned(),
    })
}

/// Byte offset of a UTF-16 `(line, character)` position in `text`, or
/// `None` when the position is outside the text or splits a surrogate
/// pair or a line terminator.
fn edit_offset(text: &str, line: usize, character: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut start = 0;
    for _ in 0..line {
        let mut i = start;
        while i < bytes.len() && bytes[i] != b'\n' && bytes[i] != b'\r' {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        start = if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            i + 2
        } else {
            i + 1
        };
    }
    let mut end = start;
    while end < bytes.len() && bytes[end] != b'\n' && bytes[end] != b'\r' {
        end += 1;
    }
    let line_text = &text[start..end];
    let mut units = 0;
    for (index, ch) in line_text.char_indices() {
        if units == character {
            return Some(start + index);
        }
        units += ch.len_utf16();
        if units > character {
            return None;
        }
    }
    (units == character).then_some(start + line_text.len())
}

fn diagnostics(uri: &str, version: Option<i64>, items: &[Value]) -> Value {
    let mut params = json!({"uri": uri, "diagnostics": items});
    if let Some(version) = version {
        params["version"] = json!(version);
    }
    json!({"jsonrpc": "2.0", "method": "textDocument/publishDiagnostics", "params": params})
}

fn position(line: usize, character: usize) -> Value {
    json!({"line": line, "character": character})
}

fn span_range(source: &Source, span: Span) -> Value {
    let (line, character) = source.utf16_position(span.start);
    let (end_line, end_character) = source.utf16_position(span.end);
    json!({"start": position(line, character), "end": position(end_line, end_character)})
}

fn name_span(tokens: &[Token], span: Span, name: &str) -> Option<Span> {
    tokens_in(tokens, span).find_map(|token| token_name(token, name).then_some(token.span))
}

fn tokens_in(tokens: &[Token], span: Span) -> impl Iterator<Item = &Token> {
    tokens[tokens.partition_point(|t| t.span.start < span.start)..]
        .iter()
        .take_while(move |t| t.span.start < span.end)
}

fn token_name(token: &Token, name: &str) -> bool {
    match &token.kind {
        Kind::Ident(spelling) | Kind::Literal(lexer::Literal::Text(spelling)) => spelling == name,
        Kind::Keyword(spelling) => *spelling == name,
        _ => false,
    }
}

fn target_at(
    program: &CheckedProgram,
    file: FileId,
    offset: u32,
    tokens: &[Token],
    expression: Option<&crate::checked::InspectedExpr>,
) -> (Option<inspect::SourceTarget>, Option<Span>) {
    use inspect::SourceTarget;
    let contains = |span: Span| span.file == file && (span.start..span.end).contains(&offset);
    let reference = program
        .source_index
        .references
        .iter()
        .filter(|r| contains(r.span))
        .filter_map(|r| {
            let token = match &r.spelling {
                Some(name) => {
                    tokens_in(tokens, r.span)
                        .find(|t| contains(t.span) && token_name(t, name))?
                        .span
                }
                None => r.span,
            };
            Some((&r.target, token, r.span.end - r.span.start))
        })
        .min_by_key(|(_, span, original_len)| (span.end - span.start, *original_len));
    if let Some((target, span, _)) = reference {
        return (Some(target.clone()), Some(span));
    }
    if let Some(expr) = expression {
        return (expr.target.clone(), Some(expr.span));
    }
    let mut declarations: Vec<_> = inspect::symbols(program, file)
        .into_iter()
        .filter_map(|s| s.target)
        .collect();
    for (i, function) in program
        .functions
        .iter()
        .enumerate()
        .filter(|(_, f)| !f.is_builtin && f.span.file == file && contains(f.span))
    {
        declarations.push(SourceTarget::Declaration(Declaration::Function(FnId(i))));
        declarations.extend(
            function
                .locals
                .iter()
                .filter(|l| contains(l.span))
                .map(|l| SourceTarget::Local(l.span, l.name.clone())),
        );
    }
    for (i, tr) in program
        .traits
        .iter()
        .enumerate()
        .filter(|(_, t)| contains(t.span))
    {
        declarations.extend(
            tr.methods
                .iter()
                .enumerate()
                .map(|(index, _)| SourceTarget::TraitMethod(TraitId(i), index)),
        );
    }
    for (i, st) in program
        .structs
        .iter()
        .enumerate()
        .filter(|(_, s)| contains(s.span))
    {
        declarations.extend(
            st.fields
                .iter()
                .enumerate()
                .map(|(index, _)| SourceTarget::StructField(crate::checked::StructId(i), index)),
        );
        declarations.extend(st.regions.iter().enumerate().map(|(index, _)| {
            SourceTarget::Region(crate::checked::RegionId(crate::checked::StructId(i), index))
        }));
    }
    for (i, en) in program
        .enums
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_builtin && contains(e.span))
    {
        declarations.extend(
            en.variants
                .iter()
                .enumerate()
                .map(|(index, _)| SourceTarget::EnumVariant(crate::checked::EnumId(i), index)),
        );
    }
    for test in program.tests.iter().filter(|test| contains(test.span)) {
        declarations.extend(
            test.locals
                .iter()
                .filter(|l| contains(l.span))
                .map(|l| SourceTarget::Local(l.span, l.name.clone())),
        );
    }
    for declaration in declarations {
        if let Some((name, span)) = declaration.site(program)
            && contains(span)
            && let Some(selection) = name_span(tokens, span, name).filter(|span| contains(*span))
        {
            return (Some(declaration), Some(selection));
        }
    }
    (None, None)
}

fn hover(
    program: &CheckedProgram,
    sources: &SourceMap,
    source: &Source,
    expression: Option<&crate::checked::InspectedExpr>,
    details: Option<&Value>,
    span: Option<Span>,
) -> Value {
    let mut lines = Vec::new();
    if let Some(details) = details {
        if let Some(sig) = details["signature"]
            .as_str()
            .or_else(|| details["name"].as_str())
        {
            lines.push(sig.to_owned());
        }
        for flag in ["may_suspend", "portable"] {
            if let Some(value) = details[flag].as_bool() {
                lines.push(format!("{flag}: {value}"));
            }
        }
        if let Some(regions) = details["regions"].as_array().filter(|r| !r.is_empty()) {
            lines.push(format!(
                "regions: {}",
                regions
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    if let Some(expr) = expression {
        let value = inspect::operation(program, expr, sources, inspect::Format::Json);
        let ty = value["type"].as_str().unwrap_or_default();
        let mut line = format!("type: {ty}");
        if let Some(from) = value["from"].as_array().filter(|from| !from.is_empty()) {
            line.push_str(&format!(
                " from {}",
                from.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return Value::Null;
    }
    json!({"contents": {"kind": "plaintext", "value": lines.join("\n")}, "range": span.map(|span| span_range(source, span))})
}

fn format_document(path: PathBuf, text: String) -> Option<Value> {
    let mut sources = SourceMap::default();
    let file = sources.add(path, None, text).ok()?;
    let source = sources.get(file);
    let formatted = syntax::format(&source.text, file).ok()?;
    if formatted == source.text {
        return Some(json!([]));
    }
    let whole = Span {
        file,
        start: 0,
        end: source.text.len() as u32,
    };
    Some(json!([{"range": span_range(source, whole), "newText": formatted}]))
}

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    file_path(uri).filter(|path| path.extension().is_some_and(|ext| ext == "vro"))
}

fn file_path(uri: &str) -> Option<PathBuf> {
    let mut uri = uri.strip_prefix("file://")?;
    if !uri.starts_with('/') {
        uri = uri.strip_prefix("localhost")?;
        if !uri.starts_with('/') {
            return None;
        }
    }
    let mut decoded = Vec::new();
    let mut bytes = uri.bytes();
    while let Some(byte) = bytes.next() {
        decoded.push(match byte {
            b'%' => {
                ((bytes.next()? as char).to_digit(16)? * 16
                    + (bytes.next()? as char).to_digit(16)?) as u8
            }
            b'#' | b'?' => return None,
            _ => byte,
        });
    }
    let path = String::from_utf8(decoded).ok()?;
    #[cfg(windows)]
    let path = path.strip_prefix('/').unwrap_or(&path);
    let path = Path::new(&path);
    if !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0) {
        return None;
    }
    // A delete/rename notification may arrive after the directory vanished.
    path.ancestors().find_map(|base| {
        let real = base.canonicalize().ok()?;
        if base == path {
            Some(real)
        } else {
            Some(real.join(path.strip_prefix(base).ok()?))
        }
    })
}

fn path_to_uri(path: &Path) -> String {
    path_to_uri_with_scheme(path, "file")
}

fn path_to_uri_with_scheme(path: &Path, scheme: &str) -> String {
    let path = path.to_string_lossy();
    #[cfg(windows)]
    let path = path
        .strip_prefix(r"\\?\")
        .unwrap_or(&path)
        .replace('\\', "/");
    let mut uri = format!("{scheme}://");
    if !path.starts_with('/') {
        uri.push('/');
    }
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/' | b':') {
            uri.push(char::from(byte));
        } else {
            use std::fmt::Write;
            write!(uri, "%{byte:02X}").unwrap();
        }
    }
    uri
}
