//! Completion can use a disposable, repaired revision or the last successful
//! check. Neither is installed into the live diagnostic/navigation analysis.
use super::*;
use crate::checked::{EnumId, GenericParams, TraitRef, Type, types};
use hir::Binding;
use outline::word;
use syntax::ast::DeclKind;

const METHOD: u8 = 2;
const FUNCTION: u8 = 3;
const FIELD: u8 = 5;
const VARIABLE: u8 = 6;
const INTERFACE: u8 = 8;
const MODULE: u8 = 9;
const ENUM: u8 = 13;
const VARIANT: u8 = 20;
const CONSTANT: u8 = 21;
const STRUCT: u8 = 22;
const TYPE: u8 = 25;

type Candidates = BTreeMap<String, u8>;

// Source-backed std modules come from the package loader. The others are
// compiler intrinsics, not directories on the user's module search path.
// The checker has no enumerable module for these names. Keep display data
// here only; never use it to resolve references or authorize edits.
const STANDARD: &[(&str, u8, &str)] = &[
    (
        "collections",
        STRUCT,
        "List Map Set Deque Box Span MutSpan Table TableSpan MutTableSpan Pool Id PoolView",
    ),
    (
        "collections",
        INTERFACE,
        "Each EachStream EachMut EachTake Hasher",
    ),
    ("collections", ENUM, "Control AllocationError PoolError"),
    (
        "mem",
        STRUCT,
        "Box Arena ArenaVal Ptr MutPtr Pool Id PoolView",
    ),
    ("mem", ENUM, "AllocationError PoolError"),
    (
        "ffi",
        TYPE,
        "Ptr MutPtr CVoid CChar CInt CUInt CLong CULong CSize",
    ),
    (
        "ops",
        INTERFACE,
        "Equal Hash Order PartialOrder Clone TryClone Add Sub Mul Div Rem Neg BitAnd BitOr BitXor BitNot Shl Shr",
    ),
    ("ops", ENUM, "Ordering"),
    ("text", STRUCT, "Str Text TextBuilder"),
    ("text", TYPE, "Bytes"),
    ("text", ENUM, "ParseIntError ParseFloatError Utf8Error"),
    ("text", INTERFACE, "Display TextSink"),
    ("io", INTERFACE, "Write Output ProgressWrite"),
    ("io", ENUM, "IoError ProgressError"),
    ("io", STRUCT, "File Stdin Stdout Stderr"),
    (
        "io",
        FUNCTION,
        "stdin stdout stderr read_file read_text write_all_progress",
    ),
    ("fs", STRUCT, "File DirEntries RawDirEntries"),
    (
        "fs",
        FUNCTION,
        "read read_bytes write write_bytes write_atomic write_bytes_atomic exists is_dir is_file create_dir create_dir_all remove_file remove_dir rename read_dir entries entries_bytes sync_dir file_size",
    ),
    ("env", STRUCT, "Args"),
    ("env", FUNCTION, "args get_var current_dir temp_dir"),
    ("process", STRUCT, "Command ProcessOutput"),
    ("process", ENUM, "OutputChannel"),
    ("process", FUNCTION, "exit"),
    ("net", STRUCT, "SocketAddr TcpListener TcpStream UdpSocket"),
    ("math", CONSTANT, "PI TAU E"),
    (
        "math",
        FUNCTION,
        "abs sqrt floor ceil round trunc min max clamp sin cos tan atan2 exp ln log2 log10 pow is_nan is_infinite is_finite",
    ),
    (
        "sync",
        STRUCT,
        "Scope TaskHandle Atomic Shared Weak Arc ArcWeak Mutex MutexGuard Channel Sender Receiver",
    ),
    (
        "sync",
        ENUM,
        "Ordering Cancelled SpawnError ChannelError SendError RecvError",
    ),
    ("sync", INTERFACE, "Send Share"),
    ("time", STRUCT, "Duration Instant"),
    ("time", FUNCTION, "sleep sleep_until"),
    ("time", ENUM, "Cancelled"),
    ("simd", STRUCT, "Simd Mask"),
    ("simd", INTERFACE, "SimdLane"),
    (
        "compute",
        STRUCT,
        "Tensor Index DeviceSpan DeviceMutSpan Tile GpuTarget TensorTarget",
    ),
    ("compute", ENUM, "Target ReducePolicy Error"),
    (
        "compute",
        FUNCTION,
        "accelerators map_reduce map_to_host histogram_u8",
    ),
    (
        "gpu",
        STRUCT,
        "Device DeviceBuffer DeviceSpan DeviceMutSpan Completion Launch Grid Block Tile",
    ),
    ("gpu", ENUM, "Error"),
    ("gpu", FUNCTION, "open linear tiled"),
    (
        "prelude",
        INTERFACE,
        "Copy Clone TryClone Equal Hash Order PartialOrder Debug Drop Send Share Storable Transfer Zeroable",
    ),
    (
        "prelude",
        STRUCT,
        "Index Arena ArenaVal Span MutSpan List Map Set Box Table Shared Weak Arc Mutex Atomic",
    ),
    ("prelude", ENUM, "Control Ordering ParseFloatError"),
    ("prelude", FUNCTION, "replace swap"),
];

fn intrinsic_members(module: &str) -> impl Iterator<Item = (&'static str, u8)> {
    STANDARD
        .iter()
        .filter(move |(m, _, _)| *m == module)
        .flat_map(|(_, kind, names)| names.split_ascii_whitespace().map(|name| (name, *kind)))
}

pub(super) struct Snapshot {
    sources: SourceMap,
    program: CheckedProgram,
    scope: Scope,
}

impl Snapshot {
    pub fn last(analysis: Analysis) -> Option<Self> {
        match analysis.checked {
            Ok(program) => Some(Self {
                sources: analysis.sources,
                program,
                scope: analysis.scope,
            }),
            Err(_) => analysis.previous,
        }
    }
}

#[derive(Clone)]
enum Name {
    Module(PathBuf),
    Standard(Vec<String>),
    Item(Span, u8),
}

type Names = BTreeMap<String, Name>;

#[derive(Default)]
pub(super) struct Scope {
    module: Names,
    imports: BTreeMap<FileId, Names>,
    blocks: BTreeMap<FileId, Vec<(std::ops::Range<u32>, Names)>>,
    exports: BTreeMap<PathBuf, Names>,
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
                        DeclKind::Function(_) => FUNCTION,
                        DeclKind::Struct { .. } => STRUCT,
                        DeclKind::Enum { .. } => ENUM,
                        DeclKind::Const { .. } => CONSTANT,
                        DeclKind::Trait { .. } => INTERFACE,
                        _ => TYPE,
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

    fn names(&self, file: FileId, offset: u32) -> Names {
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

fn kind(name: &Name) -> u8 {
    match name {
        Name::Module(_) => MODULE,
        Name::Item(_, kind) => *kind,
        Name::Standard(parts) => match parts.as_slice() {
            [] => MODULE,
            [name] if STANDARD.iter().any(|(m, _, _)| m == name) => MODULE,
            [name] if name == "AllocationError" => ENUM,
            [_] => INTERFACE,
            [module, name] => intrinsic_members(module)
                .find(|(n, _)| n == name)
                .map_or(FUNCTION, |(_, kind)| kind),
            _ => FUNCTION,
        },
    }
}

fn labels(names: &Names) -> Candidates {
    names
        .iter()
        .map(|(name, item)| (name.clone(), kind(item)))
        .collect()
}

fn standard_modules() -> Candidates {
    STANDARD
        .iter()
        .map(|(s, _, _)| (s.to_string(), MODULE))
        .chain(
            pkg::standard_modules()
                .filter_map(|path| Some((path.file_name()?.to_str()?.to_owned(), MODULE))),
        )
        .collect()
}

const PROBE: &str = "{ let _ = ";

struct Cursor<'a> {
    tokens: &'a [Token],
    start: usize,
    end: usize,
    dot: bool,
}

impl<'a> Cursor<'a> {
    fn new(tokens: &'a [Token], offset: u32) -> Self {
        let mut i = tokens.partition_point(|t| t.span.start < offset);
        let (mut start, mut end) = (offset as usize, offset as usize);
        if i > 0 && tokens[i - 1].span.end >= offset && matches!(tokens[i - 1].kind, Kind::Ident(_))
        {
            i -= 1;
            start = tokens[i].span.start as usize;
            end = tokens[i].span.end as usize;
        }
        let dot = i > 0 && tokens[i - 1].kind == Kind::Symbol(".");
        if dot {
            i -= 1;
            start = tokens[i].span.start as usize;
        }
        Self {
            tokens: &tokens[..i],
            start,
            end,
            dot,
        }
    }

    fn receiver(&self) -> Option<&Token> {
        let token = self.tokens.last()?;
        (matches!(
            token.kind,
            Kind::Ident(_) | Kind::Keyword("self") | Kind::Symbol(")" | "]" | "}" | "?")
        ) && self.dot)
            .then_some(token)
    }

    fn receiver_start(&self) -> usize {
        let mut depth = 0;
        let mut start = self.start;
        for token in self.tokens.iter().rev() {
            match token.kind {
                Kind::Symbol(")" | "]" | "}") => depth += 1,
                Kind::Symbol("(" | "[" | "{") if depth > 0 => depth -= 1,
                Kind::Ident(_) | Kind::Keyword("self") | Kind::Symbol("." | "?") => {}
                _ if depth == 0 => break,
                _ => {}
            }
            start = token.span.start as usize;
        }
        start
    }

    // A leading dot at a match arm is a pattern, not a value expression.
    fn match_subject(&self) -> Option<&Token> {
        let mut tokens = self.tokens.iter().rev().filter(|t| t.kind != Kind::Newline);
        let last = tokens.next()?;
        if !matches!(last.kind, Kind::Symbol("{" | ",")) {
            return None;
        }
        if last.kind == Kind::Symbol(",") {
            let mut depth = 0;
            tokens.find(|token| match token.kind {
                Kind::Symbol("{") if depth == 0 => true,
                Kind::Symbol("{") => {
                    depth -= 1;
                    false
                }
                Kind::Symbol("}") => {
                    depth += 1;
                    false
                }
                _ => false,
            })?;
        }
        let subject = tokens.next()?;
        tokens
            .take_while(|t| !matches!(t.kind, Kind::Symbol(";" | "{" | "}")))
            .any(|t| token_name(t, "match"))
            .then_some(subject)
    }

    fn repair(&self, text: &str) -> String {
        let start = if self.receiver().is_some() {
            self.receiver_start()
        } else {
            self.start
        };
        let tail = &text[self.end..];
        let mut repaired = if self.match_subject().is_some() {
            let arm = if tail.trim_start().starts_with("=>") {
                "_"
            } else {
                "_ => loop {}"
            };
            format!("{}{arm}{tail}", &text[..start])
        } else if self.receiver().is_none() {
            format!("{}loop {{}}{tail}", &text[..start])
        } else {
            // An ignored binding reads even a non-Copy parameter, while a
            // divergent tail fits any contextual type at the incomplete site.
            format!(
                "{}{PROBE}{}; loop {{}} }}{tail}",
                &text[..start],
                &text[start..self.start]
            )
        };
        let mut close = Vec::new();
        for token in outline::tokens(&repaired, FileId(0)) {
            match token.kind {
                Kind::Symbol("{") => close.push('}'),
                Kind::Symbol("(") => close.push(')'),
                Kind::Symbol("[") => close.push(']'),
                Kind::Symbol("}" | ")" | "]") => {
                    close.pop();
                }
                _ => {}
            }
        }
        repaired.extend(close.into_iter().rev());
        repaired
    }
}

impl Server {
    pub(super) fn complete(
        &self,
        path: &Path,
        analysis: &Analysis,
        position: (usize, usize),
    ) -> Value {
        let Some(sources) = self.source(path) else {
            return json!([]);
        };
        let source = sources.get(FileId(0));
        let Some(offset) = source.utf16_offset(position.0, position.1) else {
            return json!([]);
        };
        let tokens = outline::tokens(&source.text, FileId(0));
        let cursor = Cursor::new(&tokens, offset);
        let names = self.candidates(path, analysis, &cursor, &source.text);
        json!(
            names
                .into_iter()
                .map(|(label, kind)| json!({"label":label,"kind":kind}))
                .collect::<Vec<_>>()
        )
    }

    fn candidates(
        &self,
        path: &Path,
        analysis: &Analysis,
        cursor: &Cursor<'_>,
        text: &str,
    ) -> Candidates {
        let receiver = cursor.receiver().and_then(word);
        if receiver == Some("std") {
            return standard_modules();
        }
        let current = analysis.sources.find(path);
        let repaired;
        let mut shift = 0;
        let (program, scope, file) = if let (Ok(program), Some(file)) = (&analysis.checked, current)
        {
            (program, &analysis.scope, file)
        } else {
            let mut overlays = self.overlays.clone();
            overlays.insert(path.to_owned(), cursor.repair(text));
            repaired = Analysis::run(load(path, &overlays), &overlays);
            // A module isn't a value and cannot type-check as a receiver.
            // Its exports are already resolved by this revision's HIR.
            if repaired.checked.is_err()
                && let Some(file) = repaired.sources.find(path)
                && let Some(items) = cursor.module_members(
                    &repaired.scope,
                    &repaired.scope.names(file, cursor.start as u32),
                )
            {
                return items;
            }
            if let (Ok(program), Some(file)) = (&repaired.checked, repaired.sources.find(path)) {
                shift = PROBE.len() as u32;
                (program, &repaired.scope, file)
            } else if let Some(previous) = &analysis.previous
                && let Some(file) = previous.sources.find(path)
            {
                (&previous.program, &previous.scope, file)
            } else {
                let Some(file) = repaired.sources.find(path) else {
                    return Candidates::new();
                };
                let names = repaired.scope.names(file, cursor.start as u32);
                return if cursor.dot {
                    Candidates::new()
                } else {
                    labels(&names)
                };
            }
        };
        let names = scope.names(file, cursor.start as u32);
        let contains = |span: Span| {
            span.file == file
                && span.start <= cursor.start as u32
                && cursor.start as u32 <= span.end
        };
        let function = program
            .functions
            .iter()
            .filter(|f| !f.is_builtin && contains(f.span))
            .min_by_key(|f| f.span.end - f.span.start);
        let visible = if let Some(f) = function {
            locals::visible(
                &f.locals,
                f.params.iter().map(|p| p.local),
                &f.body,
                cursor.start as u32,
            )
        } else if let Some(test) = program.tests.iter().find(|t| contains(t.span)) {
            locals::visible(
                &test.locals,
                std::iter::empty(),
                &test.body,
                cursor.start as u32,
            )
        } else {
            BTreeMap::new()
        };
        if !cursor.dot {
            let mut candidates = labels(&names);
            candidates.extend(visible.keys().map(|name| (name.to_string(), VARIABLE)));
            return candidates;
        }
        if !receiver.is_some_and(|name| visible.contains_key(name))
            && let Some(items) = cursor.module_members(scope, &names)
        {
            return items;
        }
        let Some(last) = cursor.receiver() else {
            if let Some(id) = expected_enum(
                program,
                file,
                cursor,
                &visible,
                function.map(|f| &f.return_ty),
            ) {
                return program.enums[id.0]
                    .variants
                    .iter()
                    .map(|v| (v.name.clone(), VARIANT))
                    .collect();
            }
            return Candidates::new();
        };
        let expr = program
            .inspected_exprs
            .iter()
            .filter(|e| e.span.file == file && e.span.end == last.span.end + shift)
            .min_by_key(|e| e.span.start);
        let Some(ty) = expr
            .map(|e| &e.ty)
            .or_else(|| visible.get(receiver?).copied())
        else {
            return Candidates::new();
        };
        let empty = GenericParams::default();
        members(
            program,
            file,
            ty,
            function.map_or(&empty, |f| &f.generics),
            &names,
        )
    }
}

impl Cursor<'_> {
    fn module_members(&self, scope: &Scope, names: &Names) -> Option<Candidates> {
        self.receiver()?;
        let start = self.receiver_start() as u32;
        let mut path = self.tokens[self.tokens.partition_point(|t| t.span.start < start)..].iter();
        let root = word(path.next()?)?;
        let std = Name::Standard(Vec::new());
        let mut name = names.get(root).or((root == "std").then_some(&std))?.clone();
        while let Some(dot) = path.next() {
            if dot.kind != Kind::Symbol(".") {
                return None;
            }
            let member = word(path.next()?)?;
            name = match name {
                Name::Module(module) => scope.exports.get(&module)?.get(member)?.clone(),
                Name::Standard(parts) if parts.is_empty() => pkg::standard_module(member)
                    .map(Name::Module)
                    .unwrap_or_else(|| Name::Standard(vec![member.to_owned()])),
                _ => return None,
            };
        }
        match &name {
            Name::Module(path) => scope.exports.get(path).map(labels),
            Name::Standard(parts) if parts.is_empty() => Some(standard_modules()),
            Name::Standard(parts) if parts.len() == 1 => Some(
                intrinsic_members(&parts[0])
                    .map(|(n, k)| (n.to_owned(), k))
                    .collect(),
            ),
            _ => None,
        }
    }
}

fn expected_enum(
    program: &CheckedProgram,
    file: FileId,
    cursor: &Cursor<'_>,
    visible: &BTreeMap<&str, &Type>,
    result: Option<&Type>,
) -> Option<EnumId> {
    let as_enum = |ty: &Type| match ty {
        Type::Enum(id, _) => Some(*id),
        _ => None,
    };
    if let Some(subject) = cursor.match_subject() {
        return program
            .inspected_exprs
            .iter()
            .filter(|expr| expr.span.file == file && expr.span.end == subject.span.end)
            .min_by_key(|expr| expr.span.start)
            .and_then(|expr| as_enum(&expr.ty))
            .or_else(|| as_enum(visible.get(word(subject)?)?));
    }
    let tokens = cursor.tokens;
    let last = tokens.last()?;
    if last.kind == Kind::Symbol("=") {
        let mut lhs = tokens
            .iter()
            .rev()
            .skip(1)
            .take_while(|t| !matches!(t.kind, Kind::Newline | Kind::Symbol(";" | "{" | "=")));
        if let Some(ty) = lhs
            .clone()
            .filter_map(word)
            .find_map(|name| visible.get(name))
        {
            return as_enum(ty);
        }
        // A wildcard binding (`let _: State = .`) has no checked local.
        let colon = lhs.find(|t| t.kind == Kind::Symbol(":"))?;
        return program.source_index.references.iter().find_map(|r| {
            if r.span.file != file || r.span.start < colon.span.end || r.span.end > last.span.start
            {
                return None;
            }
            match r.target {
                inspect::SourceTarget::Declaration(Declaration::Enum(id)) => Some(id),
                inspect::SourceTarget::Declaration(Declaration::Alias(id)) => {
                    as_enum(&program.aliases[&id].target)
                }
                _ => None,
            }
        });
    }
    if matches!(last.kind, Kind::Symbol("(" | ",")) {
        let mut depth = 0;
        let mut arg = 0;
        let open = tokens.iter().rposition(|t| {
            match t.kind {
                Kind::Symbol(")" | "]" | "}") => depth += 1,
                Kind::Symbol("(") if depth == 0 => return true,
                Kind::Symbol("(" | "[" | "{") => depth -= 1,
                Kind::Symbol(",") if depth == 0 => arg += 1,
                _ => {}
            }
            false
        })?;
        let name = tokens.get(open.checked_sub(1)?)?;
        for reference in &program.source_index.references {
            if reference.span.file == file
                && reference.span.start <= name.span.start
                && reference.span.end >= name.span.end
                && let inspect::SourceTarget::Declaration(Declaration::Function(id)) =
                    reference.target
            {
                let params = &program.functions[id.0].params;
                return params
                    .get(arg + usize::from(params.first().is_some_and(|p| p.name == "self")))
                    .and_then(|p| as_enum(&p.ty));
            }
        }
        return None;
    }
    result.and_then(as_enum)
}

fn members(
    program: &CheckedProgram,
    file: FileId,
    ty: &Type,
    env: &GenericParams,
    names: &Names,
) -> Candidates {
    let mut items = Candidates::new();
    let Some(module) = program.modules.iter().find(|m| m.files.contains(&file)) else {
        return items;
    };
    if let Type::Struct(id, _) = ty {
        let owner = &program.structs[id.0];
        for field in &owner.fields {
            if field.is_pub || module.files.contains(&owner.span.file) {
                items.insert(field.name.clone(), FIELD);
            }
        }
    }
    for f in &program.functions {
        let Some(owner) = &f.inherent_on else {
            continue;
        };
        if !f.is_pub && !module.files.contains(&f.span.file)
            || !f.params.first().is_some_and(|p| p.name == "self")
        {
            continue;
        }
        let mut bindings = vec![None; f.impl_generic_count];
        if !types::unify_pattern(owner, ty, &mut bindings) {
            continue;
        }
        if let Some(args) = bindings.into_iter().collect::<Option<Vec<_>>>()
            && args.iter().zip(&f.generics.params).any(|(ty, p)| {
                p.bounds
                    .iter()
                    .any(|bound| !ty.implements_trait(program, env, &bound.substitute(&args)))
            })
        {
            continue;
        }
        items.insert(f.name.clone(), METHOD);
    }
    let mut traits = BTreeSet::new();
    if matches!(
        ty,
        Type::Param(_) | Type::Opaque(..) | Type::AssocProj { .. }
    ) {
        traits.extend(
            types::collect_bound_traits(program, env, ty)
                .into_iter()
                .map(|t| t.trait_id),
        );
    } else {
        let b = program.builtins;
        let prelude = [
            b.copy_trait,
            b.clone_trait,
            b.equal_trait,
            b.hash_trait,
            b.order_trait,
            b.debug_trait,
            b.display_trait,
            b.text_sink_trait,
            b.drop_trait,
        ];
        for (i, tr) in program.traits.iter().enumerate() {
            let id = TraitId(i);
            if !prelude.contains(&id)
                && !names.values().any(|n| match n {
                    Name::Item(span, INTERFACE) => *span == tr.span,
                    Name::Standard(parts) => tr.is_builtin && parts.last() == Some(&tr.name),
                    _ => false,
                })
            {
                continue;
            }
            let implemented = if tr.generics.params.is_empty() {
                ty.implements_trait(
                    program,
                    env,
                    &TraitRef {
                        trait_id: id,
                        args: Vec::new(),
                    },
                )
            } else {
                program
                    .impls
                    .iter()
                    .filter(|imp| imp.trait_ref.trait_id == id)
                    .any(|imp| {
                        let mut bindings = vec![None; imp.generics.params.len()];
                        types::unify_pattern(&imp.target_ty, ty, &mut bindings)
                            && bindings
                                .into_iter()
                                .collect::<Option<Vec<_>>>()
                                .is_some_and(|args| {
                                    ty.implements_trait(
                                        program,
                                        env,
                                        &imp.trait_ref.substitute(&args),
                                    )
                                })
                    })
            };
            if implemented {
                traits.insert(id);
            }
        }
    }
    let mut seen = BTreeSet::new();
    while let Some(id) = traits.pop_first() {
        if !seen.insert(id) {
            continue;
        }
        let tr = &program.traits[id.0];
        traits.extend(tr.supertraits.iter().map(|s| s.trait_id));
        for method in &tr.methods {
            if method.params.first().is_some_and(|p| p.name == "self") {
                items.entry(method.name.clone()).or_insert(METHOD);
            }
        }
    }
    items
}
