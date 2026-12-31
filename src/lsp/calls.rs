//! Resolution supplies the callee. A trait call names its contract, not a
//! guessed implementation. Group repeated sites without exposing compiler IDs.
use super::*;
use inspect::SourceTarget;

impl Server<'_> {
    fn call_item(
        &self,
        analysis: &Analysis,
        program: &CheckedProgram,
        target: &SourceTarget,
        tokens: &mut BTreeMap<FileId, Vec<Token>>,
    ) -> Option<Value> {
        let (name, span) = target.site(program)?;
        let source = analysis.sources.try_get(span.file)?;
        if source.bundled {
            return None;
        }
        let (kind, detail) = match *target {
            SourceTarget::Declaration(Declaration::Function(id)) => {
                let label = inspect::function_name(program, id);
                if label == name {
                    (12, source.package.clone())
                } else {
                    (6, Some(label))
                }
            }
            SourceTarget::TraitMethod(id, _) => {
                (6, Some(format!("{}.{name}", program.traits[id.0].name)))
            }
            SourceTarget::Test(_) => (12, Some("test".into())),
            _ => return None,
        };
        let tokens = tokens
            .entry(span.file)
            .or_insert_with(|| lexer::lex(&source.text, span.file).unwrap_or_default());
        let selection = name_span(tokens, span, name)?;
        let mut item = json!({"name":name, "kind":kind, "uri":self.uri(source),
            "range":span_range(source, span), "selectionRange":span_range(source, selection)});
        if let Some(detail) = detail {
            item["detail"] = Value::String(detail);
        }
        Some(item)
    }

    pub(super) fn prepare_call(
        &self,
        analysis: &Analysis,
        target: Option<&SourceTarget>,
    ) -> Option<Value> {
        let program = analysis.checked.as_ref().ok()?;
        let item = self.call_item(analysis, program, target?, &mut BTreeMap::new())?;
        Some(Value::Array(vec![item]))
    }

    pub(super) fn calls(
        &self,
        item: &Value,
        incoming: bool,
        skipped: &mut BTreeSet<PathBuf>,
    ) -> Result<Value, (i32, &'static str)> {
        let invalid = (-32602, "Expected a Vero call hierarchy item");
        let path = item["uri"].as_str().and_then(uri_to_path).ok_or(invalid)?;
        let name = item["name"].as_str().ok_or(invalid)?;
        let mut groups = BTreeMap::new();
        self.search(&path, incoming, skipped, |analysis, program| {
            let Some(file) = analysis.sources.find(&path) else {
                return;
            };
            let source = analysis.sources.get(file);
            let mut tokens = BTreeMap::new();
            for (reference, caller) in inspect::calls(program) {
                let (subject, related) = if incoming {
                    (&reference.target, &caller)
                } else {
                    (&caller, &reference.target)
                };
                let Some((subject_name, span)) = subject.site(program) else {
                    continue;
                };
                // IDs are local to a selection. Revalidate the requested item
                // against the current declaration, including after edits.
                if span.file != file
                    || subject_name != name
                    || span_range(source, span) != item["range"]
                {
                    continue;
                }
                let Some(key) = target_identity(&analysis.sources, program, related) else {
                    continue;
                };
                let (_, ranges) = match groups.entry(key) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        let Some(item) = self.call_item(analysis, program, related, &mut tokens)
                        else {
                            continue;
                        };
                        entry.insert((item, BTreeMap::new()))
                    }
                };
                let site = reference.span;
                ranges
                    .entry((site.start, site.end))
                    .or_insert_with(|| span_range(analysis.sources.get(site.file), site));
            }
        });
        let endpoint = if incoming { "from" } else { "to" };
        Ok(Value::Array(groups.into_values().map(|(item, ranges)| {
            json!({(endpoint):item, "fromRanges":ranges.into_values().collect::<Vec<_>>()})
        }).collect()))
    }
}
