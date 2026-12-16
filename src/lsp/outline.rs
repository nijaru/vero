//! Syntax-only assistance. Never use outline matches as semantic references.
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

fn items(source: &Source) -> Vec<Item> {
    let tokens = tokens(&source.text, FileId(0));
    let mut items: Vec<Item> = Vec::new();
    let mut depth = 0usize;
    let mut container = false;
    let mut active: [Option<usize>; 2] = [None; 2];
    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            Kind::Symbol("{") => {
                depth += 1;
                continue;
            }
            Kind::Symbol("}") => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    container = false;
                }
            }
            _ => {}
        }
        if let Some(slot) = active.get_mut(depth)
            && let Some(index) = *slot
        {
            if matches!(token.kind, Kind::Newline | Kind::Eof) {
                *slot = None;
            } else {
                let item = &mut items[index];
                item.range.end = token.span.end.max(item.selection.end);
                if matches!(token.kind, Kind::Symbol("}" | ";")) {
                    *slot = None;
                }
            }
        }
        if depth != 0 && !(depth == 1 && container) {
            continue;
        }
        let Some(keyword) = word(token) else { continue };
        let kind = match keyword {
            "fn" | "accessor" if depth == 1 => 6,
            "fn" | "test" | "accessor" => 12,
            "struct" => 23,
            "enum" => 10,
            "trait" => 11,
            "impl" => 3,
            "const" => 14,
            "type" => 26,
            _ => continue,
        };
        let mut next = tokens[i + 1..].iter().peekable();
        let Some(mut name) = next.next() else {
            continue;
        };
        if keyword == "accessor"
            && token_name(name, "always")
            && next
                .peek()
                .is_some_and(|t| matches!(t.kind, Kind::Ident(_)))
        {
            name = next.next().unwrap();
        }
        let label = match (&name.kind, keyword) {
            (_, "impl") => {
                let end = next
                    .take_while(|t| !matches!(t.kind, Kind::Symbol("{") | Kind::Newline))
                    .last()
                    .unwrap_or(name);
                source.text[token.span.start as usize..end.span.end as usize]
                    .trim()
                    .to_owned()
            }
            (Kind::Literal(lexer::Literal::Text(s)), "test") => s.clone(),
            (Kind::Ident(s), _) if keyword != "test" => s.clone(),
            _ => continue,
        };
        if depth == 0 {
            container = matches!(keyword, "impl" | "trait");
        }
        active[depth] = Some(items.len());
        items.push(Item {
            name: label,
            kind,
            selection: name.span,
            range: token.span.join(name.span),
        });
    }
    items
}

impl Server<'_> {
    pub(super) fn source(&self, path: &Path) -> Option<SourceMap> {
        let text = self
            .overlays
            .get(path)
            .cloned()
            .or_else(|| fs::read_to_string(path).ok())?;
        let mut sources = SourceMap::default();
        sources.add(path.to_owned(), None, text).ok()?;
        Some(sources)
    }

    pub(super) fn outline(&self, path: &Path) -> Value {
        let Some(sources) = self.source(path) else {
            return json!([]);
        };
        let source = sources.get(FileId(0));
        json!(
            items(source)
                .into_iter()
                .map(|s| json!({"name":s.name, "kind":s.kind,
            "range":span_range(source,s.range), "selectionRange":span_range(source,s.selection)}))
                .collect::<Vec<_>>()
        )
    }

    pub(super) fn workspace_symbols(&self, query: &str) -> Value {
        let mut files = BTreeSet::new();
        let mut manifests = BTreeSet::new();
        // Discover once per package, not once per file or per keystroke in a
        // document. A workspace search doesn't add new diagnostic producers.
        for path in self.targets.keys().chain(&self.roots) {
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
        for manifest in manifests {
            if let Ok(graph) = pkg::load_with_overlay(
                manifest.parent().unwrap(),
                None,
                Some(&manifest),
                Target::host(),
                Mode::Test,
                &self.overlays,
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
            for item in items(source) {
                if item.name.to_lowercase().contains(&query) {
                    symbols.push(json!({"name":item.name, "kind":item.kind,
                        "location":{"uri":self.uri(source),"range":span_range(source,item.selection)}}));
                }
            }
        }
        json!(symbols)
    }
}
