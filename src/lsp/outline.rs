//! Syntax-based outlines. Never use outline matches as semantic references.
use super::*;

struct Item {
    name: String,
    kind: u8,
    selection: Span,
    range: Span,
}

pub(super) fn tokens(text: &str, file: FileId) -> Vec<Token> {
    lexer::lex(text, file).unwrap_or_else(|_| {
        // Isolate lexical errors (e.g. unterminated literals) to their line.
        // Keep offsets in the current buffer, including CRLF and UTF-8.
        let mut result = Vec::new();
        let mut offset = 0;
        for line in text.split_inclusive('\n') {
            let line_tokens = lexer::lex(line, file).unwrap_or_else(|error| {
                let end = error.primary.map_or(0, |s| s.start as usize);
                lexer::lex(&line[..line.floor_char_boundary(end)], file).unwrap_or_default()
            });
            for mut token in line_tokens {
                if token.kind != Kind::Eof {
                    token.span.start += offset;
                    token.span.end += offset;
                    result.push(token);
                }
            }
            offset += line.len() as u32;
        }
        result
    })
}

pub(super) fn word(token: &Token) -> Option<&str> {
    match &token.kind {
        Kind::Ident(s) => Some(s),
        Kind::Keyword(s) => Some(s),
        _ => None,
    }
}

fn items(tree: &syntax::recovery::Recovery) -> Vec<Item> {
    use syntax::recovery::Parent;
    let mut items: Vec<_> = tree
        .symbols
        .iter()
        .map(|(name, kind, selection, range)| Item {
            name: name.clone(),
            kind: *kind,
            selection: *selection,
            range: *range,
        })
        .collect();
    for h in &tree.headers {
        let kind = match h.parent {
            Parent::Module => 12,
            Parent::Member(_) => 6,
            Parent::Uncertain => continue,
        };
        items.push(Item {
            name: h.name.clone(),
            kind,
            selection: h.selection,
            range: h.extent,
        });
    }
    items.sort_by_key(|item| item.range.start);
    items
}

impl Server<'_> {
    pub(super) fn source(&self, path: &Path) -> Option<SourceMap> {
        let text = self
            .db
            .overlays()
            .get(path)
            .cloned()
            .or_else(|| fs::read_to_string(path).ok())?;
        let mut sources = SourceMap::default();
        sources.add(path.to_owned(), None, text).ok()?;
        Some(sources)
    }

    pub(super) fn outline(&self, path: &Path) -> Value {
        let analysis = self.analysis(path);
        let Some(id) = analysis.sources.find(path) else {
            return json!([]);
        };
        let source = analysis.sources.get(id);
        let Some(tree) = analysis.recovery.get(&id) else {
            return json!([]);
        };
        let mut symbols = items(tree);
        // Navigation can supply rendered impl names even after syntax recovery.
        // Keep parentage and selection ranges from the current syntax.
        if let Some(program) = analysis.navigation() {
            let implementations: BTreeMap<_, _> = inspect::symbols(program, id)
                .into_iter()
                .filter(|s| s.kind == 3)
                .map(|s| (s.span.start, s.name))
                .collect();
            for symbol in &mut symbols {
                if symbol.kind == 3
                    && let Some(name) = implementations.get(&symbol.range.start)
                {
                    symbol.name.clone_from(name);
                }
            }
        }
        json!(
            symbols
                .into_iter()
                .map(|s| json!({"name":s.name, "kind":s.kind,
            "range":span_range(source,s.range), "selectionRange":span_range(source,s.selection)}))
                .collect::<Vec<_>>()
        )
    }

    pub(super) fn workspace_inputs(&self) -> (BTreeSet<PathBuf>, BTreeSet<PathBuf>) {
        let mut files = BTreeSet::new();
        let mut manifests = BTreeSet::new();
        // Discover once per package, not once per file or per keystroke in a
        // document. A workspace search doesn't add new diagnostic producers.
        for path in self.db.snapshot().paths().chain(&self.roots) {
            if let Some(manifest) = pkg::enclosing_manifest(path) {
                manifests.insert(manifest);
            } else if path.extension().is_some_and(|ext| ext == "vro") {
                files.insert(path.clone());
            }
        }
        // A workspace can contain several sibling or nested packages. Never
        // follow directory symlinks or descend into generated/cache trees.
        let mut pending: Vec<_> = self.roots.iter().cloned().collect();
        while let Some(dir) = pending.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name == "vero.toml" {
                    manifests.insert(entry.path());
                } else if !name.as_encoded_bytes().starts_with(b".")
                    && name != "target"
                    && name != "node_modules"
                    && entry.file_type().is_ok_and(|kind| kind.is_dir())
                {
                    pending.push(entry.path());
                }
            }
        }
        (manifests, files)
    }

    pub(super) fn workspace_symbols(&self, query: &str) -> Value {
        let (manifests, mut files) = self.workspace_inputs();
        for manifest in manifests {
            if let Ok(graph) = pkg::load_with_overlay(
                manifest.parent().unwrap(),
                None,
                Some(&manifest),
                Target::host(),
                Mode::Test,
                self.db.overlays(),
            ) {
                for package in graph.packages.values() {
                    files.extend(package.modules.values().flatten().cloned());
                }
            }
        }
        let query = query.to_lowercase();
        let mut symbols = Vec::new();
        for path in files {
            let Some(sources) = self.source(&path) else {
                continue;
            };
            let source = sources.get(FileId(0));
            let Ok((file, _)) = syntax::ast::File::parse_recovering(&source.text, FileId(0)) else {
                continue;
            };
            for item in items(&file.recovery) {
                if item.name.to_lowercase().contains(&query) {
                    symbols.push(json!({"name":item.name, "kind":item.kind,
                        "location":{"uri":self.uri(source),"range":span_range(source,item.selection)}}));
                }
            }
        }
        json!(symbols)
    }
}
