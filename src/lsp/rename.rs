//! Build edits from checked identities, then verify the edited package before
//! returning them. File and declaration IDs are local to a particular check.
use super::*;
use crate::checked::FunctionBoundary;
use inspect::SourceTarget;

type Sites = BTreeMap<PathBuf, BTreeMap<u32, Span>>;

impl Server<'_> {
    pub(super) fn rename_local(
        &self,
        analysis: &Analysis,
        source: &Source,
        decl: Span,
        spans: &[Span],
        name: &str,
        new: &str,
    ) -> Option<Value> {
        if new == name {
            return None;
        }
        let tokens = identifiers(&source.text, decl.file);
        let mut edits = Vec::new();
        let mut text = String::new();
        let mut expected = BTreeSet::new();
        let mut last = 0;
        for &span in spans {
            text.push_str(source.text.get(last..span.start as usize)?);
            let mut replacement = String::new();
            if analysis.record_names.contains(&(span.file, span.start)) {
                let i = tokens.partition_point(|t| t.span.start < span.start);
                if tokens.get(i.checked_sub(1)?)?.kind != Kind::Symbol(":") {
                    replacement = format!("{name}: ");
                }
            }
            if span != decl {
                expected.insert(u32::try_from(text.len() + replacement.len()).ok()?);
            }
            replacement.push_str(new);
            text.push_str(&replacement);
            last = span.end as usize;
            edits.push(json!({"range":span_range(source,span), "newText":replacement}));
        }
        text.push_str(&source.text[last..]);
        let mut overlay = self.db.overlays().clone();
        overlay.insert(source.path.clone(), text);
        let verified = self.db.check_speculative(&source.path, &overlay);
        let program = verified.checked.ok()?;
        let file = verified.sources.find(&source.path)?;
        let actual: BTreeSet<_> = program
            .source_index
            .references
            .iter()
            .filter_map(|r| {
                if let SourceTarget::Local(site, spelling) = &r.target
                    && site.file == file
                    && site.start == decl.start
                    && spelling == new
                {
                    Some(r.span.start)
                } else {
                    None
                }
            })
            .collect();
        (expected == actual).then(|| json!({"changes": {(self.uri(source)): edits}}))
    }

    pub(super) fn rename(
        &self,
        path: &Path,
        analysis: &Analysis,
        target: Option<&SourceTarget>,
        offset: u32,
        replacement: Option<&str>,
    ) -> Option<Value> {
        let program = analysis.checked.as_ref().ok()?;
        let target = target?;
        let key = target_identity(&analysis.sources, program, target)?;
        let mut graph = self
            .db
            .load(path, self.db.overlays(), &mut SourceMap::default(), None)
            .ok()?;
        let (_, decl) = target.site(program)?;
        let module = program
            .modules
            .iter()
            .find(|m| m.files.contains(&decl.file))?;
        if module.package_id != graph.root {
            return None;
        }
        match *target {
            SourceTarget::StructField(id, _) => {
                if program.structs[id.0]
                    .fields
                    .iter()
                    .any(|f| Some(f.name.as_str()) == replacement)
                {
                    return None;
                }
            }
            SourceTarget::Declaration(d) => {
                if let Declaration::Function(id) = d {
                    let f = &program.functions[id.0];
                    if f.is_builtin
                        || f.inherent_on.is_some()
                        || f.impl_trait.is_some()
                        || !matches!(
                            f.boundary,
                            FunctionBoundary::Safe | FunctionBoundary::Unsafe
                        )
                        || f.name == "main"
                        || replacement == Some("main")
                    {
                        return None;
                    }
                }
                if !program.source_index.declarations.iter().any(|&d| {
                    SourceTarget::Declaration(d)
                        .site(program)
                        .is_some_and(|(_, s)| s == decl)
                }) {
                    return None;
                }
            }
            _ => return None,
        }
        if replacement.is_some_and(|new| new == key.name) {
            return None;
        }
        // Edits are package-local. Decline rather than leaving an open
        // downstream package with broken imports or silently rebound uses.
        let mut dependents = BTreeSet::new();
        for path in self.documents.keys() {
            let Some(SelectionKey::Module { package, module }) = self.db.snapshot().key(path)
            else {
                continue;
            };
            let consumer = self.analysis(path);
            if *package != graph.root
                && consumer.inputs.manifests.contains(&graph.root)
                && dependents.insert(module)
                && has_external_use(consumer, &key, &graph.root_package().root)?
            {
                return None;
            }
        }
        // The defining module alone cannot see reverse dependencies. Use the
        // package's test selection, including unopened callers and overlays.
        graph.selected = graph.root_package().modules.keys().cloned().collect();
        let (sources, sites) = occurrences(&self.db, &graph, self.db.overlays(), &key)?;
        let selection = sites
            .get(path)?
            .values()
            .find(|s| (s.start..s.end).contains(&offset))?;
        let Some(new) = replacement else {
            return Some(span_range(sources.get(selection.file), *selection));
        };
        let mut overlays = self.db.overlays().clone();
        let mut changes = BTreeMap::new();
        let mut expected = BTreeMap::new();
        let mut renamed = TargetKey {
            name: new.into(),
            ..key.clone()
        };
        for (file, spans) in &sites {
            let source = sources.get(sources.find(file)?);
            let mut text = String::new();
            let mut edits = Vec::new();
            let mut starts = Vec::new();
            let mut last = 0;
            for span in spans.values() {
                text.push_str(source.text.get(last..span.start as usize)?);
                starts.push(u32::try_from(text.len()).ok()?);
                text.push_str(new);
                last = span.end as usize;
                edits.push(json!({"range":span_range(source,*span), "newText":new}));
            }
            text.push_str(&source.text[last..]);
            if *file == key.path {
                let shift = |pos| {
                    let count = spans.range(..pos).count();
                    u32::try_from(pos as usize - count * key.name.len() + count * new.len()).ok()
                };
                renamed.start = shift(key.start)?;
                renamed.end = shift(key.end)?;
            }
            changes.insert(self.uri(source), edits);
            overlays.insert(file.clone(), text);
            expected.insert(file.clone(), starts);
        }
        // A successful type check alone wouldn't catch capture by a different
        // declaration of the same type, or a wildcard import gaining new uses.
        let (_, verified) = occurrences(&self.db, &graph, &overlays, &renamed)?;
        if verified.len() != expected.len()
            || verified.iter().any(|(file, spans)| {
                expected
                    .get(file)
                    .is_none_or(|starts| spans.keys().ne(starts))
            })
        {
            return None;
        }
        // A previously unused export can also introduce a collision or
        // capture an existing name through a consumer's wildcard import.
        for module in dependents {
            let consumer = self.db.check_speculative(module, &overlays);
            if has_external_use(&consumer, &renamed, &graph.root_package().root)? {
                return None;
            }
        }
        Some(json!({"changes":changes}))
    }
}

fn has_external_use(analysis: &Analysis, key: &TargetKey, root: &Path) -> Option<bool> {
    let program = analysis.checked.as_ref().ok()?;
    Some(program.source_index.references.iter().any(|reference| {
        analysis
            .sources
            .try_get(reference.span.file)
            .is_some_and(|source| !source.path.starts_with(root))
            && target_identity(&analysis.sources, program, &reference.target).as_ref() == Some(key)
    }))
}

fn occurrences(
    db: &CompilerDb<'_>,
    graph: &PackageGraph,
    overlays: &Overlay,
    key: &TargetKey,
) -> Option<(SourceMap, Sites)> {
    let verified = db.check_graph(graph, overlays);
    let sources = verified.sources;
    let hir = verified.hir?;
    let program = verified.checked.ok()?;
    let file = sources.find(&key.path)?;
    let declaration = Span {
        file,
        start: key.start,
        end: key.end,
    };
    // Don't trust byte offsets alone if the package changed on disk between
    // the editor check and this request (or the verified edit changed binding).
    if !program
        .source_index
        .declarations
        .iter()
        .copied()
        .map(SourceTarget::Declaration)
        .chain(program.structs.iter().enumerate().flat_map(|(i, s)| {
            (0..s.fields.len())
                .map(move |f| SourceTarget::StructField(crate::checked::StructId(i), f))
        }))
        .any(|target| target.site(&program) == Some((key.name.as_str(), declaration)))
    {
        return None;
    }
    let mut lexed = BTreeMap::new();
    let mut sites = Sites::new();
    let mut add = |span: Span, field: bool| {
        let source = sources.try_get(span.file)?;
        if hir.modules[&hir.files.get(&span.file)?.module].package != graph.root {
            return None;
        }
        let tokens = lexed
            .entry(span.file)
            .or_insert_with(|| identifiers(&source.text, span.file));
        let start = tokens.partition_point(|t| t.span.start < span.start);
        let end = tokens.partition_point(|t| t.span.start < span.end);
        let slice = tokens.get(start..end)?;
        let token = if field {
            field_name(slice, &key.name)?
        } else {
            let mut matching = slice
                .iter()
                .filter(|t| matches!(&t.kind, Kind::Ident(name) if name == &key.name));
            let first = matching.next()?;
            if span != declaration && matching.next().is_some() {
                return None;
            }
            first
        };
        sites
            .entry(source.path.clone())
            .or_default()
            .insert(token.span.start, token.span);
        Some(())
    };
    add(declaration, false)?;
    for reference in &program.source_index.references {
        if !reference
            .target
            .site(&program)
            .is_some_and(|(name, span)| name == key.name && span == declaration)
        {
            continue;
        }
        let source = sources.try_get(reference.span.file)?;
        let spelling = reference.spelling.as_deref().or_else(|| {
            source
                .text
                .get(reference.span.start as usize..reference.span.end as usize)
        })?;
        // Preserve explicit aliases and uses of those aliases.
        if spelling != key.name {
            continue;
        }
        add(
            reference.span,
            matches!(reference.target, SourceTarget::StructField(..)),
        )?;
    }
    if graph.root_package().include_tests {
        // Production references can resolve differently when test-only declarations
        // shadow wildcard imports. Compare the exact sites on both sides of the edit.
        let host = CompilerHost::default();
        let compile = host.database(SelectionMode::Compile);
        let mut production = compile
            .load(
                &graph.root_package().root,
                overlays,
                &mut SourceMap::default(),
                None,
            )
            .ok()?;
        production.selected = production.root_package().modules.keys().cloned().collect();
        let files: BTreeSet<_> = production
            .root_package()
            .modules
            .values()
            .flatten()
            .collect();
        let mut shared = sites.clone();
        shared.retain(|path, spans| {
            if !files.contains(path) {
                return false;
            }
            spans.retain(|_, span| {
                !program.tests.iter().any(|test| {
                    test.span.file == span.file
                        && test.span.start <= span.start
                        && span.end <= test.span.end
                })
            });
            !spans.is_empty()
        });
        if files.contains(&key.path) {
            let (_, actual) = occurrences(&compile, &production, overlays, key)?;
            if shared.len() != actual.len()
                || shared.iter().any(|(file, spans)| {
                    actual
                        .get(file)
                        .is_none_or(|others| spans.keys().ne(others.keys()))
                })
            {
                return None;
            }
        } else if !shared.is_empty() {
            return None;
        }
    }
    Some((sources, sites))
}

// Field references cover a whole projection, literal, pattern or region.
// Select only its own label, not a same-named local in the value, or a
// nested record's label. Shorthand also binds a local: decline that edit.
pub(super) fn field_name<'a>(tokens: &'a [Token], name: &str) -> Option<&'a Token> {
    let matches = |token: &Token| matches!(&token.kind,Kind::Ident(id) if id == name);
    if let [.., dot, last] = tokens
        && dot.kind == Kind::Symbol(".")
        && matches(last)
    {
        return Some(last);
    }
    if let [only] = tokens
        && matches(only)
    {
        return Some(only);
    }
    let region = tokens.iter().any(|t| token_name(t, "region"));
    let mut depth = 0;
    let mut found = None;
    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            Kind::Symbol("{" | "(" | "[") => depth += 1,
            Kind::Symbol("}" | ")" | "]") => depth -= 1,
            _ => {}
        }
        if depth == 1
            && matches(token)
            && (region
                || tokens
                    .get(i + 1)
                    .is_some_and(|t| t.kind == Kind::Symbol(":")))
        {
            if found.is_some() {
                return None;
            }
            found = Some(token);
        }
    }
    found
}

fn identifiers(text: &str, file: FileId) -> Vec<Token> {
    fn flatten(tokens: Vec<Token>, out: &mut Vec<Token>) {
        for token in tokens {
            match token.kind {
                Kind::Interpolated(parts) => {
                    for part in parts {
                        if let lexer::Fragment::Expression(inner) = part {
                            flatten(inner, out);
                        }
                    }
                }
                Kind::Newline | Kind::Eof => {}
                _ => out.push(token),
            }
        }
    }
    let mut tokens = Vec::new();
    flatten(lexer::lex(text, file).unwrap_or_default(), &mut tokens);
    tokens
}
