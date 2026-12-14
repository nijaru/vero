use super::*;

impl Checker<'_> {
    // Bundled Vero modules are ordinary Binding::Module values. Only the
    // compiler-provided namespaces and their declarations remain symbolic.
    pub(super) fn standard_binding_exists(&self, path: &[String]) -> bool {
        match path {
            [] => true,
            [name]
                if matches!(
                    name.as_str(),
                    "collections"
                        | "compute"
                        | "env"
                        | "ffi"
                        | "fs"
                        | "gpu"
                        | "io"
                        | "math"
                        | "mem"
                        | "net"
                        | "ops"
                        | "prelude"
                        | "process"
                        | "simd"
                        | "sync"
                        | "text"
                        | "time"
                ) =>
            {
                true
            }
            // These type constructors and scalar errors are resolved directly
            // by type_resolution, without a nominal declaration.
            [module, name]
                if module == "prelude"
                    && matches!(
                        name.as_str(),
                        "Option" | "Result" | "Array" | "Range" | "SliceError" | "NumericError"
                    ) =>
            {
                true
            }
            _ => self.resolve_standard(path).is_some(),
        }
    }

    pub(in crate::checked) fn resolve_standard(&self, path: &[String]) -> Option<Declaration> {
        let b = self.checked.builtins;
        let parts: Vec<&str> = path.iter().map(String::as_str).collect();
        match parts.as_slice() {
            ["fs", "File"] => Some(Declaration::File),
            ["fs", "read_bytes"] | ["io", "read_file"] => Some(Declaration::Function(b.read_bytes)),
            ["fs", "read"] | ["io", "read_text"] => Some(Declaration::Function(b.read_text)),
            ["io", name] => io::io_declaration(name, b),
            ["net", name] => self.resolve_net(name),
            ["text", "try_build"] => self.hosted.get("text")?.get("try_build").copied(),
            ["text", name] => text::text_declaration(name, b),
            ["env", "Args"] => Some(Declaration::Text(TextType::Args)),
            ["env", "args"] => Some(Declaration::Function(b.env_args)),
            ["collections", "Deque"] => Some(Declaration::Deque),
            ["collections", name] => self.resolve_collection(name),
            ["sync", name] => self.resolve_scope(name).or_else(|| self.resolve_sync(name)),
            ["time", name] => self.resolve_time(name),
            ["compute", name] => self.resolve_compute(name),
            ["gpu", name] => self.resolve_gpu(name),
            ["simd", "Simd"] => Some(Declaration::Simd),
            ["simd", "Mask"] => Some(Declaration::Mask),
            ["simd", "SimdLane"] => Some(Declaration::Trait(b.simd_lane_trait)),
            ["Send" | "Share"] => self.resolve_sync(parts[0]),
            ["Storable"] => Some(Declaration::Trait(b.storable_trait)),
            ["Transfer"] => Some(Declaration::Trait(b.transfer_trait)),
            ["Zeroable"] => Some(Declaration::Trait(b.zeroable_trait)),
            ["math", name] => b
                .math_constants
                .resolve(name)
                .map(Declaration::Const)
                .or_else(|| MathOp::named(name).map(Declaration::Math)),
            ["ops", "Ordering"] => Some(Declaration::Enum(b.ordering_enum)),
            ["ops", "Equal"] | ["Equal"] => Some(Declaration::Trait(b.equal_trait)),
            ["ops", "Hash"] | ["Hash"] => Some(Declaration::Trait(b.hash_trait)),
            ["mem", "Box"] => Some(Declaration::Box),
            ["mem", "Arena"] => Some(Declaration::Arena),
            ["mem", "ArenaVal"] => Some(Declaration::ArenaVal),
            ["mem", "AllocationError"] | ["AllocationError"] => {
                Some(Declaration::Enum(b.allocation_error_enum))
            }
            ["ffi", name] => ffi::ffi_declaration(name),
            ["mem", name] => {
                ffi::pointer_declaration(name).or_else(|| pool::pool_declaration(name, b))
            }
            ["ops", "PartialOrder"] | ["PartialOrder"] => {
                Some(Declaration::Trait(b.partial_order_trait))
            }
            ["ops", "TryClone"] | ["TryClone"] => self.resolve_prelude("TryClone"),
            ["ops", "Order"] | ["Order"] => Some(Declaration::Trait(b.order_trait)),
            ["ops", "Clone"] | ["Clone"] => Some(Declaration::Trait(b.clone_trait)),
            ["ops", name] => {
                let index = operators::OPERATORS
                    .iter()
                    .position(|entry| entry.0 == *name)?;
                Some(Declaration::Trait(b.operator_traits[index]))
            }
            ["Copy"] => Some(Declaration::Trait(b.copy_trait)),
            ["Debug"] => Some(Declaration::Trait(b.debug_trait)),
            ["Drop"] => Some(Declaration::Trait(b.drop_trait)),
            ["prelude", name] => self.resolve_prelude(name),
            [module, name] => self.hosted.get(*module)?.get(*name).copied(),
            _ => None,
        }
    }

    fn resolve_collection(&self, name: &str) -> Option<Declaration> {
        let b = self.checked.builtins;
        Some(match name {
            "Control" => Declaration::Enum(b.control_enum),
            "Map" => Declaration::Map,
            "Set" => Declaration::Struct(b.set_struct),
            "List" => Declaration::List,
            "Span" => Declaration::RawSpan(false),
            "MutSpan" => Declaration::RawSpan(true),
            "Box" => Declaration::Box,
            "Hasher" => Declaration::Trait(b.hasher_trait),
            "AllocationError" => Declaration::Enum(b.allocation_error_enum),
            "Each" => Declaration::Trait(b.each_trait),
            "EachStream" => Declaration::Trait(b.each_stream_trait),
            "EachMut" => Declaration::Trait(b.each_mut_trait),
            "EachTake" => Declaration::Trait(b.each_take_trait),
            _ => return Self::table_declaration(name).or_else(|| pool::pool_declaration(name, b)),
        })
    }

    pub(in crate::checked) fn resolve_prelude(&self, name: &str) -> Option<Declaration> {
        if let Some(table) = Self::table_declaration(name) {
            return Some(table);
        }
        let b = self.checked.builtins;
        match name {
            "Index" => Some(Declaration::Index),
            "Span" => Some(Declaration::RawSpan(false)),
            "MutSpan" => Some(Declaration::RawSpan(true)),
            "Control" => Some(Declaration::Enum(b.control_enum)),
            "Ordering" => Some(Declaration::Enum(b.ordering_enum)),
            "Copy" => Some(Declaration::Trait(b.copy_trait)),
            "Clone" => Some(Declaration::Trait(b.clone_trait)),
            "Equal" => Some(Declaration::Trait(b.equal_trait)),
            "Hash" => Some(Declaration::Trait(b.hash_trait)),
            "Order" => Some(Declaration::Trait(b.order_trait)),
            "PartialOrder" => Some(Declaration::Trait(b.partial_order_trait)),
            "TryClone" => Some(Declaration::Trait(b.try_clone_trait())),
            "replace" | "swap" => self.hosted.get("prelude")?.get(name).copied(),
            "Debug" => Some(Declaration::Trait(b.debug_trait)),
            "Drop" => Some(Declaration::Trait(b.drop_trait)),
            "Arena" => Some(Declaration::Arena),
            "ArenaVal" => Some(Declaration::ArenaVal),
            "Hasher" => None,
            "Send" | "Share" | "Shared" | "Weak" | "Arc" | "Mutex" | "Atomic" => {
                self.resolve_sync(name)
            }
            "Storable" => Some(Declaration::Trait(b.storable_trait)),
            "Transfer" => Some(Declaration::Trait(b.transfer_trait)),
            "Zeroable" => Some(Declaration::Trait(b.zeroable_trait)),
            _ => self
                .resolve_scope(name)
                .or_else(|| self.resolve_collection(name))
                .or_else(|| text::text_declaration(name, b)),
        }
    }

    pub(in crate::checked) fn lookup_decl(
        &self,
        span: Span,
        names: &[&str],
    ) -> Result<Option<Declaration>> {
        match self.lookup(span, names.iter().copied())? {
            Some(Binding::Declaration(id)) => Ok(self.declarations.get(&id).copied()),
            Some(Binding::Standard(path)) => Ok(self.resolve_standard(&path)),
            None if names.len() == 1 => Ok(self.resolve_prelude(names[0])),
            _ => Ok(None),
        }
    }

    pub(super) fn public_bindings(&self, root: &std::path::Path) -> Result<Vec<(String, Binding)>> {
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
            return Ok(Vec::new());
        };
        let site = Span {
            file,
            start: 0,
            end: 0,
        };
        let mut exports = Vec::new();
        for name in names {
            match self.hir.public_member(root, name, site) {
                Ok(Some(binding)) => exports.push((name.clone(), binding)),
                // Wildcard ambiguity is diagnosed when a source use resolves it.
                Err(error) if error.code != "V0404" => return Err(error),
                _ => {}
            }
        }
        Ok(exports)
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
        mut path: impl Iterator<Item = &'a str>,
    ) -> Result<Option<Binding>> {
        if span.file == builtin_span().file {
            return Ok(None);
        }
        let Some(first) = path.next() else {
            return Ok(None);
        };
        let mut binding = self
            .hir
            .lookup_with_standard(span.file, first, span, |path| {
                self.standard_binding_exists(path)
            })?;
        if let Some(binding) = &binding {
            self.note_binding(span, first, binding);
        }
        for name in path {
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
                self.note_binding(span, name, binding);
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
            spelling: Some(name.to_owned()),
            target,
        });
    }

    pub(in crate::checked) fn note_call(&self, span: Span, call: &CallTarget) {
        if let Some(target) = inspect::SourceTarget::call(call) {
            self.references.borrow_mut().push(inspect::SourceReference {
                span,
                spelling: None,
                target,
            });
        }
    }

    pub(in crate::checked) fn note_from_variant(&self, span: Span, id: EnumId, index: usize) {
        self.references.borrow_mut().push(inspect::SourceReference {
            span,
            spelling: None,
            target: inspect::SourceTarget::FromVariant(id, index),
        });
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
            spelling: Some(name.to_owned()),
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
            spelling: Some(name.to_owned()),
            target: inspect::SourceTarget::StructField(id, index),
        });
    }

    pub(in crate::checked) fn note_region(&self, span: Span, name: &str, region: RegionId) {
        self.references.borrow_mut().push(inspect::SourceReference {
            span,
            spelling: Some(name.to_owned()),
            target: inspect::SourceTarget::Region(region),
        });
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
        // Wildcard imports (transitively through wildcard-imported modules)
        let mut visited = BTreeSet::new();
        while let Some(binding) = pending.pop() {
            match binding {
                Binding::Module(path) if visited.insert(path) => {
                    let target = &self.hir.modules[path];
                    for (name, exp) in &target.exports {
                        if shadowed.contains(name) || module.declarations.contains_key(name) {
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
                Binding::Standard(path) if path.as_slice() == ["io"] => {
                    push(b.write_trait);
                    push(b.output_trait);
                    push(b.progress_write_trait);
                }
                _ => {}
            }
        }
        traits
    }
}

pub(in crate::checked) fn path(expr: &ast::Expr) -> Vec<&str> {
    match &expr.kind {
        ExprKind::Name(name) => vec![name],
        ExprKind::Field(base, name) => {
            let mut path = path(base);
            if !path.is_empty() {
                path.push(name);
            }
            path
        }
        _ => Vec::new(),
    }
}
