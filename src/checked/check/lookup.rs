use super::*;

// These constructors and scalar errors have no nominal declaration.
pub const PRELUDE_TYPES: &[&str] = &[
    "Option",
    "Result",
    "Array",
    "Range",
    "SliceError",
    "NumericError",
];

type PublicBindings = (Vec<(String, Binding)>, BTreeSet<String>);
type Entry = (&'static str, Declaration);

fn collections(b: Builtins) -> impl Iterator<Item = Entry> {
    use Declaration::*;
    [
        ("Control", Enum(b.control_enum)),
        ("Map", Map),
        ("Set", Struct(b.set_struct)),
        ("List", List),
        ("Mut", Mut),
        ("Box", Box),
        ("AllocationError", Enum(b.allocation_error_enum)),
        ("Cursor", Trait(b.cursor_trait)),
    ]
    .into_iter()
    .chain(
        [TableKind::Owned, TableKind::Shared, TableKind::Exclusive]
            .map(|kind| (kind.name(), Table(kind))),
    )
    .chain(pool::declarations(b))
}

pub(super) const OPS: &[Intrinsic] = {
    use Declaration::*;
    &[
        ("Ordering", |b| Enum(b.ordering_enum)),
        ("Equal", |b| Trait(b.equal_trait)),
        ("Hash", |b| Trait(b.hash_trait)),
        ("PartialOrder", |b| Trait(b.partial_order_trait)),
        ("TryClone", |b| Trait(b.try_clone_trait())),
        ("Order", |b| Trait(b.order_trait)),
        ("Clone", |b| Trait(b.clone_trait)),
    ]
};

// Also used while bootstrapping the checked bodies, before all IDs are final.
fn prelude(b: Builtins) -> impl Iterator<Item = Entry> {
    use Declaration::*;
    [
        ("Index", Index),
        ("Copy", Trait(b.copy_trait)),
        ("Real", Trait(b.real_trait)),
        ("Debug", Trait(b.debug_trait)),
        ("Diagnostic", Trait(b.diagnostic_trait)),
        ("Drop", Trait(b.drop_trait)),
        ("Arena", Arena),
        ("ArenaVal", ArenaVal),
        ("Storable", Trait(b.storable_trait)),
        ("Transfer", Trait(b.transfer_trait)),
        ("Zeroable", Trait(b.zeroable_trait)),
    ]
    .into_iter()
    .chain(OPS.iter().map(move |&(name, resolve)| (name, resolve(b))))
    .chain(collections(b))
    .chain(
        text::declarations(b)
            .into_iter()
            .filter(|(_, d)| !matches!(d, Function(_))),
    )
    .chain(
        Checker::sync_declarations(b)
            .into_iter()
            .filter(|(name, _)| {
                matches!(
                    *name,
                    "Send"
                        | "Share"
                        | "Shared"
                        | "Weak"
                        | "Arc"
                        | "Mutex"
                        | "Atomic"
                        | "Scope"
                        | "TaskHandle"
                        | "SpawnError"
                )
            }),
    )
}

impl Checker<'_> {
    fn namespace(&mut self, module: &'static str, entries: impl IntoIterator<Item = Entry>) {
        self.standard
            .entry(module)
            .or_default()
            .extend(entries.into_iter().map(|(n, d)| (n.into(), d)));
    }

    pub(super) fn register_namespaces(&mut self) {
        use Declaration::*;
        let b = self.checked.builtins;
        self.namespace("prelude", prelude(b));
        self.namespace("fs", [("File", File)]);
        for &(name, members) in MIXED_MODULES {
            self.namespace(
                name,
                members.iter().map(|&(key, resolve)| (key, resolve(b))),
            );
        }
        self.namespace("process", [("report", Report)]);
        self.namespace("text", text::declarations(b));
        self.namespace(
            "env",
            [
                ("Args", Text(TextType::Args)),
                ("args", Function(b.env_args)),
            ],
        );
        self.namespace(
            "collections",
            collections(b).chain([("Deque", Deque), ("Hasher", Trait(b.hasher_trait))]),
        );
        self.namespace("sync", Self::sync_declarations(b));
        self.namespace(
            "time",
            [
                ("Duration", Struct(b.duration_struct)),
                ("Instant", Struct(b.instant_struct)),
                ("Cancelled", Enum(b.cancelled_enum)),
                ("sleep", Function(b.sleep_fn)),
                ("sleep_until", Function(b.sleep_until_fn)),
            ],
        );
        let net = b.net.expect("registered sockets");
        self.namespace(
            "net",
            [
                ("SocketAddr", Struct(net.address)),
                ("TcpListener", Struct(net.listener)),
                ("TcpStream", Struct(net.stream)),
                ("TcpReader", Struct(net.reader)),
                ("TcpWriter", Struct(net.writer)),
                ("UdpSocket", Struct(net.udp)),
            ],
        );
        self.register_gpu_namespace();
        let shared: Vec<_> = compute::SHARED_NAMES
            .iter()
            .map(|&name| (name, self.standard["gpu"][name]))
            .collect();
        self.namespace("compute", shared);
        self.namespace(
            "simd",
            [
                ("Simd", Simd),
                ("Mask", Mask),
                ("SimdLane", Trait(b.simd_lane_trait)),
                ("preferred_width", Function(b.simd_preferred_width)),
            ],
        );
        self.namespace(
            "math",
            b.math_constants
                .iter()
                .map(|(n, id)| (n, Const(id)))
                .chain(MathOp::ALL.iter().map(|&op| (op.name(), Math(op)))),
        );
        self.namespace(
            "ops",
            operators::OPERATORS
                .into_iter()
                .zip(b.operator_traits)
                .map(|((name, _, _), id)| (name, Trait(id))),
        );
        self.namespace("ffi", ffi::declarations());
        self.namespace(
            "mem",
            [
                ("Box", Box),
                ("Arena", Arena),
                ("ArenaVal", ArenaVal),
                ("AllocationError", Enum(b.allocation_error_enum)),
            ]
            .into_iter()
            .chain(ffi::POINTERS)
            .chain(pool::declarations(b)),
        );
    }

    pub(super) fn standard_binding_exists(&self, path: &[String]) -> bool {
        match path {
            [] => true,
            [name] if self.standard.contains_key(name.as_str()) => true,
            [module, name] if module == "prelude" && PRELUDE_TYPES.contains(&name.as_str()) => true,
            _ => self.resolve_standard(path).is_some(),
        }
    }

    pub(in crate::checked) fn resolve_standard(&self, path: &[String]) -> Option<Declaration> {
        match path {
            [module, name] => self.standard.get(module.as_str())?.get(name).copied(),
            [name]
                if matches!(
                    name.as_str(),
                    "Send"
                        | "Share"
                        | "Storable"
                        | "Transfer"
                        | "Zeroable"
                        | "Equal"
                        | "Hash"
                        | "AllocationError"
                        | "PartialOrder"
                        | "TryClone"
                        | "Order"
                        | "Clone"
                        | "Copy"
                        | "Real"
                        | "Debug"
                        | "Drop"
                ) =>
            {
                self.resolve_prelude(name)
            }
            _ => None,
        }
    }

    pub(in crate::checked) fn resolve_prelude(&self, name: &str) -> Option<Declaration> {
        self.standard
            .get("prelude")
            .and_then(|items| items.get(name))
            .copied()
            .or_else(|| {
                prelude(self.checked.builtins)
                    .find(|(n, _)| *n == name)
                    .map(|(_, d)| d)
            })
    }

    pub(in crate::checked) fn lookup_decl(
        &self,
        span: Span,
        names: &[&str],
    ) -> Result<Option<Declaration>> {
        let binding = self.lookup(span, names.iter().copied())?;
        Ok(self.resolve_binding(
            binding.as_ref(),
            match names {
                [name] => Some(name),
                _ => None,
            },
        ))
    }

    pub(in crate::checked) fn resolve_binding(
        &self,
        binding: Option<&Binding>,
        unqualified: Option<&str>,
    ) -> Option<Declaration> {
        match binding {
            Some(Binding::Declaration(id)) => self.declarations.get(id).copied(),
            Some(Binding::Standard(path)) => self.resolve_standard(path),
            None => unqualified.and_then(|name| self.resolve_prelude(name)),
            _ => None,
        }
    }

    pub(super) fn public_bindings(&self, root: &std::path::Path) -> Result<PublicBindings> {
        let mut names = BTreeSet::new();
        let mut visited = BTreeSet::new();
        let mut pending = vec![root];
        while let Some(path) = pending.pop() {
            if !visited.insert(path) {
                continue;
            }
            let module = &self.hir.modules[path];
            names.extend(module.exports.keys());
            pending.extend(module.wildcards.iter().filter_map(|binding| match binding {
                Binding::Module(path) => Some(path.as_path()),
                _ => None,
            }));
        }
        let Some(&file) = self.hir.modules[root].files.first() else {
            return Ok((Vec::new(), BTreeSet::new()));
        };
        let site = Span {
            file,
            start: 0,
            end: 0,
        };
        let mut exports = Vec::new();
        let mut ambiguous = BTreeSet::new();
        for name in names {
            match self.hir.public_member(root, name, site) {
                Ok(Some(binding)) => exports.push((name.clone(), binding)),
                // Wildcard ambiguity is diagnosed when a source use resolves it,
                // but still changes the module's public export surface for caching.
                Err(error) if error.code == "V0404" => {
                    ambiguous.insert(name.clone());
                }
                Err(error) => return Err(error),
                Ok(None) => {}
            }
        }
        Ok((exports, ambiguous))
    }

    pub(in crate::checked) fn module(&self, file: FileId) -> &std::path::Path {
        if file == builtin_span().file {
            std::path::Path::new("std")
        } else {
            &self.hir.files[&file].module
        }
    }

    pub(in crate::checked) fn lookup<'a>(
        &self,
        span: Span,
        path: impl Iterator<Item = &'a str>,
    ) -> Result<Option<Binding>> {
        self.lookup_segments(span, path.map(|name| (name, span)))
    }

    pub(in crate::checked) fn lookup_segments<'a>(
        &self,
        span: Span,
        mut path: impl Iterator<Item = (&'a str, Span)>,
    ) -> Result<Option<Binding>> {
        if span.file == builtin_span().file {
            return Ok(None);
        }
        let Some((first, site)) = path.next() else {
            return Ok(None);
        };
        let mut binding = self
            .hir
            .lookup_with_standard(span.file, first, span, |path| {
                self.standard_binding_exists(path)
            })?;
        if let Some(binding) = &binding {
            self.note_binding(site, first, binding);
        }
        for (name, site) in path {
            binding = match binding {
                Some(Binding::Module(module)) => {
                    match self.hir.public_member(&module, name, span)? {
                        Some(found) => Some(found),
                        None => {
                            return Err(invalid(
                                span,
                                format!("{name} is private or absent in this module"),
                            ).hint("Check the spelling and use a public declaration or re-export from the selected module."));
                        }
                    }
                }
                Some(Binding::Standard(prefix)) => Some(Binding::standard_member(prefix, name)),
                _ => return Ok(None),
            };
            if let Some(binding) = &binding {
                self.note_binding(site, name, binding);
            }
        }
        Ok(binding)
    }

    pub(super) fn note_binding(&self, span: Span, name: &str, binding: &Binding) {
        let target = match binding {
            Binding::Module(path) => inspect::SourceTarget::Module(path.clone()),
            Binding::Declaration(id) => {
                let Some(&decl) = self.declarations.get(id) else {
                    return;
                };
                inspect::SourceTarget::Declaration(decl)
            }
            Binding::Standard(path) => {
                let Some(decl) = self.resolve_standard(path) else {
                    return;
                };
                inspect::SourceTarget::Declaration(decl)
            }
        };
        self.references.borrow_mut().push(inspect::SourceReference {
            span,
            kind: inspect::ReferenceKind::Named(name.to_owned()),
            target,
        });
    }

    pub(in crate::checked) fn note_call(&self, span: Span, call: &CallTarget) {
        if let Some(target) = inspect::SourceTarget::call(call) {
            self.references.borrow_mut().push(inspect::SourceReference {
                span,
                kind: inspect::ReferenceKind::Call,
                target,
            });
        }
    }

    pub(in crate::checked) fn note_variant(
        &self,
        span: Span,
        name: &str,
        id: EnumId,
        index: usize,
    ) {
        self.references.borrow_mut().push(inspect::SourceReference {
            span,
            kind: inspect::ReferenceKind::Named(name.to_owned()),
            target: inspect::SourceTarget::EnumVariant(id, index),
        });
    }

    pub(in crate::checked) fn note_field(
        &self,
        span: Span,
        name: &str,
        id: StructId,
        index: usize,
    ) {
        self.references.borrow_mut().push(inspect::SourceReference {
            span,
            kind: inspect::ReferenceKind::Named(name.to_owned()),
            target: inspect::SourceTarget::StructField(id, index),
        });
    }

    pub(in crate::checked) fn note_region(&self, span: Span, name: &str, region: RegionId) {
        self.references.borrow_mut().push(inspect::SourceReference {
            span,
            kind: inspect::ReferenceKind::Named(name.to_owned()),
            target: inspect::SourceTarget::Region(region),
        });
    }

    pub(in crate::checked) fn visible_path(
        &self,
        span: Span,
        name: &str,
        selected: impl Fn(Declaration) -> bool,
    ) -> Option<String> {
        let resolves = |path: &[&str]| {
            self.lookup_decl(span, path)
                .ok()
                .flatten()
                .is_some_and(&selected)
        };
        let file = self.hir.files.get(&span.file)?;
        if resolves(&[name]) {
            return Some(name.to_owned());
        }
        let module = &self.hir.modules[&file.module];
        let bindings = file
            .local_imports(span.start)
            .flat_map(|scope| &scope.bindings)
            .chain(&file.imports)
            .chain(&module.exports);
        for (alias, _) in bindings {
            if resolves(&[alias]) {
                return Some(alias.clone());
            }
            if resolves(&[alias, name]) {
                return Some(format!("{alias}.{name}"));
            }
        }
        None
    }

    pub(in crate::checked) fn function_path(&self, span: Span, id: FnId) -> String {
        let name = &self.checked.functions[id.0].name;
        self.visible_path(
            span,
            name,
            |d| matches!(d, Declaration::Function(f) if f == id),
        )
        .unwrap_or_else(|| name.clone())
    }

    /// Return the call-site spelling and any import needed to introduce it.
    pub(in crate::checked) fn trait_path(
        &self,
        span: Span,
        id: TraitId,
    ) -> (String, Option<String>) {
        let name = &self.checked.traits[id.0].name;
        if let Some(path) = self.visible_path(
            span,
            name,
            |d| matches!(d, Declaration::Trait(t) if t == id),
        ) {
            return (path, None);
        }
        // Implied bounds need not have an import (e.g. Real implies std.ops.Add).
        for (module, members) in &self.standard {
            if matches!(members.get(name), Some(Declaration::Trait(t)) if *t == id) {
                let mut alias = format!("Std{name}");
                let mut suffix = 2;
                while !matches!(self.lookup(span, std::iter::once(alias.as_str())), Ok(None)) {
                    alias = format!("Std{name}{suffix}");
                    suffix += 1;
                }
                let import = format!("import std.{module}.{{{name} as {alias}}}");
                return (alias, Some(import));
            }
        }
        let definition = &self.checked.traits[id.0];
        if let Some(file) = self.hir.files.get(&definition.span.file)
            && let Some(module) = file.module.file_stem()
        {
            return (format!("{}.{name}", module.to_string_lossy()), None);
        }
        (name.clone(), None)
    }

    /// Collect all traits currently in scope for dot-method resolution in `file`.
    /// Note (Ch 1): A module alias alone brings none of its traits into scope.
    pub(in crate::checked) fn traits_in_scope(&self, file: FileId) -> Vec<TraitId> {
        let mut traits = Vec::new();
        let mut push = |id: TraitId| {
            if !traits.contains(&id) {
                traits.push(id);
            }
        };
        let b = self.checked.builtins;
        // Prelude traits
        for id in [
            b.copy_trait,
            b.clone_trait,
            b.try_clone_trait(),
            b.equal_trait,
            b.hash_trait,
            b.order_trait,
            b.partial_order_trait,
            b.debug_trait,
            b.display_trait,
            b.text_sink_trait,
            b.drop_trait,
            b.cursor_trait,
        ] {
            push(id);
        }
        if file == builtin_span().file {
            return traits;
        }
        let hir_file = &self.hir.files[&file];
        let module = &self.hir.modules[&hir_file.module];
        let site = self
            .import_site
            .get()
            .filter(|s| s.file == file)
            .map_or(0, |s| s.end);
        let mut shadowed = BTreeSet::new();
        let mut pending: Vec<&Binding> =
            hir_file.wildcards.iter().chain(&module.wildcards).collect();
        for scope in hir_file.local_imports(site) {
            pending.extend(scope.wildcard.as_ref());
        }
        for (name, binding) in hir_file
            .local_imports(site)
            .flat_map(|scope| &scope.bindings)
            .chain(&hir_file.imports)
            .chain(&module.exports)
        {
            if !shadowed.insert(name) {
                continue;
            }
            match binding {
                Binding::Declaration(id) => {
                    if let Some(Declaration::Trait(tid)) = self.declarations.get(id) {
                        push(*tid);
                    }
                }
                Binding::Standard(path) => {
                    if let Some(Declaration::Trait(tid)) = self.resolve_standard(path) {
                        push(tid);
                    }
                }
                Binding::Module(_) => {}
            }
        }
        for (name, decl_id) in &module.declarations {
            if let Some(Declaration::Trait(id)) = self.declarations.get(decl_id)
                && !shadowed.contains(name)
            {
                push(*id);
            }
        }
        // Wildcards cannot introduce a trait hidden by an explicit binding.
        let visible =
            |name: &String| !shadowed.contains(name) && !module.declarations.contains_key(name);
        let mut visited = BTreeSet::new();
        while let Some(binding) = pending.pop() {
            match binding {
                Binding::Module(path) if visited.insert(path) => {
                    let target = &self.hir.modules[path];
                    for (name, exp) in &target.exports {
                        if !visible(name) {
                            continue;
                        }
                        match exp {
                            Binding::Declaration(id) => {
                                if let Some(Declaration::Trait(tid)) = self.declarations.get(id) {
                                    push(*tid);
                                }
                            }
                            Binding::Standard(std_path) => {
                                if let Some(Declaration::Trait(tid)) =
                                    self.resolve_standard(std_path)
                                {
                                    push(tid);
                                }
                            }
                            Binding::Module(_) => {}
                        }
                    }
                    pending.extend(&target.wildcards);
                }
                Binding::Standard(path) => {
                    if let [namespace] = path.as_slice()
                        && let Some(exports) = self.standard.get(namespace.as_str())
                    {
                        for (name, decl) in exports {
                            if let Declaration::Trait(id) = decl
                                && visible(name)
                            {
                                push(*id);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        traits
    }
}

/// Keep the whole path for lookup and diagnostics, but record each use at
/// its own segment. In `work.work()` the first token names the module.
pub(in crate::checked) fn path(expr: &ast::Expr) -> Vec<(&str, Span)> {
    match &expr.kind {
        ExprKind::Name(name) => vec![(name, expr.span)],
        ExprKind::Field(base, name) => {
            let mut path = path(base);
            if !path.is_empty() {
                path.push((name, expr.member_span()));
            }
            path
        }
        _ => Vec::new(),
    }
}
