//! Compact resolved names for editor queries, without retaining parsed bodies.
use super::*;
use crate::diag::Span;
use hir::Binding;
use syntax::ast::DeclKind;

#[derive(Clone, Copy)]
pub(crate) enum ItemKind {
    Function,
    Struct,
    Enum,
    Const,
    Interface,
    Type,
}

#[derive(Clone)]
pub(crate) enum Name {
    Module(PathBuf),
    Standard(Vec<String>),
    Item(Span, ItemKind),
}

pub(crate) type Names = BTreeMap<String, Name>;

#[derive(Default)]
pub struct Scope {
    module: Names,
    imports: BTreeMap<FileId, Names>,
    blocks: BTreeMap<FileId, Vec<(std::ops::Range<u32>, Names)>>,
    pub(crate) exports: BTreeMap<PathBuf, Names>,
}

impl Scope {
    // Keep name resolution, not a second copy of all parsed function bodies.
    pub fn new(hir: &hir::Program, selected: &[PathBuf]) -> Self {
        let mut scope = Self::default();
        let binding = |b: &Binding| match b {
            Binding::Module(path) => Name::Module(path.clone()),
            Binding::Standard(parts) => Name::Standard(parts.clone()),
            Binding::Declaration(id) => {
                let d = hir.declaration(*id);
                Name::Item(
                    d.span,
                    match d.kind {
                        DeclKind::Function(_) => ItemKind::Function,
                        DeclKind::Struct { .. } => ItemKind::Struct,
                        DeclKind::Enum { .. } => ItemKind::Enum,
                        DeclKind::Const { .. } => ItemKind::Const,
                        DeclKind::Trait { .. } => ItemKind::Interface,
                        _ => ItemKind::Type,
                    },
                )
            }
        };
        let exports = || {
            hir.modules
                .values()
                .flat_map(|m| m.exports.keys())
                .collect::<BTreeSet<_>>()
        };
        let wildcard_names = std::cell::LazyCell::new(exports);
        for (path, module) in &hir.modules {
            let mut public: Names = module
                .exports
                .iter()
                .map(|(name, b)| (name.clone(), binding(b)))
                .collect();
            let site = Span {
                file: module.files.first().copied().unwrap_or(FileId(0)),
                start: 0,
                end: 0,
            };
            if !module.wildcards.is_empty() {
                for &name in wildcard_names.iter() {
                    if let Ok(Some(b)) = hir.public_member(path, name, site) {
                        public.insert(name.clone(), binding(&b));
                    }
                }
            }
            if selected.contains(path) {
                scope.module.clone_from(&public);
                for (name, id) in &module.declarations {
                    scope
                        .module
                        .insert(name.clone(), binding(&Binding::Declaration(*id)));
                }
                for &file in &module.files {
                    let source = &hir.files[&file];
                    let mut imports: Names = source
                        .imports
                        .iter()
                        .map(|(n, b)| (n.clone(), binding(b)))
                        .collect();
                    if !source.wildcards.is_empty() {
                        for &name in wildcard_names.iter() {
                            if let Ok(Some(b)) = hir.lookup(file, name, site) {
                                imports.insert(name.clone(), binding(&b));
                            }
                        }
                    }
                    scope.imports.insert(file, imports);
                    for (range, local) in source.block_imports() {
                        let mut names: Names = local
                            .bindings
                            .iter()
                            .map(|(n, b)| (n.clone(), binding(b)))
                            .collect();
                        if local.wildcard.is_some() {
                            let at = Span {
                                file,
                                start: range.start,
                                end: range.start,
                            };
                            for &name in wildcard_names.iter() {
                                if let Ok(Some(b)) = hir.lookup(file, name, at) {
                                    names.insert(name.clone(), binding(&b));
                                }
                            }
                        }
                        scope.blocks.entry(file).or_default().push((range, names));
                    }
                }
            }
            scope.exports.insert(path.clone(), public);
        }
        scope
    }

    pub(crate) fn names(&self, file: FileId, offset: u32) -> Names {
        let mut names = self.module.clone();
        if let Some(imports) = self.imports.get(&file) {
            names.extend(imports.clone());
        }
        for (range, bindings) in self.blocks.get(&file).into_iter().flatten() {
            if range.contains(&offset) {
                names.extend(bindings.clone());
            }
        }
        names
    }
}
