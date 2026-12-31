//! Request-local reverse lookup. Checking a consumer here must not turn it
//! into a diagnostic producer or add work to the next document edit.
use super::*;

impl Server<'_> {
    pub(super) fn search(
        &self,
        path: &Path,
        consumers: bool,
        skipped: &mut BTreeSet<PathBuf>,
        mut visit: impl FnMut(&Analysis, &CheckedProgram),
    ) {
        let host = CompilerHost::default();
        let compile = host.database(SelectionMode::Compile);
        let Some(owner) = pkg::enclosing_manifest(path) else {
            let analysis = self.db.check_speculative(path, self.db.overlays());
            if let Ok(program) = &analysis.checked {
                visit(&analysis, program);
            } else {
                skipped.insert(path.to_owned());
                let production = compile.check_speculative(path, self.db.overlays());
                if let Ok(program) = &production.checked {
                    visit(&production, program);
                }
            }
            return;
        };

        let mut manifests = if consumers {
            self.workspace_inputs().0
        } else {
            BTreeSet::new()
        };
        manifests.insert(owner.clone());
        for manifest in manifests {
            for mode in [Mode::Test, Mode::Compile] {
                let Ok(mut graph) = pkg::load_with_overlay(
                    manifest.parent().unwrap(),
                    None,
                    Some(&manifest),
                    Target::host(),
                    mode,
                    self.db.overlays(),
                ) else {
                    skipped.insert(manifest.clone());
                    continue;
                };
                let Some(package) = graph.packages.get(&owner) else {
                    break;
                };
                let module = path.parent().unwrap();
                if !package.modules.contains_key(path)
                    && !package
                        .modules
                        .get(module)
                        .is_some_and(|files| files.iter().any(|f| f == path))
                {
                    break;
                }
                graph.selected = if consumers {
                    graph.root_package().modules.keys().cloned().collect()
                } else {
                    vec![module.to_owned()]
                };
                let check = |graph: &PackageGraph| {
                    if mode == Mode::Test {
                        self.db.check_graph(graph, self.db.overlays())
                    } else {
                        compile.check_graph(graph, self.db.overlays())
                    }
                };
                let analysis = check(&graph);
                if let Ok(program) = &analysis.checked {
                    visit(&analysis, program);
                    // Test blocks alone introduce no bindings into production
                    // code. A test-only file can shadow a wildcard import.
                    if !graph.root_package().has_test_files() {
                        break;
                    }
                    continue;
                }
                // An unrelated broken module must not hide healthy callers.
                if graph.selected.len() == 1 {
                    skipped.insert(graph.selected[0].clone());
                    continue;
                }
                for module in std::mem::take(&mut graph.selected) {
                    graph.selected = vec![module];
                    let analysis = check(&graph);
                    if let Ok(program) = &analysis.checked {
                        visit(&analysis, program);
                    } else {
                        skipped.insert(graph.selected[0].clone());
                    }
                }
            }
        }
    }

    pub(super) fn references(
        &self,
        analysis: &Analysis,
        key: &TargetKey,
        include_declaration: bool,
        target: &inspect::SourceTarget,
        skipped: &mut BTreeSet<PathBuf>,
    ) -> Value {
        let mut found: BTreeMap<(String, usize, usize, usize, usize), Value> = BTreeMap::new();
        let mut insert = |source: &Source, span: Span| {
            let uri = self.uri(source);
            let (sl, sc) = source.utf16_position(span.start);
            let (el, ec) = source.utf16_position(span.end);
            found.entry((uri.clone(), sl, sc, el, ec)).or_insert_with(|| {
                json!({"uri": uri, "range": {"start": position(sl, sc), "end": position(el, ec)}})
            });
        };
        if include_declaration && let Some(file) = analysis.sources.find(&key.path) {
            let source = analysis.sources.get(file);
            let decl = Span {
                file,
                start: key.start,
                end: key.end,
            };
            let tokens = lexer::lex(&source.text, file).unwrap_or_default();
            insert(source, name_span(&tokens, decl, &key.name).unwrap_or(decl));
        }
        let mut collect = |analysis: &Analysis, program: &CheckedProgram| {
            let decl_span = analysis.sources.find(&key.path).map(|file| Span {
                file,
                start: key.start,
                end: key.end,
            });
            let mut lexed: BTreeMap<FileId, Vec<Token>> = BTreeMap::new();
            for reference in &program.source_index.references {
                // A module's first file can differ between test and production.
                let same = match (target, &reference.target) {
                    (inspect::SourceTarget::Module(a), inspect::SourceTarget::Module(b)) => a == b,
                    _ => reference
                        .target
                        .site(program)
                        .is_some_and(|(name, span)| name == key.name && Some(span) == decl_span),
                };
                if !same {
                    continue;
                }
                let Some(source) = analysis.sources.try_get(reference.span.file) else {
                    continue;
                };
                if source.bundled {
                    continue;
                }
                let span = match reference.spelling() {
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
        };
        let local = matches!(
            target,
            inspect::SourceTarget::Local(..) | inspect::SourceTarget::Test(_)
        );
        if (local || analysis.checked.is_err())
            && let Some(program) = analysis.navigation()
        {
            collect(analysis, program);
        }
        if !local {
            let path = match target {
                inspect::SourceTarget::Module(module) => module,
                _ => &key.path,
            };
            self.search(path, true, skipped, collect);
        }
        json!(found.into_values().collect::<Vec<_>>())
    }
}
