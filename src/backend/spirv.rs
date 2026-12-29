//! Direct Vulkan shader lowering from the specialized checked program.
//!
//! Set 0 uses word-addressed storage buffers. Binding 0 holds an interleaved
//! (element count, scalar byte offset) table followed by inline values; each
//! device buffer uses its argument number + 1. This preserves the native byte
//! ABI without requiring scalar-block layout, narrow storage, or pointer
//! capabilities. Subword writes use masked word atomics, since two checked
//! disjoint elements can share a physical word.
use crate::checked::gpu::{GpuOp, GpuType};
use crate::checked::*;
use crate::diag::{DiagClass, Diagnostic, Result, Span};
use std::collections::{BTreeMap, BTreeSet};

mod float;
use super::gpu_abi::{VULKAN_ARG_WORDS, VULKAN_COMPUTE_WIDTH as COMPUTE_WIDTH};
use float::FloatOp;

#[repr(u16)]
#[derive(Clone, Copy)]
enum Op {
    Capability = 17,
    ExtInstImport = 11,
    ExtInst = 12,
    MemoryModel = 14,
    EntryPoint = 15,
    ExecutionMode = 16,
    Decorate = 71,
    MemberDecorate = 72,
    TypeVoid = 19,
    TypeBool = 20,
    TypeInt = 21,
    TypeFloat = 22,
    TypeVector = 23,
    TypeArray = 28,
    TypeRuntimeArray = 29,
    TypeStruct = 30,
    TypePointer = 32,
    TypeFunction = 33,
    ConstantTrue = 41,
    ConstantFalse = 42,
    Constant = 43,
    ConstantNull = 46,
    Function = 54,
    FunctionParameter = 55,
    FunctionEnd = 56,
    FunctionCall = 57,
    Variable = 59,
    Load = 61,
    Store = 62,
    AccessChain = 65,
    CompositeConstruct = 80,
    CompositeExtract = 81,
    Bitcast = 124,
    IAdd = 128,
    ISub = 130,
    IMul = 132,
    UDiv = 134,
    SDiv = 135,
    UMod = 137,
    SRem = 138,
    FAdd = 129,
    FSub = 131,
    FMul = 133,
    SNegate = 126,
    Not = 200,
    LogicalNot = 168,
    LogicalAnd = 167,
    LogicalOr = 166,
    LogicalEqual = 164,
    LogicalNotEqual = 165,
    Select = 169,
    IEqual = 170,
    INotEqual = 171,
    UGreaterThan = 172,
    SGreaterThan = 173,
    UGreaterThanEqual = 174,
    SGreaterThanEqual = 175,
    ULessThan = 176,
    SLessThan = 177,
    ULessThanEqual = 178,
    SLessThanEqual = 179,
    ShiftRightLogical = 194,
    ShiftRightArithmetic = 195,
    ShiftLeftLogical = 196,
    BitwiseOr = 197,
    BitwiseXor = 198,
    BitwiseAnd = 199,
    BitCount = 205,
    UConvert = 113,
    SConvert = 114,
    ControlBarrier = 224,
    AtomicLoad = 227,
    AtomicIAdd = 234,
    AtomicAnd = 240,
    AtomicOr = 241,
    LoopMerge = 246,
    SelectionMerge = 247,
    Label = 248,
    Branch = 249,
    BranchConditional = 250,
    Return = 253,
    ReturnValue = 254,
    Unreachable = 255,
}

const FUNCTION: u32 = 7;
const WORKGROUP: u32 = 4;
const STORAGE: u32 = 12;
const INPUT: u32 = 1;
const DEVICE_SCOPE: u32 = 1;
const WORKGROUP_SCOPE: u32 = 2;
const ENTRY: &str = "vero_kernel";
type Id = u32;

fn instruction(words: &mut Vec<u32>, op: Op, args: &[u32]) {
    words.push((u32::try_from(args.len() + 1).unwrap() << 16) | op as u32);
    words.extend_from_slice(args);
}

fn string(s: &str) -> Vec<u32> {
    let mut padded = s.as_bytes().to_vec();
    padded.resize((s.len() + 1).next_multiple_of(4), 0);
    padded
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect()
}

pub(super) fn bytes(words: Vec<u32>) -> Vec<u8> {
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

fn unsupported(span: Span) -> Diagnostic {
    Diagnostic::new(
        "V0611",
        DiagClass::ImplementationLimit,
        "checked operation has no native Vulkan lowering",
    )
    .at(span)
}

struct Module<'p> {
    program: &'p CheckedProgram,
    next: Id,
    declarations: Vec<u32>,
    annotations: Vec<u32>,
    globals: Vec<u32>,
    functions: Vec<u32>,
    types: BTreeMap<(u16, Vec<u32>), Id>,
    capabilities: BTreeSet<u32>,
    bindings: BTreeMap<u32, Id>,
    inputs: BTreeMap<u32, Id>,
    scratch: BTreeMap<Id, (Id, u32)>,
    scratch_bytes: u64,
    glsl: Option<Id>,
    float_functions: BTreeMap<(FloatOp, Type, Type), Id>,
}

impl<'p> Module<'p> {
    fn new(program: &'p CheckedProgram) -> Self {
        Self {
            program,
            next: 1,
            declarations: vec![],
            annotations: vec![],
            globals: vec![],
            functions: vec![],
            types: BTreeMap::new(),
            capabilities: BTreeSet::from([1]),
            bindings: BTreeMap::new(),
            inputs: BTreeMap::new(),
            scratch: BTreeMap::new(),
            scratch_bytes: 0,
            glsl: None,
            float_functions: BTreeMap::new(),
        }
    }
    fn id(&mut self) -> Id {
        let id = self.next;
        self.next += 1;
        id
    }
    fn declare(&mut self, op: Op, ty: Option<Id>, args: &[u32]) -> Id {
        let mut key = Vec::from(ty.as_slice());
        key.extend(args);
        let key = (op as u16, key);
        if let Some(id) = self.types.get(&key) {
            return *id;
        }
        let id = self.id();
        let mut operands = Vec::from(ty.as_slice());
        operands.push(id);
        operands.extend(args);
        instruction(&mut self.declarations, op, &operands);
        self.types.insert(key, id);
        id
    }
    fn ty(&mut self, t: &Type, span: Span) -> Result<Id> {
        if let Some(kind) = self.program.gpu.kind(t) {
            return match kind {
                GpuType::Grid | GpuType::Block => self.ty(&Type::Bool, span),
                GpuType::Tile | GpuType::TileRow => Ok(self.int(false, false)),
                _ => Err(unsupported(span)),
            };
        }
        let id = match t {
            Type::Void | Type::Never => self.declare(Op::TypeVoid, None, &[]),
            Type::Bool => self.declare(Op::TypeBool, None, &[]),
            Type::I8 | Type::I16 | Type::I32 => self.int(false, true),
            Type::U8 | Type::U16 | Type::U32 => self.int(false, false),
            Type::Int | Type::I64 | Type::Index(_) => self.int(true, true),
            Type::UInt | Type::U64 => self.int(true, false),
            Type::F32 => self.declare(Op::TypeFloat, None, &[32]),
            Type::F64 => {
                self.capabilities.insert(10); // Float64
                self.declare(Op::TypeFloat, None, &[64])
            }
            Type::Tuple(_) | Type::Struct(..) => {
                let fields = fields(self.program, t);
                let ids = fields
                    .into_iter()
                    .map(|t| self.ty(t, span))
                    .collect::<Result<Vec<_>>>()?;
                self.declare(Op::TypeStruct, None, &ids)
            }
            Type::Array { .. } | Type::Simd(..) | Type::Mask(_) => {
                let (t, n) = lanes(t).unwrap();
                let n = u32::try_from(n).map_err(|_| unsupported(span))?;
                let elem = self.ty(t, span)?;
                self.array(elem, n)
            }
            Type::Enum(..) | Type::Option(_) | Type::Result { .. } => {
                let mut ids = vec![self.int(false, false)];
                for variant in super::layout::variants(self.program, t) {
                    let fields = super::layout::variant_fields(self.program, t, variant);
                    let payload = fields
                        .into_iter()
                        .map(|f| self.ty(f, span))
                        .collect::<Result<Vec<_>>>()?;
                    ids.push(self.declare(Op::TypeStruct, None, &payload));
                }
                self.declare(Op::TypeStruct, None, &ids)
            }
            _ => return Err(unsupported(span)),
        };
        Ok(id)
    }
    fn int(&mut self, wide: bool, signed: bool) -> Id {
        if wide {
            self.capabilities.insert(11);
        } // Int64
        self.declare(
            Op::TypeInt,
            None,
            &[if wide { 64 } else { 32 }, u32::from(signed)],
        )
    }
    fn literal(&mut self, t: &Type, value: &Constant, span: Span) -> Result<Id> {
        let ty = self.ty(t, span)?;
        Ok(match value {
            Constant::Bool(v) => self.declare(
                if *v {
                    Op::ConstantTrue
                } else {
                    Op::ConstantFalse
                },
                Some(ty),
                &[],
            ),
            Constant::Integer(v) => {
                let bits = *v as u64;
                let words = [bits as u32, (bits >> 32) as u32];
                self.declare(Op::Constant, Some(ty), &words[..1 + usize::from(wide(t))])
            }
            Constant::Float(v) => {
                let bits = v.to_bits();
                let words = if *t == Type::F32 {
                    vec![(*v as f32).to_bits()]
                } else {
                    vec![bits as u32, (bits >> 32) as u32]
                };
                self.declare(Op::Constant, Some(ty), &words)
            }
            _ => return Err(unsupported(span)),
        })
    }
    fn u(&mut self, n: u32) -> Id {
        let t = self.int(false, false);
        self.declare(Op::Constant, Some(t), &[n])
    }
    fn i64(&mut self, n: u64) -> Id {
        let t = self.int(true, true);
        self.declare(Op::Constant, Some(t), &[n as u32, (n >> 32) as u32])
    }
    fn zero(&mut self, ty: Id) -> Id {
        self.declare(Op::ConstantNull, Some(ty), &[])
    }
    fn array(&mut self, elem: Id, n: u32) -> Id {
        if n == 0 {
            return self.declare(Op::TypeStruct, None, &[]);
        }
        let count = self.u(n);
        self.declare(Op::TypeArray, None, &[elem, count])
    }
    fn ptr(&mut self, storage: u32, ty: Id) -> Id {
        self.declare(Op::TypePointer, None, &[storage, ty])
    }
    fn decorate(&mut self, args: &[u32]) {
        instruction(&mut self.annotations, Op::Decorate, args);
    }
    fn binding(&mut self, binding: u32) -> Id {
        if let Some(id) = self.bindings.get(&binding) {
            return *id;
        }
        let word = self.int(false, false);
        let array = self.declare(Op::TypeRuntimeArray, None, &[word]);
        let block = self.declare(Op::TypeStruct, None, &[array]);
        if self.bindings.is_empty() {
            self.decorate(&[array, 6, 4]); // ArrayStride
            self.decorate(&[block, 2]); // Block
            instruction(
                &mut self.annotations,
                Op::MemberDecorate,
                &[block, 0, 35, 0],
            ); // Offset
        }
        let ptr = self.ptr(STORAGE, block);
        let id = self.id();
        instruction(&mut self.globals, Op::Variable, &[ptr, id, STORAGE]);
        self.decorate(&[id, 34, 0]); // DescriptorSet
        self.decorate(&[id, 33, binding]); // Binding
        self.bindings.insert(binding, id);
        id
    }
    fn builtin(&mut self, builtin: u32) -> (Id, Id) {
        let word = self.int(false, false);
        let vector = self.declare(Op::TypeVector, None, &[word, 3]);
        if let Some(id) = self.inputs.get(&builtin) {
            return (*id, vector);
        }
        let ptr = self.ptr(INPUT, vector);
        let id = self.id();
        instruction(&mut self.globals, Op::Variable, &[ptr, id, INPUT]);
        self.decorate(&[id, 11, builtin]); // BuiltIn
        self.inputs.insert(builtin, id);
        (id, vector)
    }
    fn shared(&mut self, elem: Id, count: u32, size: u64, span: Span) -> Result<(Id, u32)> {
        self.scratch_bytes = u64::from(count)
            .checked_mul(size)
            .and_then(|n| n.checked_next_multiple_of(8))
            .and_then(|n| self.scratch_bytes.checked_add(n))
            .filter(|n| *n <= 16384) // The Vulkan 1.1 minimum shared-memory limit.
            .ok_or_else(|| unsupported(span))?;
        let (id, offset) = if let Some(slot) = self.scratch.get_mut(&elem) {
            let offset = slot.1;
            slot.1 = offset.checked_add(count).ok_or_else(|| unsupported(span))?;
            (slot.0, offset)
        } else {
            let id = self.id();
            self.scratch.insert(elem, (id, count));
            (id, 0)
        };
        Ok((id, offset))
    }
    fn finish(mut self, entry: Id, shape: [u32; 2]) -> Vec<u32> {
        for (elem, (id, n)) in std::mem::take(&mut self.scratch) {
            let array = self.array(elem, n);
            let ptr = self.ptr(WORKGROUP, array);
            instruction(&mut self.globals, Op::Variable, &[ptr, id, WORKGROUP]);
        }
        let mut words = vec![0x0723_0203, 0x0001_0300, 0, self.next, 0];
        for cap in self.capabilities {
            instruction(&mut words, Op::Capability, &[cap]);
        }
        if let Some(glsl) = self.glsl {
            let mut args = vec![glsl];
            args.extend(string("GLSL.std.450"));
            instruction(&mut words, Op::ExtInstImport, &args);
        }
        instruction(&mut words, Op::MemoryModel, &[0, 1]); // Logical, GLSL450
        let mut operands = vec![5, entry]; // GLCompute
        operands.extend(string(ENTRY));
        operands.extend(self.inputs.into_values());
        instruction(&mut words, Op::EntryPoint, &operands);
        instruction(
            &mut words,
            Op::ExecutionMode,
            &[entry, 17, shape[0], shape[1], 1],
        );
        words.extend(self.annotations);
        words.extend(self.declarations);
        words.extend(self.globals);
        words.extend(self.functions);
        words
    }
}

fn fields<'a>(p: &'a CheckedProgram, t: &'a Type) -> Vec<&'a Type> {
    match t {
        Type::Tuple(ts) => ts.iter().collect(),
        Type::Struct(id, _) => p.structs[id.0].fields.iter().map(|f| &f.ty).collect(),
        _ => vec![],
    }
}
fn lanes(t: &Type) -> Option<(&Type, u64)> {
    match t {
        Type::Array { elem, len } | Type::Simd(elem, len) => Some((elem, len.array_length())),
        Type::Mask(len) => Some((&Type::Bool, len.array_length())),
        _ => None,
    }
}
fn wide(t: &Type) -> bool {
    matches!(
        t,
        Type::Int | Type::UInt | Type::I64 | Type::U64 | Type::Index(_)
    )
}
fn signed(t: &Type) -> bool {
    matches!(
        t,
        Type::I8 | Type::I16 | Type::I32 | Type::Int | Type::I64 | Type::Index(_)
    )
}
fn floating(t: &Type) -> bool {
    matches!(t, Type::F32 | Type::F64)
}

#[derive(Clone, Copy)]
struct View {
    binding: u32,
    writable: bool,
}
#[derive(Clone, Copy)]
enum Val {
    Data(Id),
    View(View),
    Void,
}
impl Val {
    fn data(self, span: Span) -> Result<Id> {
        if let Self::Data(id) = self {
            Ok(id)
        } else {
            Err(unsupported(span))
        }
    }
    fn view(self, span: Span) -> Result<View> {
        if let Self::View(v) = self {
            Ok(v)
        } else {
            Err(unsupported(span))
        }
    }
}
#[derive(Clone, Copy)]
enum Place {
    Local(Id),
    View(View),
    // The element index guards the complete root access. The byte offset
    // additionally incorporates any checked field and array projections.
    Storage(View, Id, Id),
    Shared(Id),
    TileRow(Id),
}

struct Body<'m, 'p> {
    m: &'m mut Module<'p>,
    shape: [u32; 2],
    span: Span,
    code: Vec<u32>,
    variables: Vec<u32>,
    locals: BTreeMap<LocalId, Place>,
    loops: BTreeMap<LoopId, (Id, Id, Option<Id>)>,
    live: bool,
    loop_depth: usize,
}

impl<'m, 'p> Body<'m, 'p> {
    fn new(m: &'m mut Module<'p>, shape: [u32; 2], span: Span, loop_depth: usize) -> Self {
        Self {
            m,
            shape,
            span,
            code: vec![],
            variables: vec![],
            locals: BTreeMap::new(),
            loops: BTreeMap::new(),
            live: true,
            loop_depth,
        }
    }
    fn raw(&mut self, op: Op, operands: &[u32]) {
        debug_assert!(self.live);
        instruction(&mut self.code, op, operands);
    }
    fn op(&mut self, op: Op, ty: Id, args: &[u32]) -> Id {
        let id = self.m.id();
        let mut operands = vec![ty, id];
        operands.extend(args);
        self.raw(op, &operands);
        id
    }
    fn word(&mut self, op: Op, a: Id, b: Id) -> Id {
        let ty = self.m.int(false, false);
        self.op(op, ty, &[a, b])
    }
    fn long(&mut self, op: Op, a: Id, b: Id) -> Id {
        let ty = self.m.int(true, true);
        self.op(op, ty, &[a, b])
    }
    fn word_const(&mut self, op: Op, a: Id, b: u32) -> Id {
        let b = self.m.u(b);
        self.word(op, a, b)
    }
    fn ibool(&mut self, op: Op, a: Id, b: Id) -> Id {
        let ty = self.m.declare(Op::TypeBool, None, &[]);
        self.op(op, ty, &[a, b])
    }
    fn slot(&mut self, ty: Id) -> Id {
        let ptr = self.m.ptr(FUNCTION, ty);
        let id = self.m.id();
        instruction(&mut self.variables, Op::Variable, &[ptr, id, FUNCTION]);
        id
    }
    fn spill(&mut self, ty: Id, value: Id) -> Id {
        let slot = self.slot(ty);
        self.store(slot, value);
        slot
    }
    fn store(&mut self, address: Id, value: Id) {
        self.raw(Op::Store, &[address, value]);
    }
    fn load(&mut self, ty: Id, ptr: Id) -> Id {
        self.op(Op::Load, ty, &[ptr])
    }
    fn access(&mut self, storage: u32, ty: Id, ptr: Id, indices: &[Id]) -> Id {
        let ty = self.m.ptr(storage, ty);
        let mut args = vec![ptr];
        args.extend(indices);
        self.op(Op::AccessChain, ty, &args)
    }
    fn terminate(&mut self, op: Op, args: &[u32]) {
        self.raw(op, args);
        self.live = false;
    }
    fn jump(&mut self, dest: Id) {
        if self.live {
            self.terminate(Op::Branch, &[dest]);
        }
    }
    fn label(&mut self, id: Id) {
        debug_assert!(!self.live);
        self.live = true;
        self.raw(Op::Label, &[id]);
    }
    fn branch(&mut self, cond: Id, yes: Id, no: Id) {
        self.terminate(Op::BranchConditional, &[cond, yes, no]);
    }
    fn choose(
        &mut self,
        cond: Id,
        yes: impl FnOnce(&mut Self) -> Result<()>,
        no: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let [yes_id, no_id, end] = std::array::from_fn(|_| self.m.id());
        self.raw(Op::SelectionMerge, &[end, 0]);
        self.branch(cond, yes_id, no_id);
        self.label(yes_id);
        yes(self)?;
        let yes_live = self.live;
        self.jump(end);
        self.label(no_id);
        no(self)?;
        let no_live = self.live;
        self.jump(end);
        self.label(end);
        if !yes_live && !no_live {
            self.terminate(Op::Unreachable, &[]);
        }
        Ok(())
    }
    fn when(&mut self, cond: Id, yes: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        self.choose(cond, yes, |_| Ok(()))
    }
    fn looped(
        &mut self,
        targets: Option<(LoopId, Option<Id>)>,
        test: impl FnOnce(&mut Self) -> Result<Id>,
        work: impl FnOnce(&mut Self, Id) -> Result<()>,
        increment: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        let [head, check, body, next, end] = std::array::from_fn(|_| self.m.id());
        self.jump(head);
        self.label(head);
        self.raw(Op::LoopMerge, &[end, next, 0]);
        self.jump(check);
        self.label(check);
        if let Some((id, slot)) = targets {
            self.loops.insert(id, (next, end, slot));
        }
        let cond = test(self)?;
        self.branch(cond, body, end);
        self.label(body);
        self.loop_depth += 1;
        work(self, end)?;
        self.loop_depth -= 1;
        self.jump(next);
        self.label(next);
        increment(self)?;
        self.jump(head);
        self.label(end);
        if let Some((id, _)) = targets {
            self.loops.remove(&id);
        }
        Ok(())
    }
    fn count(
        &mut self,
        start: Id,
        end: Id,
        step: Id,
        work: impl FnOnce(&mut Self, Id) -> Result<()>,
    ) -> Result<()> {
        let ty = self.m.int(false, false);
        let cursor = self.spill(ty, start);
        self.looped(
            None,
            |s| {
                let i = s.load(ty, cursor);
                Ok(s.ibool(Op::ULessThan, i, end))
            },
            |s, _| {
                let i = s.load(ty, cursor);
                work(s, i)
            },
            |s| {
                let i = s.load(ty, cursor);
                let j = s.word(Op::IAdd, i, step);
                s.store(cursor, j);
                Ok(())
            },
        )
    }
    fn barrier(&mut self) {
        let scope = self.m.u(WORKGROUP_SCOPE);
        let semantics = self.m.u(0x108); // AcquireRelease | WorkgroupMemory
        self.raw(Op::ControlBarrier, &[scope, scope, semantics]);
    }
    fn coord(&mut self, builtin: u32, axis: u32) -> Id {
        let (id, vector) = self.m.builtin(builtin);
        let value = self.load(vector, id);
        let word = self.m.int(false, false);
        self.op(Op::CompositeExtract, word, &[value, axis])
    }
    fn widen(&mut self, u: Id) -> Id {
        let ty = self.m.int(true, false);
        let u = self.op(Op::UConvert, ty, &[u]);
        let ty = self.m.int(true, true);
        self.op(Op::Bitcast, ty, &[u])
    }
    fn narrow(&mut self, i: Id) -> Id {
        let ty = self.m.int(false, false);
        self.op(Op::UConvert, ty, &[i])
    }
    fn word_ptr(&mut self, binding: u32, index: Id) -> Id {
        let var = self.m.binding(binding);
        let word = self.m.int(false, false);
        let zero = self.m.u(0);
        self.access(STORAGE, word, var, &[zero, index])
    }
    fn word_load(&mut self, binding: u32, index: Id, atomic: bool) -> Id {
        let ptr = self.word_ptr(binding, index);
        let ty = self.m.int(false, false);
        if atomic {
            let scope = self.m.u(DEVICE_SCOPE);
            let relaxed = self.m.u(0);
            self.op(Op::AtomicLoad, ty, &[ptr, scope, relaxed])
        } else {
            self.load(ty, ptr)
        }
    }
    fn length(&mut self, view: View) -> Id {
        let index = self.m.u((view.binding - 1) * VULKAN_ARG_WORDS);
        let a = self.word_load(0, index, false);
        let index = self.word_const(Op::IAdd, index, 1);
        let b = self.word_load(0, index, false);
        self.join64(a, b, true)
    }
    fn join64(&mut self, lo: Id, hi: Id, signed: bool) -> Id {
        let ty = self.m.int(true, false);
        let lo = self.op(Op::UConvert, ty, &[lo]);
        let hi = self.op(Op::UConvert, ty, &[hi]);
        let shift = self.m.u(32);
        let hi = self.op(Op::ShiftLeftLogical, ty, &[hi, shift]);
        let value = self.op(Op::BitwiseOr, ty, &[lo, hi]);
        if signed {
            let ty = self.m.int(true, true);
            self.op(Op::Bitcast, ty, &[value])
        } else {
            value
        }
    }
    fn scalar(&mut self, argument: u32, ty: &Type) -> Result<Id> {
        let index = self.m.u(argument * VULKAN_ARG_WORDS + 2);
        let offset = self.word_load(0, index, false);
        self.unpack(
            View {
                binding: 0,
                writable: false,
            },
            offset,
            ty,
        )
    }
    fn finish(mut self, ret: Id, params: &[(Id, Id)]) -> Id {
        let types: Vec<_> = std::iter::once(ret)
            .chain(params.iter().map(|(ty, _)| *ty))
            .collect();
        let signature = self.m.declare(Op::TypeFunction, None, &types);
        let id = self.m.id();
        let entry = self.m.id();
        instruction(
            &mut self.m.functions,
            Op::Function,
            &[ret, id, 0, signature],
        );
        for (ty, p) in params {
            instruction(&mut self.m.functions, Op::FunctionParameter, &[*ty, *p]);
        }
        instruction(&mut self.m.functions, Op::Label, &[entry]);
        self.m.functions.append(&mut self.variables);
        self.m.functions.append(&mut self.code);
        instruction(&mut self.m.functions, Op::FunctionEnd, &[]);
        id
    }
}

impl Body<'_, '_> {
    fn offset(&mut self, base: Id, off: u64) -> Result<Id> {
        if off == 0 {
            return Ok(base);
        }
        let off = u32::try_from(off).map_err(|_| unsupported(self.span))?;
        Ok(self.word_const(Op::IAdd, base, off))
    }
    fn transfer_fields(&self, ty: &Type) -> Vec<(usize, u64, Type)> {
        let mut offset = 0_u64;
        fields(self.m.program, ty)
            .into_iter()
            .enumerate()
            .map(|(i, t)| {
                let l = super::layout::layout_of(self.m.program, t);
                offset = offset.next_multiple_of(l.align);
                let off = offset;
                offset += l.size;
                (i, off, t.clone())
            })
            .collect()
    }
    fn unpack(&mut self, view: View, offset: Id, ty: &Type) -> Result<Id> {
        let st = self.m.ty(ty, self.span)?;
        if matches!(ty, Type::Tuple(_) | Type::Struct(..)) {
            let mut items = vec![];
            for (_, off, t) in self.transfer_fields(ty) {
                let off = self.offset(offset, off)?;
                items.push(self.unpack(view, off, &t)?);
            }
            return Ok(self.op(Op::CompositeConstruct, st, &items));
        }
        if let Some((elem, n)) = lanes(ty) {
            let stride = super::layout::layout_of(self.m.program, elem).size;
            let mut items = vec![];
            // A composite instruction's word count is 16 bits.
            if n > 4096 {
                return Err(unsupported(self.span));
            }
            for i in 0..n {
                let off = self.offset(offset, i * stride)?;
                items.push(self.unpack(view, off, elem)?);
            }
            return Ok(self.op(Op::CompositeConstruct, st, &items));
        }
        if !is_scalar(ty) {
            return self.unpack_sum(view, offset, ty);
        }
        let size = super::layout::layout_of(self.m.program, ty).size;
        let index = self.word_const(Op::ShiftRightLogical, offset, 2);
        let mut bits = self.word_load(view.binding, index, view.writable && size < 4);
        if size == 8 {
            let next = self.word_const(Op::IAdd, index, 1);
            let high = self.word_load(view.binding, next, false);
            bits = self.join64(bits, high, false);
        } else if size < 4 {
            let sub = self.word_const(Op::BitwiseAnd, offset, 3);
            let shift = self.word_const(Op::ShiftLeftLogical, sub, 3);
            bits = self.word(Op::ShiftRightLogical, bits, shift);
            bits = self.word_const(Op::BitwiseAnd, bits, (1 << (size * 8)) - 1);
        }
        if *ty == Type::Bool {
            // LLVM stores logical i1 values in a byte, with only bit 0 defined.
            let bits = self.word_const(Op::BitwiseAnd, bits, 1);
            let zero = self.m.u(0);
            return Ok(self.ibool(Op::INotEqual, bits, zero));
        }
        let unsigned = self.m.int(size == 8, false);
        let value = if unsigned == st {
            bits
        } else {
            self.op(Op::Bitcast, st, &[bits])
        };
        Ok(self.normalize(ty, st, value))
    }
    fn pack(&mut self, view: View, offset: Id, ty: &Type, value: Id) -> Result<()> {
        if matches!(ty, Type::Tuple(_) | Type::Struct(..)) {
            for (i, off, t) in self.transfer_fields(ty) {
                let off = self.offset(offset, off)?;
                let st = self.m.ty(&t, self.span)?;
                let field = self.op(Op::CompositeExtract, st, &[value, i as u32]);
                self.pack(view, off, &t, field)?;
            }
            return Ok(());
        }
        if let Some((elem, n)) = lanes(ty) {
            let stride = super::layout::layout_of(self.m.program, elem).size;
            let st = self.m.ty(elem, self.span)?;
            if n > 4096 {
                return Err(unsupported(self.span));
            }
            for i in 0..n {
                let off = self.offset(offset, i * stride)?;
                let field = self.op(Op::CompositeExtract, st, &[value, i as u32]);
                self.pack(view, off, elem, field)?;
            }
            return Ok(());
        }
        if !is_scalar(ty) {
            return self.pack_sum(view, offset, ty, value);
        }
        let size = super::layout::layout_of(self.m.program, ty).size;
        let unsigned = self.m.int(size == 8, false);
        let st = self.m.ty(ty, self.span)?;
        let bits = if *ty == Type::Bool {
            let one = self.m.u(1);
            let zero = self.m.u(0);
            self.op(Op::Select, unsigned, &[value, one, zero])
        } else if st == unsigned {
            value
        } else {
            self.op(Op::Bitcast, unsigned, &[value])
        };
        let index = self.word_const(Op::ShiftRightLogical, offset, 2);
        let ptr = self.word_ptr(view.binding, index);
        if size == 4 {
            self.store(ptr, bits);
        } else if size == 8 {
            let low = self.narrow(bits);
            let shift = self.m.u(32);
            let high = self.op(Op::ShiftRightLogical, unsigned, &[bits, shift]);
            let high = self.narrow(high);
            self.store(ptr, low);
            let index = self.word_const(Op::IAdd, index, 1);
            let ptr = self.word_ptr(view.binding, index);
            self.store(ptr, high);
        } else {
            let mask = (1 << (size * 8)) - 1;
            let bits = self.word_const(Op::BitwiseAnd, bits, mask);
            let sub = self.word_const(Op::BitwiseAnd, offset, 3);
            let shift = self.word_const(Op::ShiftLeftLogical, sub, 3);
            let bits = self.word(Op::ShiftLeftLogical, bits, shift);
            let mask = self.m.u(mask);
            let mask = self.word(Op::ShiftLeftLogical, mask, shift);
            let keep = self.op(Op::Not, unsigned, &[mask]);
            let scope = self.m.u(DEVICE_SCOPE);
            let relaxed = self.m.u(0);
            self.op(Op::AtomicAnd, unsigned, &[ptr, scope, relaxed, keep]);
            self.op(Op::AtomicOr, unsigned, &[ptr, scope, relaxed, bits]);
        }
        Ok(())
    }
    fn sum_layout(&self, ty: &Type) -> (u64, Vec<(VariantId, Vec<Type>)>) {
        let variants: Vec<_> = super::layout::variants(self.m.program, ty)
            .into_iter()
            .map(|v| {
                (
                    v,
                    super::layout::variant_fields(self.m.program, ty, v)
                        .into_iter()
                        .cloned()
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        let align = variants
            .iter()
            .flat_map(|(_, f)| f)
            .map(|t| super::layout::layout_of(self.m.program, t).align)
            .max()
            .unwrap_or(1);
        (4_u64.next_multiple_of(align), variants)
    }
    fn unpack_sum(&mut self, view: View, offset: Id, ty: &Type) -> Result<Id> {
        let (payload, variants) = self.sum_layout(ty);
        if variants.is_empty() {
            return Err(unsupported(self.span));
        }
        let tag = self.unpack(view, offset, &Type::U32)?;
        let payload = self.offset(offset, payload)?;
        let mut items = vec![tag];
        for (v, fields) in variants {
            let tuple = Type::Tuple(fields);
            let st = self.m.ty(&tuple, self.span)?;
            let zero = self.m.zero(st);
            let dest = self.spill(st, zero);
            let n = self.m.u(super::layout::variant_tag(v));
            let valid = self.ibool(Op::IEqual, tag, n);
            self.when(valid, |s| {
                let value = s.unpack(view, payload, &tuple)?;
                s.store(dest, value);
                Ok(())
            })?;
            items.push(self.load(st, dest));
        }
        let st = self.m.ty(ty, self.span)?;
        Ok(self.op(Op::CompositeConstruct, st, &items))
    }
    fn pack_sum(&mut self, view: View, offset: Id, ty: &Type, value: Id) -> Result<()> {
        let (payload, variants) = self.sum_layout(ty);
        if variants.is_empty() {
            return Err(unsupported(self.span));
        }
        let word = self.m.int(false, false);
        let tag = self.op(Op::CompositeExtract, word, &[value, 0]);
        self.pack(view, offset, &Type::U32, tag)?;
        let payload = self.offset(offset, payload)?;
        for (i, (v, fields)) in variants.into_iter().enumerate() {
            let tuple = Type::Tuple(fields);
            let st = self.m.ty(&tuple, self.span)?;
            let n = self.m.u(super::layout::variant_tag(v));
            let valid = self.ibool(Op::IEqual, tag, n);
            self.when(valid, |s| {
                let value = s.op(Op::CompositeExtract, st, &[value, i as u32 + 1]);
                s.pack(view, payload, &tuple, value)
            })?;
        }
        Ok(())
    }
    fn normalize(&mut self, ty: &Type, st: Id, value: Id) -> Id {
        match ty {
            Type::U8 => self.word_const(Op::BitwiseAnd, value, 0xff),
            Type::U16 => self.word_const(Op::BitwiseAnd, value, 0xffff),
            Type::I8 | Type::I16 => {
                let shift = self.m.u(if *ty == Type::I8 { 24 } else { 16 });
                let left = self.op(Op::ShiftLeftLogical, st, &[value, shift]);
                self.op(Op::ShiftRightArithmetic, st, &[left, shift])
            }
            _ => value,
        }
    }
    fn byte_index(&mut self, index: Id, ty: &Type) -> Result<Id> {
        let stride = u32::try_from(super::layout::layout_of(self.m.program, ty).size)
            .map_err(|_| unsupported(self.span))?;
        Ok(self.word_const(Op::IMul, index, stride))
    }
    fn valid(&mut self, view: View, ix: Id) -> Id {
        // A negative i64 has a large unsigned representation. The logical
        // length is nonnegative and runtime storage admission bounds the byte offset.
        let len = self.length(view);
        self.ibool(Op::ULessThan, ix, len)
    }
    fn read_view(&mut self, view: View, ix: Id, ty: &Type) -> Result<Id> {
        let i = self.narrow(ix);
        let offset = self.byte_index(i, ty)?;
        self.read_at(view, ix, offset, ty)
    }
    fn read_at(&mut self, view: View, ix: Id, offset: Id, ty: &Type) -> Result<Id> {
        let st = self.m.ty(ty, self.span)?;
        let zero = self.m.zero(st);
        let dest = self.spill(st, zero);
        let valid = self.valid(view, ix);
        self.when(valid, |s| {
            let v = s.unpack(view, offset, ty)?;
            s.store(dest, v);
            Ok(())
        })?;
        Ok(self.load(st, dest))
    }
    fn write_view(&mut self, view: View, ix: Id, ty: &Type, value: Id) -> Result<()> {
        let i = self.narrow(ix);
        let offset = self.byte_index(i, ty)?;
        self.write_at(view, ix, offset, ty, value)
    }
    fn write_at(&mut self, view: View, ix: Id, offset: Id, ty: &Type, value: Id) -> Result<()> {
        let valid = self.valid(view, ix);
        self.when(valid, |s| s.pack(view, offset, ty, value))
    }
    fn integer(&mut self, op: IntegerOp, ty: &Type, a: Id, b: Option<Id>) -> Result<Id> {
        use IntegerOp::*;
        if let Type::Simd(lane, n) = ty {
            return self.map_lanes(ty, n.array_length(), |s, i| {
                let left = s.extract(a, i, lane)?;
                let right = b.map(|v| s.extract(v, i, lane)).transpose()?;
                s.integer(op, lane, left, right)
            });
        }
        let (signed, width) = ty.integer_layout().unwrap();
        let st = self.m.ty(ty, self.span)?;
        if op == CountOnes {
            // Vulkan counts 32-bit words. Ignore sign extension of narrow
            // lanes, and sum both halves of a 64-bit input.
            let word = self.m.int(false, false);
            if width == 64 {
                let low = self.narrow(a);
                let shift = self.m.u(32);
                let high = self.op(Op::ShiftRightLogical, st, &[a, shift]);
                let high = self.narrow(high);
                let lo = self.op(Op::BitCount, word, &[low]);
                let hi = self.op(Op::BitCount, word, &[high]);
                let count = self.word(Op::IAdd, lo, hi);
                return Ok(if signed {
                    self.widen(count)
                } else {
                    self.op(Op::UConvert, st, &[count])
                });
            }
            let input = if signed && width < 32 {
                let mask = self
                    .m
                    .literal(ty, &Constant::Integer((1 << width) - 1), self.span)?;
                self.op(Op::BitwiseAnd, st, &[a, mask])
            } else {
                a
            };
            return Ok(self.op(Op::BitCount, st, &[input]));
        }
        let mut b = b.expect("checked binary integer operation");
        if matches!(op, WrappingShl | WrappingShr) {
            let mask = self
                .m
                .literal(ty, &Constant::Integer((width - 1).into()), self.span)?;
            b = self.op(Op::BitwiseAnd, st, &[b, mask]);
        }
        let binary = match op {
            WrappingAdd => BinaryOp::Add,
            WrappingSub => BinaryOp::Sub,
            WrappingMul => BinaryOp::Mul,
            WrappingShl => BinaryOp::Shl,
            WrappingShr => BinaryOp::Shr,
            CountOnes => unreachable!(),
        };
        self.binary(binary, ty, a, b)
    }

    fn binary(&mut self, op: BinaryOp, ty: &Type, a: Id, b: Id) -> Result<Id> {
        use BinaryOp::*;
        let cmp = matches!(op, Eq | Ne | Lt | Le | Gt | Ge | And | Or);
        if let Type::Simd(lane, n) = ty {
            return self.map_lanes(ty, n.array_length(), |s, i| {
                let a = s.extract(a, i, lane)?;
                let b = s.extract(b, i, lane)?;
                s.binary(op, lane, a, b)
            });
        }
        if !is_scalar(ty) {
            return Err(unsupported(self.span));
        }
        if floating(ty) {
            if cmp {
                return self.float_compare(ty, op, a, b);
            }
            let op = match op {
                Add => FloatOp::Add,
                Sub => FloatOp::Sub,
                Mul => FloatOp::Mul,
                Div => FloatOp::Div,
                Rem => FloatOp::Rem,
                _ => return Err(unsupported(self.span)),
            };
            return self.strict(op, ty, ty, &[a, b]);
        }
        let inst = match (op, signed(ty), *ty == Type::Bool) {
            (And, ..) => Op::LogicalAnd,
            (Or, ..) => Op::LogicalOr,
            (Eq, _, true) => Op::LogicalEqual,
            (Ne, _, true) => Op::LogicalNotEqual,
            (Eq, ..) => Op::IEqual,
            (Ne, ..) => Op::INotEqual,
            (Add, ..) => Op::IAdd,
            (Sub, ..) => Op::ISub,
            (Mul, ..) => Op::IMul,
            (Div, true, _) => Op::SDiv,
            (Div, ..) => Op::UDiv,
            (Rem, true, _) => Op::SRem,
            (Rem, ..) => Op::UMod,
            (Lt, true, _) => Op::SLessThan,
            (Lt, ..) => Op::ULessThan,
            (Le, true, _) => Op::SLessThanEqual,
            (Le, ..) => Op::ULessThanEqual,
            (Gt, true, _) => Op::SGreaterThan,
            (Gt, ..) => Op::UGreaterThan,
            (Ge, true, _) => Op::SGreaterThanEqual,
            (Ge, ..) => Op::UGreaterThanEqual,
            (Shl, ..) => Op::ShiftLeftLogical,
            (Shr, true, _) => Op::ShiftRightArithmetic,
            (Shr, ..) => Op::ShiftRightLogical,
            (BitAnd, ..) if *ty == Type::Bool => Op::LogicalAnd,
            (BitOr, ..) if *ty == Type::Bool => Op::LogicalOr,
            (BitXor, ..) if *ty == Type::Bool => Op::LogicalNotEqual,
            (BitAnd, ..) => Op::BitwiseAnd,
            (BitOr, ..) => Op::BitwiseOr,
            (BitXor, ..) => Op::BitwiseXor,
        };
        let result = self.m.ty(if cmp { &Type::Bool } else { ty }, self.span)?;
        let value = self.op(inst, result, &[a, b]);
        Ok(if cmp {
            value
        } else {
            self.normalize(ty, result, value)
        })
    }
    fn unary(&mut self, op: UnaryOp, ty: &Type, a: Id) -> Result<Id> {
        let st = self.m.ty(ty, self.span)?;
        let inst = match op {
            UnaryOp::Not => Op::LogicalNot,
            UnaryOp::BitNot if *ty == Type::Bool => Op::LogicalNot,
            UnaryOp::BitNot => Op::Not,
            UnaryOp::Negate if floating(ty) => return self.float_negate(ty, a),
            UnaryOp::Negate => Op::SNegate,
        };
        let v = self.op(inst, st, &[a]);
        Ok(self.normalize(ty, st, v))
    }
}

fn is_scalar(ty: &Type) -> bool {
    matches!(
        ty,
        Type::Bool
            | Type::I8
            | Type::U8
            | Type::I16
            | Type::U16
            | Type::I32
            | Type::U32
            | Type::F32
            | Type::F64
    ) || wide(ty)
}

impl Body<'_, '_> {
    fn read_place(&mut self, p: Place, ty: &Type) -> Result<Val> {
        Ok(match p {
            Place::View(view) => Val::View(view),
            Place::Storage(view, ix, offset) => Val::Data(self.read_at(view, ix, offset, ty)?),
            Place::TileRow(base) => Val::Data(base),
            Place::Local(ptr) | Place::Shared(ptr) => {
                let st = self.m.ty(ty, self.span)?;
                Val::Data(self.load(st, ptr))
            }
        })
    }
    fn put(&mut self, p: Place, ty: &Type, value: Id) -> Result<()> {
        match p {
            Place::Local(ptr) | Place::Shared(ptr) => {
                self.store(ptr, value);
                Ok(())
            }
            Place::Storage(view, ix, offset) => self.write_at(view, ix, offset, ty, value),
            _ => Err(unsupported(self.span)),
        }
    }
    fn extract(&mut self, value: Id, index: u32, ty: &Type) -> Result<Id> {
        let st = self.m.ty(ty, self.span)?;
        Ok(self.op(Op::CompositeExtract, st, &[value, index]))
    }
    fn place(&mut self, p: &CheckedPlace, f: &CheckedFunction) -> Result<Place> {
        let mut place = *self
            .locals
            .get(&p.root)
            .ok_or_else(|| unsupported(p.span))?;
        let mut ty = &f.locals[p.root.0].ty;
        for part in &p.projections {
            (place, ty) = self.project(place, ty, part, f)?;
        }
        Ok(place)
    }
    fn project<'a>(
        &mut self,
        place: Place,
        ty: &'a Type,
        projection: &Projection,
        f: &CheckedFunction,
    ) -> Result<(Place, &'a Type)>
    where
        Self: 'a,
    {
        let program = self.m.program;
        let (index, elem) = match projection {
            Projection::Field(i) => {
                let elem = *fields(program, ty)
                    .get(*i)
                    .ok_or_else(|| unsupported(self.span))?;
                (self.m.u(*i as u32), elem)
            }
            Projection::Index(expr) => {
                let index = self.expr(expr, f)?.data(expr.span)?;
                match program.gpu.descriptor(ty) {
                    Some((GpuType::Span | GpuType::MutSpan, [elem])) => {
                        let Place::View(view) = place else {
                            return Err(unsupported(self.span));
                        };
                        let i = self.narrow(index);
                        let offset = self.byte_index(i, elem)?;
                        return Ok((Place::Storage(view, index, offset), elem));
                    }
                    Some((GpuType::Tile, [elem, _, c])) => {
                        if let Place::TileRow(base) = place {
                            return Ok((Place::Shared(self.tile_ptr(elem, base, index)?), elem));
                        }
                        let base = self.read_place(place, ty)?.data(self.span)?;
                        let index = self.narrow(index);
                        let index = self.word_const(Op::IMul, index, c.array_length() as u32);
                        let offset = self.word(Op::IAdd, base, index);
                        // The caller needs the checked TileRow type for a following projection.
                        return Ok((Place::TileRow(offset), ty));
                    }
                    Some((GpuType::TileRow, [elem, _])) => {
                        let base = self.read_place(place, ty)?.data(self.span)?;
                        return Ok((Place::Shared(self.tile_ptr(elem, base, index)?), elem));
                    }
                    _ => (index, lanes(ty).ok_or_else(|| unsupported(self.span))?.0),
                }
            }
            _ => return Err(unsupported(self.span)),
        };
        let place = match place {
            Place::Local(slot) | Place::Shared(slot) => {
                let st = self.m.ty(elem, self.span)?;
                if matches!(place, Place::Local(_)) {
                    Place::Local(self.access(FUNCTION, st, slot, &[index]))
                } else {
                    Place::Shared(self.access(WORKGROUP, st, slot, &[index]))
                }
            }
            Place::Storage(view, ix, offset) => {
                let offset = match projection {
                    Projection::Field(i) => self.offset(offset, self.transfer_fields(ty)[*i].1)?,
                    Projection::Index(expr) => {
                        let i = if wide(&expr.ty) {
                            self.narrow(index)
                        } else if signed(&expr.ty) {
                            let word = self.m.int(false, false);
                            self.op(Op::Bitcast, word, &[index])
                        } else {
                            index
                        };
                        let field = self.byte_index(i, elem)?;
                        self.word(Op::IAdd, offset, field)
                    }
                    _ => unreachable!(),
                };
                Place::Storage(view, ix, offset)
            }
            _ => return Err(unsupported(self.span)),
        };
        Ok((place, elem))
    }
    fn tile_ptr(&mut self, elem: &Type, base: Id, index: Id) -> Result<Id> {
        let st = self.m.ty(elem, self.span)?;
        let var = self
            .m
            .scratch
            .get(&st)
            .ok_or_else(|| unsupported(self.span))?
            .0;
        let index = self.narrow(index);
        let index = self.word(Op::IAdd, base, index);
        Ok(self.access(WORKGROUP, st, var, &[index]))
    }
    fn bind_local(&mut self, id: LocalId, ty: &Type, value: Val) -> Result<()> {
        let slot = match value {
            Val::View(view) => Place::View(view),
            Val::Void => return Ok(()),
            Val::Data(value) => {
                let ty = self.m.ty(ty, self.span)?;
                let slot = match self.locals.get(&id) {
                    Some(Place::Local(slot)) => *slot,
                    _ => self.slot(ty),
                };
                self.store(slot, value);
                Place::Local(slot)
            }
        };
        self.locals.insert(id, slot);
        Ok(())
    }
    fn pattern_children<'a>(
        &mut self,
        p: &'a CheckedPattern,
        value: Id,
    ) -> Result<Vec<(Id, &'a CheckedPattern)>> {
        let mut children = vec![];
        match &p.kind {
            CheckedPatternKind::Tuple(items) => {
                for (i, item) in items.iter().enumerate() {
                    children.push((self.extract(value, i as u32, &item.ty)?, item));
                }
            }
            CheckedPatternKind::Record(_, items) => {
                for (i, item) in items {
                    children.push((self.extract(value, *i as u32, &item.ty)?, item));
                }
            }
            CheckedPatternKind::Variant(variant, items) => {
                let index = self.variant_index(&p.ty, *variant)?;
                let ts = super::layout::variant_fields(self.m.program, &p.ty, *variant)
                    .into_iter()
                    .cloned()
                    .collect();
                let payload = self.extract(value, index, &Type::Tuple(ts))?;
                for (i, item) in items {
                    children.push((self.extract(payload, *i as u32, &item.ty)?, item));
                }
            }
            _ => {}
        }
        Ok(children)
    }
    fn sum(
        &mut self,
        ty: &Type,
        tag: Id,
        variant: VariantId,
        payload: &[Id],
        span: Span,
    ) -> Result<Id> {
        let variants = super::layout::variants(self.m.program, ty);
        let mut args = vec![tag];
        for v in variants {
            let t = Type::Tuple(
                super::layout::variant_fields(self.m.program, ty, v)
                    .into_iter()
                    .cloned()
                    .collect(),
            );
            let st = self.m.ty(&t, span)?;
            args.push(if v == variant {
                self.op(Op::CompositeConstruct, st, payload)
            } else {
                self.m.zero(st)
            });
        }
        let st = self.m.ty(ty, span)?;
        Ok(self.op(Op::CompositeConstruct, st, &args))
    }
    fn variant_index(&self, ty: &Type, v: VariantId) -> Result<u32> {
        super::layout::variants(self.m.program, ty)
            .iter()
            .position(|x| *x == v)
            .map(|i| i as u32 + 1)
            .ok_or_else(|| unsupported(self.span))
    }
    fn bind(&mut self, p: &CheckedPattern, value: Val, f: &CheckedFunction) -> Result<()> {
        match p.kind {
            CheckedPatternKind::Bind(id) => self.bind_local(id, &f.locals[id.0].ty, value),
            CheckedPatternKind::Tuple(_)
            | CheckedPatternKind::Record(..)
            | CheckedPatternKind::Variant(..) => {
                for (v, pattern) in self.pattern_children(p, value.data(p.span)?)? {
                    self.bind(pattern, Val::Data(v), f)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn matches(&mut self, p: &CheckedPattern, value: Val) -> Result<Id> {
        use CheckedPatternKind as P;
        let mut test = self.m.literal(&Type::Bool, &Constant::Bool(true), p.span)?;
        match &p.kind {
            P::Literal(lit) => {
                let lit = self.m.literal(&p.ty, lit, p.span)?;
                return self.binary(BinaryOp::Eq, &p.ty, value.data(p.span)?, lit);
            }
            P::IntegerRange(a, b) => {
                let id = value.data(p.span)?;
                let a = self.m.literal(&p.ty, &Constant::Integer(*a), p.span)?;
                let b = self.m.literal(&p.ty, &Constant::Integer(*b), p.span)?;
                let lo = self.binary(BinaryOp::Ge, &p.ty, id, a)?;
                let hi = self.binary(BinaryOp::Le, &p.ty, id, b)?;
                return Ok(self.ibool(Op::LogicalAnd, lo, hi));
            }
            P::Bind(_) | P::Wildcard => return Ok(test),
            P::Variant(v, _) => {
                let tag = self.extract(value.data(p.span)?, 0, &Type::U32)?;
                let n = self.m.u(super::layout::variant_tag(*v));
                test = self.ibool(Op::IEqual, tag, n);
            }
            P::Tuple(_) | P::Record(..) => {}
        }
        for (v, child) in self.pattern_children(p, value.data(p.span)?)? {
            let cond = self.matches(child, Val::Data(v))?;
            test = self.ibool(Op::LogicalAnd, test, cond);
        }
        Ok(test)
    }
    fn block(&mut self, b: &CheckedBlock, f: &CheckedFunction) -> Result<Val> {
        for stmt in &b.statements {
            match stmt {
                CheckedStmt::Bind {
                    pattern,
                    value,
                    otherwise: None,
                } => {
                    let v = self.expr(value, f)?;
                    if self.live {
                        self.bind(pattern, v, f)?;
                    }
                }
                CheckedStmt::Bind {
                    pattern,
                    value,
                    otherwise: Some(otherwise),
                } => {
                    let v = self.expr(value, f)?;
                    let test = self.matches(pattern, v)?;
                    self.choose(
                        test,
                        |s| s.bind(pattern, v, f),
                        |s| {
                            s.block(otherwise, f)?;
                            Ok(())
                        },
                    )?;
                }
                CheckedStmt::Assign { place, op, value } => {
                    let mut v = self.expr(value, f)?.data(value.span)?;
                    let p = self.place(place, f)?;
                    if let Some(op) = op {
                        let old = self.read_place(p, &place.ty)?.data(place.span)?;
                        v = self.binary(*op, &place.ty, old, v)?;
                    }
                    self.put(p, &place.ty, v)?;
                }
                CheckedStmt::Expression(e) => {
                    self.expr(e, f)?;
                }
                _ => return Err(unsupported(b.span)),
            }
            if !self.live {
                return Ok(Val::Void);
            }
        }
        b.tail.as_ref().map_or(Ok(Val::Void), |e| self.expr(e, f))
    }
    fn expr(&mut self, e: &CheckedExpr, f: &CheckedFunction) -> Result<Val> {
        use CheckedExprKind as E;
        let ty = &e.ty;
        let span = e.span;
        let v = match &e.kind {
            E::Literal(c) => self.m.literal(ty, c, span)?,
            E::Const(id) => self
                .m
                .literal(ty, &self.m.program.consts[id.0].value, span)?,
            E::Place(p) => {
                let place = self.place(p, f)?;
                return self.read_place(place, ty);
            }
            E::Project(base, p) => {
                let value = self.expr(base, f)?;
                match (value, p) {
                    (Val::Data(value), Projection::Field(i)) => {
                        self.extract(value, *i as u32, ty)?
                    }
                    (Val::Data(value), _) => {
                        let st = self.m.ty(&base.ty, span)?;
                        let slot = self.spill(st, value);
                        let (p, _) = self.project(Place::Local(slot), &base.ty, p, f)?;
                        return self.read_place(p, ty);
                    }
                    (Val::View(view), Projection::Index(index)) => {
                        let i = self.expr(index, f)?.data(index.span)?;
                        self.read_view(view, i, ty)?
                    }
                    _ => return Err(unsupported(span)),
                }
            }
            E::Tuple(items) | E::Array(items) => {
                let mut args = vec![];
                for item in items {
                    args.push(self.expr(item, f)?.data(item.span)?);
                }
                let st = self.m.ty(ty, span)?;
                self.op(Op::CompositeConstruct, st, &args)
            }
            E::Repeat(item, _) => {
                let item = self.expr(item, f)?.data(item.span)?;
                let n = lanes(ty).ok_or_else(|| unsupported(span))?.1;
                self.splat(ty, n, item)?
            }
            E::Record(_, items) => {
                let mut args = vec![0; fields(self.m.program, ty).len()];
                for (i, item) in items {
                    args[*i] = self.expr(item, f)?.data(item.span)?;
                }
                if args.contains(&0) {
                    return Err(unsupported(span));
                }
                let st = self.m.ty(ty, span)?;
                self.op(Op::CompositeConstruct, st, &args)
            }
            E::Variant(variant, items) => {
                let ts = super::layout::variant_fields(self.m.program, ty, *variant);
                let mut payload = vec![0; ts.len()];
                for (i, item) in items {
                    payload[*i] = self.expr(item, f)?.data(item.span)?;
                }
                if payload.contains(&0) {
                    return Err(unsupported(span));
                }
                let tag = self.m.u(super::layout::variant_tag(*variant));
                self.sum(ty, tag, *variant, &payload, span)?
            }
            E::Unary(op, a) => {
                let value = self.expr(a, f)?.data(a.span)?;
                if let Some((lane, n)) = lanes(ty) {
                    self.map_lanes(ty, n, |s, i| {
                        let a = s.extract(value, i, lane)?;
                        s.unary(*op, lane, a)
                    })?
                } else {
                    self.unary(*op, ty, value)?
                }
            }
            E::Binary(op @ (BinaryOp::And | BinaryOp::Or), a, b) => {
                let lhs = self.expr(a, f)?.data(a.span)?;
                let st = self.m.ty(ty, span)?;
                let temp = self.spill(st, lhs);
                let cond = if *op == BinaryOp::Or {
                    self.op(Op::LogicalNot, st, &[lhs])
                } else {
                    lhs
                };
                self.when(cond, |s| {
                    let rhs = s.expr(b, f)?;
                    if s.live {
                        s.store(temp, rhs.data(b.span)?);
                    }
                    Ok(())
                })?;
                self.load(st, temp)
            }
            E::Binary(op, a, b) => {
                let av = self.expr(a, f)?.data(a.span)?;
                let bv = self.expr(b, f)?.data(b.span)?;
                if let Some((lane, n)) = lanes(&a.ty) {
                    self.map_lanes(ty, n, |s, i| {
                        let a = s.extract(av, i, lane)?;
                        let b = s.extract(bv, i, lane)?;
                        s.binary(*op, lane, a, b)
                    })?
                } else {
                    self.binary(*op, &a.ty, av, bv)?
                }
            }
            E::Block(b) => return self.block(b, f),
            E::If(condition, yes, no, _) => {
                let (cond, bind) = self.condition(condition, f)?;
                let out = self.result_slot(ty, span)?;
                self.choose(
                    cond,
                    |s| {
                        if let Some((p, v)) = bind {
                            s.bind(p, v, f)?;
                        }
                        let v = s.block(yes, f)?;
                        s.deliver(out, v)
                    },
                    |s| {
                        if let Some(no) = no {
                            let v = s.expr(no, f)?;
                            s.deliver(out, v)?;
                        }
                        Ok(())
                    },
                )?;
                return self.result_value(out, ty);
            }
            E::Match(input, arms) => {
                let value = self.expr(input, f)?;
                let bool_ty = self.m.ty(&Type::Bool, span)?;
                let initial = self.m.zero(bool_ty);
                let done = self.spill(bool_ty, initial);
                let out = self.result_slot(ty, span)?;
                for arm in arms {
                    let already = self.load(bool_ty, done);
                    let pending = self.op(Op::LogicalNot, bool_ty, &[already]);
                    let test = self.matches(&arm.pattern, value)?;
                    let cond = self.ibool(Op::LogicalAnd, pending, test);
                    self.when(cond, |s| {
                        s.bind(&arm.pattern, value, f)?;
                        let select = |s: &mut Self| {
                            let yes = s.m.literal(&Type::Bool, &Constant::Bool(true), span)?;
                            s.store(done, yes);
                            let v = s.expr(&arm.body, f)?;
                            s.deliver(out, v)
                        };
                        if let Some(guard) = &arm.guard {
                            let cond = s.expr(guard, f)?.data(guard.span)?;
                            s.when(cond, select)
                        } else {
                            select(s)
                        }
                    })?;
                }
                if *ty == Type::Never {
                    self.terminate(Op::Unreachable, &[]);
                }
                return self.result_value(out, ty);
            }
            E::Transfer { exit, value, .. } => {
                let v = if let Some(value) = value {
                    self.expr(value, f)?
                } else {
                    Val::Void
                };
                // Evaluating the operand may itself have transferred control.
                if !self.live {
                    return Ok(Val::Void);
                }
                match exit {
                    Exit::Return => match v {
                        Val::Void => self.terminate(Op::Return, &[]),
                        _ => self.terminate(Op::ReturnValue, &[v.data(span)?]),
                    },
                    Exit::Break(id) => {
                        let (_, end, out) = self.loops[id];
                        self.deliver(out, v)?;
                        self.jump(end);
                    }
                    Exit::Continue(id) => {
                        let (next, _, _) = self.loops[id];
                        self.jump(next);
                    }
                    _ => return Err(unsupported(span)),
                }
                return Ok(Val::Void);
            }
            E::Call(target, args) => return self.call(target, args, e, f),
            E::Loop(id, head, body, _) => return self.user_loop(*id, head, body, e, f),
            _ => return Err(unsupported(span)),
        };
        Ok(Val::Data(v))
    }
    fn condition<'a>(
        &mut self,
        c: &'a CheckedCondition,
        f: &CheckedFunction,
    ) -> Result<(Id, Option<(&'a CheckedPattern, Val)>)> {
        match c {
            CheckedCondition::Value(e) => Ok((self.expr(e, f)?.data(e.span)?, None)),
            CheckedCondition::Let(p, e) => {
                let v = self.expr(e, f)?;
                Ok((self.matches(p, v)?, Some((p, v))))
            }
            _ => Err(unsupported(self.span)),
        }
    }
    fn result_slot(&mut self, ty: &Type, span: Span) -> Result<Option<Id>> {
        if matches!(ty, Type::Void | Type::Never) {
            Ok(None)
        } else {
            let ty = self.m.ty(ty, span)?;
            Ok(Some(self.slot(ty)))
        }
    }
    fn deliver(&mut self, slot: Option<Id>, value: Val) -> Result<()> {
        if self.live
            && let Some(slot) = slot
        {
            self.store(slot, value.data(self.span)?);
        }
        Ok(())
    }
    fn result_value(&mut self, out: Option<Id>, ty: &Type) -> Result<Val> {
        if self.live
            && let Some(out) = out
        {
            let st = self.m.ty(ty, self.span)?;
            Ok(Val::Data(self.load(st, out)))
        } else {
            Ok(Val::Void)
        }
    }
    fn map_lanes(
        &mut self,
        ty: &Type,
        n: u64,
        mut f: impl FnMut(&mut Self, u32) -> Result<Id>,
    ) -> Result<Id> {
        if n > 4096 {
            return Err(unsupported(self.span));
        }
        let st = self.m.ty(ty, self.span)?;
        let mut args = vec![];
        for i in 0..n as u32 {
            args.push(f(self, i)?);
        }
        Ok(self.op(Op::CompositeConstruct, st, &args))
    }
    fn splat(&mut self, ty: &Type, n: u64, x: Id) -> Result<Id> {
        self.map_lanes(ty, n, |_, _| Ok(x))
    }
}

impl Body<'_, '_> {
    fn user_loop(
        &mut self,
        id: LoopId,
        head: &CheckedLoopHead,
        body: &CheckedBlock,
        e: &CheckedExpr,
        f: &CheckedFunction,
    ) -> Result<Val> {
        let out = self.result_slot(&e.ty, e.span)?;
        let targets = Some((id, out));
        match head {
            CheckedLoopHead::Expanded(iterations) => {
                for b in iterations {
                    self.block(b, f)?;
                    if !self.live {
                        break;
                    }
                }
            }
            CheckedLoopHead::Loop | CheckedLoopHead::While(_) | CheckedLoopHead::Cursor(_) => {
                let condition = std::cell::Cell::new(None);
                self.looped(
                    targets,
                    |s| {
                        if let CheckedLoopHead::While(c) | CheckedLoopHead::Cursor(c) = head {
                            let (test, bind) = s.condition(c, f)?;
                            condition.set(bind);
                            Ok(test)
                        } else {
                            s.m.literal(&Type::Bool, &Constant::Bool(true), e.span)
                        }
                    },
                    |s, _| {
                        if let Some((pattern, value)) = condition.get() {
                            s.bind(pattern, value, f)?;
                        }
                        s.block(body, f)?;
                        Ok(())
                    },
                    |_| Ok(()),
                )?;
            }
            CheckedLoopHead::For(pattern, src) => {
                if let CheckedExprKind::Range {
                    start: Some(lo),
                    end: Some(hi),
                    inclusive,
                } = &src.kind
                {
                    let start = self.expr(lo, f)?.data(lo.span)?;
                    let end = self.expr(hi, f)?.data(hi.span)?;
                    let st = self.m.ty(&lo.ty, e.span)?;
                    let cursor = self.spill(st, start);
                    let bool_st = self.m.ty(&Type::Bool, e.span)?;
                    let initial = self.m.zero(bool_st);
                    let done = self.spill(bool_st, initial);
                    self.looped(
                        targets,
                        |s| {
                            let i = s.load(st, cursor);
                            let cond = s.binary(
                                if *inclusive {
                                    BinaryOp::Le
                                } else {
                                    BinaryOp::Lt
                                },
                                &lo.ty,
                                i,
                                end,
                            )?;
                            if !inclusive {
                                return Ok(cond);
                            }
                            let finished = s.load(bool_st, done);
                            let active = s.op(Op::LogicalNot, bool_st, &[finished]);
                            Ok(s.ibool(Op::LogicalAnd, active, cond))
                        },
                        |s, _| {
                            let i = s.load(st, cursor);
                            s.bind(pattern, Val::Data(i), f)?;
                            s.block(body, f)?;
                            Ok(())
                        },
                        |s| {
                            let i = s.load(st, cursor);
                            if *inclusive {
                                let last = s.binary(BinaryOp::Eq, &lo.ty, i, end)?;
                                s.store(done, last);
                            }
                            let one = s.m.literal(&lo.ty, &Constant::Integer(1), e.span)?;
                            let next = s.binary(BinaryOp::Add, &lo.ty, i, one)?;
                            s.store(cursor, next);
                            Ok(())
                        },
                    )?;
                } else if self.m.program.gpu.kind(&src.ty) == Some(GpuType::Partition) {
                    let view = self.expr(src, f)?.view(src.span)?;
                    let CheckedPatternKind::Bind(local) = pattern.kind else {
                        return Err(unsupported(pattern.span));
                    };
                    let [cx, cy] = self.shape.map(|x| self.m.i64(x.into()));
                    let nx = self.coord(24, 0);
                    let nx = self.widen(nx); // NumWorkgroups
                    let ny = self.coord(24, 1);
                    let ny = self.widen(ny);
                    let gx = self.coord(26, 0);
                    let gx = self.widen(gx); // WorkgroupId
                    let gy = self.coord(26, 1);
                    let gy = self.widen(gy);
                    let lx = self.coord(27, 0);
                    let lx = self.widen(lx); // LocalInvocationId
                    let ly = self.coord(27, 1);
                    let ly = self.widen(ly);
                    let i = self.long(Op::IMul, gy, nx);
                    let i = self.long(Op::IAdd, i, gx);
                    let i = self.long(Op::IMul, i, cy);
                    let i = self.long(Op::IAdd, i, ly);
                    let i = self.long(Op::IMul, i, cx);
                    let i = self.long(Op::IAdd, i, lx);
                    let step = self.long(Op::IMul, nx, ny);
                    let step = self.long(Op::IMul, step, cx);
                    let step = self.long(Op::IMul, step, cy);
                    let st = self.m.int(true, true);
                    let cursor = self.spill(st, i);
                    let len = self.length(view);
                    self.looped(
                        targets,
                        |s| {
                            let i = s.load(st, cursor);
                            Ok(s.ibool(Op::SLessThan, i, len))
                        },
                        |s, _| {
                            let i = s.load(st, cursor);
                            let ix = s.narrow(i);
                            let offset = s.byte_index(ix, &f.locals[local.0].ty)?;
                            s.locals.insert(local, Place::Storage(view, i, offset));
                            s.block(body, f)?;
                            Ok(())
                        },
                        |s| {
                            let i = s.load(st, cursor);
                            let remaining = s.long(Op::ISub, len, i);
                            let more = s.ibool(Op::SLessThan, step, remaining);
                            let next = s.long(Op::IAdd, i, step);
                            let next = s.op(Op::Select, st, &[more, next, len]);
                            s.store(cursor, next);
                            Ok(())
                        },
                    )?;
                } else if let Some((elem, n)) = lanes(&src.ty) {
                    let values = self.expr(src, f)?.data(src.span)?;
                    let st = self.m.ty(&src.ty, src.span)?;
                    let array = self.spill(st, values);
                    let ty = self.m.ty(elem, src.span)?;
                    let word = self.m.int(false, false);
                    let zero = self.m.u(0);
                    let cursor = self.spill(word, zero);
                    let end = self.m.u(u32::try_from(n).map_err(|_| unsupported(e.span))?);
                    self.looped(
                        targets,
                        |s| {
                            let i = s.load(word, cursor);
                            Ok(s.ibool(Op::ULessThan, i, end))
                        },
                        |s, _| {
                            let i = s.load(word, cursor);
                            let p = s.access(FUNCTION, ty, array, &[i]);
                            let v = s.load(ty, p);
                            s.bind(pattern, Val::Data(v), f)?;
                            s.block(body, f)?;
                            Ok(())
                        },
                        |s| {
                            let i = s.load(word, cursor);
                            let n = s.word_const(Op::IAdd, i, 1);
                            s.store(cursor, n);
                            Ok(())
                        },
                    )?;
                } else {
                    return Err(unsupported(src.span));
                }
            }
            _ => return Err(unsupported(e.span)),
        }
        if self.live && e.ty == Type::Never {
            self.terminate(Op::Unreachable, &[]);
        }
        self.result_value(out, &e.ty)
    }
    fn function(&mut self, id: FnId, args: &[Val]) -> Result<(Id, Id, Vec<Id>)> {
        let f = &self.m.program.functions[id.0];
        let mut body = Body::new(self.m, self.shape, f.span, self.loop_depth);
        let mut params = vec![];
        let mut values = vec![];
        for (p, value) in f.params.iter().zip(args) {
            if p.intent.access() == ParamIntent::Mut && !matches!(value, Val::View(_)) {
                return Err(unsupported(p.span));
            }
            let value = match *value {
                Val::Data(value) => {
                    let ty = body.m.ty(&p.ty, p.span)?;
                    let param = body.m.id();
                    params.push((ty, param));
                    values.push(value);
                    Val::Data(param)
                }
                other => other,
            };
            body.bind_local(p.local, &p.ty, value)?;
        }
        let result = body.block(&f.body, f)?;
        if body.live {
            if f.return_ty == Type::Void {
                body.terminate(Op::Return, &[]);
            } else {
                body.terminate(Op::ReturnValue, &[result.data(f.span)?]);
            }
        }
        let ret = body.m.ty(&f.return_ty, f.span)?;
        Ok((body.finish(ret, &params), ret, values))
    }
    fn invoke(&mut self, id: FnId, args: &[Val]) -> Result<Val> {
        let (fun, ret, params) = self.function(id, args)?;
        let args: Vec<_> = std::iter::once(fun).chain(params).collect();
        let result = self.op(Op::FunctionCall, ret, &args);
        Ok(if self.m.program.functions[id.0].return_ty == Type::Void {
            Val::Void
        } else {
            Val::Data(result)
        })
    }
    fn call(
        &mut self,
        target: &CallTarget,
        args: &[CheckedArgument],
        e: &CheckedExpr,
        f: &CheckedFunction,
    ) -> Result<Val> {
        let mut values = vec![Val::Void; args.len()];
        let mut types = vec![&Type::Void; args.len()];
        for arg in args {
            types[arg.parameter] = &arg.value.ty;
            if !matches!(arg.value.kind, CheckedExprKind::Closure(_)) {
                values[arg.parameter] = self.expr(&arg.value, f)?;
            }
        }
        let data = |i: usize| values[i].data(e.span);
        let value = match target {
            CallTarget::Function(id, _)
            | CallTarget::Callable {
                direct: Some(id), ..
            } => return self.invoke(*id, &values),
            CallTarget::Builtin(BuiltinOp::IndexWiden) => data(0)?,
            CallTarget::Builtin(BuiltinOp::ToBits) if *types[0] == Type::Bool => {
                let st = self.m.ty(&Type::U64, e.span)?;
                let one = self.m.literal(&Type::U64, &Constant::Integer(1), e.span)?;
                let zero = self.m.literal(&Type::U64, &Constant::Integer(0), e.span)?;
                self.op(Op::Select, st, &[data(0)?, one, zero])
            }
            CallTarget::Builtin(BuiltinOp::ToBits) if let Type::Mask(n) = types[0] => {
                let st = self.m.ty(&Type::U64, e.span)?;
                let mut acc = self.m.literal(&Type::U64, &Constant::Integer(0), e.span)?;
                let zero = acc;
                for i in 0..u32::try_from(n.array_length()).map_err(|_| unsupported(e.span))? {
                    let lane = self.extract(data(0)?, i, &Type::Bool)?;
                    let bit = self
                        .m
                        .literal(&Type::U64, &Constant::Integer(1i128 << i), e.span)?;
                    let add = self.op(Op::Select, st, &[lane, bit, zero]);
                    acc = self.op(Op::BitwiseOr, st, &[acc, add]);
                }
                acc
            }
            CallTarget::Builtin(BuiltinOp::ToBits | BuiltinOp::FromBits) => {
                let st = self.m.ty(&e.ty, e.span)?;
                self.op(Op::Bitcast, st, &[data(0)?])
            }
            CallTarget::Builtin(BuiltinOp::MulAdd) => {
                self.strict(FloatOp::Fma, &e.ty, &e.ty, &[data(0)?, data(1)?, data(2)?])?
            }
            CallTarget::Builtin(BuiltinOp::Integer(op)) => {
                let a = data(0)?;
                let b = if *op == IntegerOp::CountOnes {
                    None
                } else {
                    Some(data(1)?)
                };
                self.integer(*op, &e.ty, a, b)?
            }
            CallTarget::Builtin(BuiltinOp::SimdPreferredWidth(width)) => self.m.literal(
                &Type::Int,
                &Constant::Integer(width.expect("specialized preferred_width") as i128),
                e.span,
            )?,
            CallTarget::Builtin(BuiltinOp::Simd(op)) => self.simd(*op, &values, &types, e)?,
            CallTarget::Builtin(BuiltinOp::Gpu(op)) => return self.gpu(*op, &values, args, e, f),
            _ => return Err(unsupported(e.span)),
        };
        Ok(Val::Data(value))
    }
    fn gpu(
        &mut self,
        op: GpuOp,
        v: &[Val],
        args: &[CheckedArgument],
        e: &CheckedExpr,
        f: &CheckedFunction,
    ) -> Result<Val> {
        let value = match op {
            GpuOp::Groups | GpuOp::Index | GpuOp::Lane => {
                let builtin = match op {
                    GpuOp::Groups => 24,
                    GpuOp::Index => 26,
                    _ => 27,
                };
                let x = self.coord(builtin, 0);
                let x = self.widen(x);
                let y = self.coord(builtin, 1);
                let y = self.widen(y);
                let st = self.m.ty(&e.ty, e.span)?;
                self.op(Op::CompositeConstruct, st, &[x, y])
            }
            GpuOp::Block => self.m.literal(&Type::Bool, &Constant::Bool(true), e.span)?,
            GpuOp::Len => self.length(v[0].view(e.span)?),
            GpuOp::AsSpan => return Ok(v[0]),
            GpuOp::Partition => return Ok(v[1]),
            GpuOp::Sync => {
                self.barrier();
                return Ok(Val::Void);
            }
            GpuOp::Tabulate(Some(id)) => {
                let CheckedExprKind::Closure(captures) = &args[1].value.kind else {
                    return Err(unsupported(e.span));
                };
                let mut args = vec![];
                for c in captures {
                    args.push(self.expr(&c.value, f)?);
                }
                let x = self.coord(27, 0);
                let y = self.coord(27, 1);
                let lx = self.widen(x);
                let ly = self.widen(y);
                args.extend([Val::Data(ly), Val::Data(lx)]);
                let Some((GpuType::Tile, [elem, r, c])) = self.m.program.gpu.descriptor(&e.ty)
                else {
                    return Err(unsupported(e.span));
                };
                let cols = u32::try_from(c.array_length()).map_err(|_| unsupported(e.span))?;
                let cells = u32::try_from(r.array_length())
                    .ok()
                    .and_then(|r| r.checked_mul(cols))
                    .ok_or_else(|| unsupported(e.span))?;
                let st = self.m.ty(elem, e.span)?;
                let size = self.shared_size(elem);
                let (var, offset) = self.m.shared(st, cells, size, e.span)?;
                let i = self.word_const(Op::IMul, y, cols);
                let i = self.word(Op::IAdd, i, x);
                let i = self.word_const(Op::IAdd, i, offset);
                let dst = self.access(WORKGROUP, st, var, &[i]);
                if self.loop_depth != 0 {
                    self.barrier();
                }
                let cell = self.invoke(id, &args)?.data(e.span)?;
                self.store(dst, cell);
                self.barrier();
                self.m.u(offset)
            }
            GpuOp::MaskedLoad | GpuOp::MaskedStore => {
                let view = v[0].view(e.span)?;
                let base = v[1].data(e.span)?;
                let mask = v[2].data(e.span)?;
                let values = v[3].data(e.span)?;
                let simd = &args.iter().find(|a| a.parameter == 3).unwrap().value.ty;
                let Some((lane, n)) = lanes(simd) else {
                    // Simd[T, 1] and Mask[1] are T and bool, not composites.
                    if op == GpuOp::MaskedStore {
                        self.when(mask, |s| s.write_view(view, base, simd, values))?;
                        return Ok(Val::Void);
                    }
                    let value = self.masked_read(view, base, 0, simd, mask, values)?;
                    return Ok(Val::Data(value));
                };
                if op == GpuOp::MaskedLoad {
                    self.map_lanes(simd, n, |s, i| {
                        let default = s.extract(values, i, lane)?;
                        let test = s.extract(mask, i, &Type::Bool)?;
                        s.masked_read(view, base, i, lane, test, default)
                    })?
                } else {
                    for i in 0..u32::try_from(n).map_err(|_| unsupported(e.span))? {
                        let test = self.extract(mask, i, &Type::Bool)?;
                        self.when(test, |s| {
                            let value = s.extract(values, i, lane)?;
                            let i = s.m.i64(i.into());
                            let i = s.long(Op::IAdd, base, i);
                            s.write_view(view, i, lane, value)
                        })?;
                    }
                    return Ok(Val::Void);
                }
            }
            _ => return Err(unsupported(e.span)),
        };
        Ok(Val::Data(value))
    }
    fn masked_read(
        &mut self,
        view: View,
        base: Id,
        offset: u32,
        lane: &Type,
        test: Id,
        default: Id,
    ) -> Result<Id> {
        let st = self.m.ty(lane, self.span)?;
        let out = self.spill(st, default);
        self.when(test, |s| {
            let index = if offset == 0 {
                base
            } else {
                let i = s.m.i64(offset.into());
                s.long(Op::IAdd, base, i)
            };
            let v = s.read_view(view, index, lane)?;
            s.store(out, v);
            Ok(())
        })?;
        Ok(self.load(st, out))
    }
    fn shared_size(&self, ty: &Type) -> u64 {
        if let Some((t, n)) = lanes(ty) {
            return self.shared_size(t).saturating_mul(n);
        }
        let fields = fields(self.m.program, ty);
        if !fields.is_empty() {
            return fields
                .into_iter()
                .map(|t| self.shared_size(t).next_multiple_of(8))
                .sum();
        }
        if matches!(ty, Type::Enum(..) | Type::Option(_) | Type::Result { .. }) {
            return 8 + super::layout::variants(self.m.program, ty)
                .into_iter()
                .flat_map(|v| super::layout::variant_fields(self.m.program, ty, v))
                .map(|t| self.shared_size(t).next_multiple_of(8))
                .sum::<u64>();
        }
        super::layout::layout_of(self.m.program, ty).size.max(4)
    }
    fn simd(&mut self, op: SimdOp, v: &[Val], types: &[&Type], e: &CheckedExpr) -> Result<Id> {
        let read = |i: usize| v[i].data(e.span);
        match op {
            SimdOp::MaskFrom | SimdOp::FromArray => {
                return if matches!(e.ty, Type::Simd(..) | Type::Mask(_)) {
                    read(0)
                } else {
                    self.extract(read(0)?, 0, &e.ty)
                };
            }
            SimdOp::Widen | SimdOp::RoundTo => {
                let input = read(0)?;
                let src = lanes(types[0]).map_or(types[0], |(t, _)| t);
                let (dest, n) = lanes(&e.ty).unwrap_or((&e.ty, 1));
                let st = self.m.ty(dest, e.span)?;
                let convert = |s: &mut Self, x| {
                    if matches!(dest, Type::F32 | Type::F64) {
                        return if src == dest {
                            Ok(x)
                        } else {
                            s.strict(FloatOp::Round, dest, src, &[x])
                        };
                    }
                    let src_is_wide = matches!(src, Type::Index(_)) || wide(src);
                    let src_is_signed = matches!(src, Type::Index(_)) || signed(src);
                    // Subword integers are already sign/zero extended to 32 bits.
                    Ok(if wide(dest) && !src_is_wide && src_is_signed {
                        s.op(Op::SConvert, st, &[x])
                    } else if wide(dest) && !src_is_wide {
                        let u = s.m.int(true, false);
                        let value = s.op(Op::UConvert, u, &[x]);
                        if signed(dest) {
                            s.op(Op::Bitcast, st, &[value])
                        } else {
                            value
                        }
                    } else if signed(dest) != src_is_signed {
                        s.op(Op::Bitcast, st, &[x])
                    } else {
                        x
                    })
                };
                return if n == 1 {
                    convert(self, input)
                } else {
                    self.map_lanes(&e.ty, n, |s, i| {
                        let x = s.extract(input, i, src)?;
                        convert(s, x)
                    })
                };
            }
            SimdOp::ToArray => {
                return if matches!(types[0], Type::Simd(..)) {
                    read(0)
                } else {
                    self.splat(&e.ty, 1, read(0)?)
                };
            }
            SimdOp::Splat if !matches!(e.ty, Type::Simd(..)) => return read(0),
            SimdOp::Compare(cmp) if !matches!(types[0], Type::Simd(..)) => {
                return self.binary(cmp, types[0], read(0)?, read(1)?);
            }
            SimdOp::Select if *types[0] == Type::Bool => {
                let st = self.m.ty(&e.ty, e.span)?;
                return Ok(self.op(Op::Select, st, &[read(0)?, read(1)?, read(2)?]));
            }
            SimdOp::Extract if !matches!(types[0], Type::Simd(..) | Type::Mask(_)) => {
                return read(0);
            }
            SimdOp::Replace if !matches!(types[0], Type::Simd(..)) => return read(2),
            SimdOp::ReduceSum
            | SimdOp::ReduceWrappingSum
            | SimdOp::ReduceMin
            | SimdOp::ReduceMax
                if !matches!(types[0], Type::Simd(..) | Type::Mask(_)) =>
            {
                return read(0);
            }
            SimdOp::MaskPrefix => {
                let count = read(0)?;
                if e.ty == Type::Bool {
                    let zero = self.m.i64(0);
                    return self.binary(BinaryOp::Gt, &Type::Int, count, zero);
                }
                let (_, n) = lanes(&e.ty).ok_or_else(|| unsupported(e.span))?;
                return self.map_lanes(&e.ty, n, |s, i| {
                    let idx = s.m.i64(u64::from(i));
                    s.binary(BinaryOp::Lt, &Type::Int, idx, count)
                });
            }
            SimdOp::MaskFirst => {
                let mask = read(0)?;
                let mut index = self.m.i64(0);
                let mut found = mask;
                if let Some((lane, n)) = lanes(types[0]) {
                    let st = self.m.ty(&Type::Int, e.span)?;
                    found = self
                        .m
                        .literal(&Type::Bool, &Constant::Bool(false), e.span)?;
                    // Visit high lanes first so the lowest true lane wins.
                    for i in (0..u32::try_from(n).map_err(|_| unsupported(e.span))?).rev() {
                        let active = self.extract(mask, i, lane)?;
                        let pos = self.m.i64(i.into());
                        index = self.op(Op::Select, st, &[active, pos, index]);
                        found = self.ibool(Op::LogicalOr, found, active);
                    }
                }
                let tag_ty = self.m.ty(&Type::U32, e.span)?;
                let some = self.m.u(super::layout::variant_tag(VariantId::Some));
                let none = self.m.u(super::layout::variant_tag(VariantId::None));
                let tag = self.op(Op::Select, tag_ty, &[found, some, none]);
                return self.sum(&e.ty, tag, VariantId::Some, &[index], e.span);
            }
            SimdOp::MaskCount => {
                let st = self.m.ty(&Type::Int, e.span)?;
                let one = self.m.i64(1);
                let zero = self.m.i64(0);
                if *types[0] == Type::Bool {
                    return Ok(self.op(Op::Select, st, &[read(0)?, one, zero]));
                }
                let (_, n) = lanes(types[0]).ok_or_else(|| unsupported(e.span))?;
                let mut acc = zero;
                for i in 0..u32::try_from(n).map_err(|_| unsupported(e.span))? {
                    let lane = self.extract(read(0)?, i, &Type::Bool)?;
                    let inc = self.op(Op::Select, st, &[lane, one, zero]);
                    acc = self.op(Op::IAdd, st, &[acc, inc]);
                }
                return Ok(acc);
            }
            _ => {}
        }
        let (lane, n) = lanes(types[usize::from(op == SimdOp::Select)])
            .or_else(|| lanes(&e.ty))
            .ok_or_else(|| unsupported(e.span))?;
        match op {
            SimdOp::Splat => self.splat(&e.ty, n, read(0)?),
            SimdOp::Compare(op) => self.map_lanes(&e.ty, n, |s, i| {
                let a = s.extract(read(0)?, i, lane)?;
                let b = s.extract(read(1)?, i, lane)?;
                s.binary(op, lane, a, b)
            }),
            SimdOp::Select => self.map_lanes(&e.ty, n, |s, i| {
                let cond = s.extract(read(0)?, i, &Type::Bool)?;
                let a = s.extract(read(1)?, i, lane)?;
                let b = s.extract(read(2)?, i, lane)?;
                let st = s.m.ty(lane, e.span)?;
                Ok(s.op(Op::Select, st, &[cond, a, b]))
            }),
            SimdOp::Extract | SimdOp::Replace => {
                let st = self.m.ty(types[0], e.span)?;
                let slot = self.spill(st, read(0)?);
                let item = self.m.ty(lane, e.span)?;
                let ptr = self.access(FUNCTION, item, slot, &[read(1)?]);
                if op == SimdOp::Extract {
                    Ok(self.load(item, ptr))
                } else {
                    self.store(ptr, read(2)?);
                    Ok(self.load(st, slot))
                }
            }
            SimdOp::ReduceSum
            | SimdOp::ReduceWrappingSum
            | SimdOp::ReduceMin
            | SimdOp::ReduceMax => {
                let mut out = self.extract(read(0)?, 0, lane)?;
                for i in 1..u32::try_from(n).map_err(|_| unsupported(e.span))? {
                    let other = self.extract(read(0)?, i, lane)?;
                    out = if matches!(op, SimdOp::ReduceSum | SimdOp::ReduceWrappingSum) {
                        self.binary(BinaryOp::Add, lane, out, other)?
                    } else {
                        self.simd_minmax(lane, out, other, op == SimdOp::ReduceMin)?
                    };
                }
                Ok(out)
            }
            _ => Err(unsupported(e.span)),
        }
    }
    fn simd_minmax(&mut self, ty: &Type, a: Id, b: Id, min: bool) -> Result<Id> {
        if *ty == Type::Bool {
            return Ok(self.ibool(if min { Op::LogicalAnd } else { Op::LogicalOr }, a, b));
        }
        let op = if min { BinaryOp::Lt } else { BinaryOp::Gt };
        let st = self.m.ty(ty, self.span)?;
        let mut test = self.binary(op, ty, a, b)?;
        if floating(ty) {
            // Equal nonzero operands have equal bit patterns; signed zero orders
            // by its signed representation. The first NaN takes precedence.
            let integer = if *ty == Type::F32 {
                Type::I32
            } else {
                Type::I64
            };
            let it = self.m.ty(&integer, self.span)?;
            let ai = self.op(Op::Bitcast, it, &[a]);
            let bi = self.op(Op::Bitcast, it, &[b]);
            let bits = self.binary(op, &integer, ai, bi)?;
            let eq = self.binary(BinaryOp::Eq, ty, a, b)?;
            let tie = self.ibool(Op::LogicalAnd, eq, bits);
            test = self.ibool(Op::LogicalOr, test, tie);
            let bnan = self.binary(BinaryOp::Eq, ty, b, b)?;
            test = self.ibool(Op::LogicalAnd, test, bnan);
            let anan = self.binary(BinaryOp::Ne, ty, a, a)?;
            test = self.ibool(Op::LogicalOr, test, anan);
        }
        Ok(self.op(Op::Select, st, &[test, a, b]))
    }
}

pub(super) fn kernel(program: &CheckedProgram, id: FnId) -> Result<Vec<u32>> {
    let f = &program.functions[id.0];
    let [rows, cols] = program.gpu.kernels[&id].shape.each_ref().map(|d| {
        d.as_const_integer()
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| unsupported(f.span))
    });
    let shape = [cols?, rows?];
    let mut m = Module::new(program);
    let mut body = Body::new(&mut m, shape, f.span, 0);
    let grid = body.m.literal(&Type::Bool, &Constant::Bool(true), f.span)?;
    let mut values = vec![Val::Data(grid)];
    for (i, p) in f.params.iter().skip(1).enumerate() {
        values.push(
            if let Some(kind @ (GpuType::Span | GpuType::MutSpan)) = program.gpu.kind(&p.ty) {
                Val::View(View {
                    binding: i as u32 + 1,
                    writable: kind == GpuType::MutSpan,
                })
            } else {
                Val::Data(body.scalar(i as u32, &p.ty)?)
            },
        );
    }
    body.invoke(id, &values)?;
    body.terminate(Op::Return, &[]);
    let ret = body.m.ty(&Type::Void, f.span)?;
    let entry = body.finish(ret, &[]);
    Ok(m.finish(entry, shape))
}

pub(super) fn compute(
    program: &CheckedProgram,
    op: ComputeOp,
    input: &Type,
    output: &Type,
    span: Span,
) -> Result<Vec<u32>> {
    let shape = [COMPUTE_WIDTH, 1];
    let mut m = Module::new(program);
    let mut body = Body::new(&mut m, shape, span, 0);
    let input_view = View {
        binding: 1,
        writable: false,
    };
    let output_view = View {
        binding: 2,
        writable: true,
    };
    let length = body.length(input_view);
    let x = body.coord(26, 0);
    let x = body.widen(x);
    let nx = body.coord(24, 0);
    let nx = body.widen(nx);
    let lane = body.coord(27, 0);
    let chunk = body.m.i64(if op == ComputeOp::HistogramU8 {
        2048
    } else {
        COMPUTE_WIDTH.into()
    });
    let base = body.long(Op::IMul, x, chunk);
    let step = body.long(Op::IMul, nx, chunk);
    let mut capture = if matches!(op, ComputeOp::MapReduce { .. }) {
        6
    } else {
        2
    };
    match op {
        ComputeOp::HistogramU8 => {
            body.histogram(input_view, output_view, length, base, step, lane)?
        }
        ComputeOp::MapToHost { map: Some(id) } => {
            let caps = body.captures(id, 1, &mut capture)?;
            let lane = body.widen(lane);
            let first = body.long(Op::IAdd, base, lane);
            body.grid_loop(first, length, step, |s, i| {
                let value = s.map_item(id, &caps, input_view, input, i)?;
                let dst = s.narrow(i);
                let dst = s.byte_index(dst, output)?;
                s.pack(output_view, dst, output, value)
            })?;
        }
        ComputeOp::MapReduce {
            map: Some(map),
            reduce: Some(reduce),
        } => {
            let previous = View {
                binding: 3,
                writable: false,
            };
            let len = body.scalar(3, &Type::I64)?;
            let stage = body.scalar(4, &Type::U32)?;
            let seed = body.scalar(5, output)?;
            let map_caps = body.captures(map, 1, &mut capture)?;
            let reduce_caps = body.captures(reduce, 2, &mut capture)?;
            let zero = body.m.u(0);
            let first = body.word_const(Op::BitwiseAnd, stage, 1);
            let first = body.ibool(Op::INotEqual, first, zero);
            let last = body.word_const(Op::BitwiseAnd, stage, 2);
            let last = body.ibool(Op::INotEqual, last, zero);
            let lane = body.widen(lane);
            let start = body.long(Op::IAdd, base, lane);
            let one = body.m.i64(1);
            let two = body.m.i64(2);
            let pairs = body.long(Op::IAdd, len, one);
            let pairs = body.long(Op::SDiv, pairs, two);
            body.grid_loop(start, pairs, step, |s, i| {
                let j = s.long(Op::IMul, i, two);
                let st = s.m.ty(output, span)?;
                let load = |s: &mut Body<'_, '_>, j| -> Result<Id> {
                    let out = s.slot(st);
                    s.choose(
                        first,
                        |s| {
                            let v = s.map_item(map, &map_caps, input_view, input, j)?;
                            s.store(out, v);
                            Ok(())
                        },
                        |s| {
                            let ix = s.narrow(j);
                            let off = s.byte_index(ix, output)?;
                            let v = s.unpack(previous, off, output)?;
                            s.store(out, v);
                            Ok(())
                        },
                    )?;
                    Ok(s.load(st, out))
                };
                let left = load(s, j)?;
                let acc = s.spill(st, left);
                let j = s.long(Op::IAdd, j, one);
                let both = s.ibool(Op::SLessThan, j, len);
                s.when(both, |s| {
                    let right = load(s, j)?;
                    let value = s.combine(reduce, &reduce_caps, left, right)?;
                    s.store(acc, value);
                    Ok(())
                })?;
                s.when(last, |s| {
                    let left = s.load(st, acc);
                    let value = s.combine(reduce, &reduce_caps, seed, left)?;
                    s.store(acc, value);
                    Ok(())
                })?;
                let value = s.load(st, acc);
                let dst = s.narrow(i);
                let dst = s.byte_index(dst, output)?;
                s.pack(output_view, dst, output, value)
            })?;
        }
        _ => return Err(unsupported(span)),
    }
    body.terminate(Op::Return, &[]);
    let ret = body.m.ty(&Type::Void, span)?;
    let entry = body.finish(ret, &[]);
    Ok(m.finish(entry, shape))
}

impl Body<'_, '_> {
    fn captures(&mut self, id: FnId, arity: usize, index: &mut u32) -> Result<Vec<Val>> {
        let f = &self.m.program.functions[id.0];
        f.params[..f.params.len() - arity]
            .iter()
            .map(|p| {
                let value = self.scalar(*index, &p.ty)?;
                *index += 1;
                Ok(Val::Data(value))
            })
            .collect()
    }
    fn map_item(&mut self, id: FnId, captures: &[Val], view: View, ty: &Type, i: Id) -> Result<Id> {
        let ix = self.narrow(i);
        let offset = self.byte_index(ix, ty)?;
        let value = self.unpack(view, offset, ty)?;
        let mut args = captures.to_vec();
        args.push(Val::Data(value));
        self.invoke(id, &args)?.data(self.span)
    }
    fn combine(&mut self, id: FnId, captures: &[Val], a: Id, b: Id) -> Result<Id> {
        let mut args = captures.to_vec();
        args.extend([Val::Data(a), Val::Data(b)]);
        self.invoke(id, &args)?.data(self.span)
    }
    fn grid_loop(
        &mut self,
        start: Id,
        end: Id,
        step: Id,
        work: impl FnOnce(&mut Self, Id) -> Result<()>,
    ) -> Result<()> {
        let st = self.m.int(true, true);
        let cursor = self.spill(st, start);
        self.looped(
            None,
            |s| {
                let i = s.load(st, cursor);
                Ok(s.ibool(Op::SLessThan, i, end))
            },
            |s, _| {
                let i = s.load(st, cursor);
                work(s, i)
            },
            |s| {
                let i = s.load(st, cursor);
                let j = s.long(Op::IAdd, i, step);
                s.store(cursor, j);
                Ok(())
            },
        )
    }
    fn histogram(
        &mut self,
        input: View,
        output: View,
        length: Id,
        start: Id,
        step: Id,
        lane: Id,
    ) -> Result<()> {
        let word = self.m.int(false, false);
        let (var, offset) = self.m.shared(word, 256, 4, self.span)?;
        debug_assert_eq!(offset, 0);
        let width = self.m.u(COMPUTE_WIDTH);
        let other = self.word(Op::IAdd, lane, width);
        let mine = self.access(WORKGROUP, word, var, &[lane]);
        let second = self.access(WORKGROUP, word, var, &[other]);
        let zero = self.m.u(0);
        let one = self.m.u(1);
        let block = self.m.u(WORKGROUP_SCOPE);
        let device = self.m.u(DEVICE_SCOPE);
        let chunk = self.m.u(2048);
        self.grid_loop(start, length, step, |s, base| {
            s.store(mine, zero);
            s.store(second, zero);
            s.barrier();
            let base = s.narrow(base);
            let len = s.narrow(length);
            let remaining = s.word(Op::ISub, len, base);
            let small = s.ibool(Op::ULessThan, remaining, chunk);
            let end = s.op(Op::Select, word, &[small, remaining, chunk]);
            s.count(lane, end, width, |s, off| {
                let i = s.word(Op::IAdd, base, off);
                let bin = s.unpack(input, i, &Type::U8)?;
                let cell = s.access(WORKGROUP, word, var, &[bin]);
                s.op(Op::AtomicIAdd, word, &[cell, block, zero, one]);
                Ok(())
            })?;
            s.barrier();
            for (bin, cell) in [(lane, mine), (other, second)] {
                let count = s.load(word, cell);
                let nonzero = s.ibool(Op::INotEqual, count, zero);
                s.when(nonzero, |s| {
                    // Split u64 counters avoid requiring shaderBufferInt64Atomics.
                    let lo = s.word_const(Op::IMul, bin, 2);
                    let ptr = s.word_ptr(output.binding, lo);
                    let old = s.op(Op::AtomicIAdd, word, &[ptr, device, zero, count]);
                    let sum = s.word(Op::IAdd, old, count);
                    let carry = s.ibool(Op::ULessThan, sum, old);
                    s.when(carry, |s| {
                        let hi = s.word_const(Op::IAdd, lo, 1);
                        let ptr = s.word_ptr(output.binding, hi);
                        s.op(Op::AtomicIAdd, word, &[ptr, device, zero, one]);
                        Ok(())
                    })
                })?;
            }
            s.barrier();
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{checked, diag::SourceMap, hir, lower, pkg, util::TempDir};
    use std::{fs, path::Path, process::Command};

    fn checked(path: &Path) -> lower::NativeProgram {
        let target = pkg::Target {
            os: "linux",
            arch: "x86_64",
            triple: "x86_64-unknown-linux-gnu",
        };
        let graph = pkg::load(
            path.parent().unwrap(),
            Some(path),
            None,
            target,
            pkg::Mode::Compile,
        )
        .unwrap();
        let mut sources = SourceMap::default();
        let hir = hir::build(&graph, &mut sources).unwrap();
        let program = checked::check_package(&hir, &graph).unwrap();
        lower::specialize(&program).unwrap()
    }

    fn inspect<'a>(name: &str, words: &'a [u32], shape: [u32; 2]) -> Vec<(u32, &'a [u32])> {
        assert_eq!(&words[..3], &[0x0723_0203, 0x0001_0300, 0]);
        assert_eq!(words[4], 0);
        let mut ins = &words[5..];
        let mut instructions = Vec::new();
        let mut ids = BTreeSet::new();
        let mut references = BTreeSet::new();
        while let Some(&header) = ins.first() {
            let size = (header >> 16) as usize;
            assert!(
                (1..=ins.len()).contains(&size),
                "{name}: invalid instruction size"
            );
            let op = header & 0xffff;
            let args = &ins[1..size];
            let result = match op {
                11 | 19..=39 | 248 => Some(0), // imports, types, labels
                41..=46
                | 54
                | 55
                | 57
                | 59
                | 61
                | 65
                | 80..=83
                | 109..=200
                | 205
                | 227
                | 234
                | 240
                | 241
                | 12 => Some(1),
                _ => None,
            };
            if let Some(i) = result {
                assert!(
                    (1..words[3]).contains(&args[i]) && ids.insert(args[i]),
                    "{name}: bad result ID {op}: {args:?}"
                );
                if i == 1 {
                    references.insert(args[0]);
                }
            }
            match op {
                12 => {
                    references.insert(args[2]); // extended instruction set
                    references.extend(args[4..].iter().copied());
                }
                15 => {
                    references.insert(args[1]);
                    references.extend(args[2 + string(ENTRY).len()..].iter().copied());
                }
                16 | 71 | 72 => {
                    references.insert(args[0]);
                }
                23 | 29 => {
                    references.insert(args[1]);
                }
                28 | 30 | 33 => references.extend(args[1..].iter().copied()),
                32 | 81 => {
                    references.insert(args[2]);
                }
                54 => {
                    references.insert(args[3]);
                }
                57
                | 61
                | 62
                | 65
                | 80
                | 109..=200
                | 205
                | 224
                | 227
                | 234
                | 240
                | 241
                | 250
                | 254 => {
                    references.extend(args[result.map_or(0, |n| n + 1)..].iter().copied());
                }
                246 => references.extend(&args[..2]),
                247 | 249 => {
                    references.insert(args[0]);
                }
                _ => {}
            }
            instructions.push((op, args));
            ins = &ins[size..];
        }
        assert!(
            references.is_subset(&ids),
            "{name}: missing IDs {:?}",
            references.difference(&ids)
        );
        assert!(
            instructions
                .iter()
                .any(|(op, args)| *op == 15 && args[0] == 5 && args[2..5] == string(ENTRY))
        );
        assert!(
            instructions
                .iter()
                .any(|(op, args)| *op == 16 && args[1..] == [17, shape[0], shape[1], 1])
        );
        assert!(instructions.contains(&(17, &[1])));
        if instructions.iter().any(|(op, a)| *op == 21 && a[1] == 64) {
            assert!(instructions.contains(&(17, &[11])));
        }
        if instructions.iter().any(|(op, a)| *op == 22 && a[1] == 64) {
            assert!(instructions.contains(&(17, &[10])));
        }
        for (_, args) in instructions
            .iter()
            .filter(|(op, _)| matches!(*op, 129 | 131 | 133 | 136 | 140))
        {
            assert!(instructions.contains(&(71, &[args[1], 42])));
        }
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let path = dir.path().join(format!("{name}.spv"));
        fs::write(&path, bytes(words.to_vec())).unwrap();
        if let Some(spirv_val) = std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join("spirv-val"))
                .find(|candidate| candidate.is_file())
        }) {
            let out = Command::new(spirv_val)
                .args(["--target-env", "vulkan1.1"])
                .arg(&path)
                .output()
                .expect("spirv-val");
            assert!(
                out.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        instructions
    }

    fn barrier(ins: &[(u32, &[u32])]) {
        let constant = |id| {
            ins.iter()
                .find_map(|(op, args)| (*op == 43 && args[1] == id).then(|| args[2]))
                .unwrap()
        };
        assert!(
            ins.iter()
                .any(|(op, args)| *op == 224
                    && args.iter().map(|&id| constant(id)).eq([2, 2, 0x108]))
        );
    }

    #[test]
    fn square_and_transpose() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let p = checked(&root.join("tests/specimens/gpu-transpose/main.vro"));
        let p = &p.checked;
        assert_eq!(p.gpu.kernels.len(), 2);
        for (&id, k) in &p.gpu.kernels {
            let shape = k
                .shape
                .each_ref()
                .map(|dim| dim.as_const_integer().unwrap() as u32);
            let words = kernel(p, id).unwrap();
            if shape == [1, 1] {
                let ins = inspect("square", &words, shape);
                assert!(ins.iter().any(|(op, _)| *op == 133)); // FMul
                assert!(ins.iter().any(|(op, _)| *op == 246)); // cyclic partition
            } else {
                let ins = inspect("transpose", &words, [shape[1], shape[0]]);
                barrier(&ins);
                assert!(ins.iter().any(|(op, a)| *op == 59 && a[2] == WORKGROUP));
                assert!(ins.iter().filter(|(op, _)| *op == 57).count() >= 2);
            }
        }
    }

    #[test]
    fn simd_mask_operations() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/simd_masks.vro");
        let native = checked(&path);
        let p = &native.checked;
        let map = FnId(p.functions.iter().position(|f| f.name == "probe").unwrap());
        let f = &p.functions[map.0];
        let words = compute(
            p,
            ComputeOp::MapToHost { map: Some(map) },
            &f.params[0].ty,
            &f.return_ty,
            f.span,
        )
        .unwrap();
        let ins = inspect("masks", &words, [COMPUTE_WIDTH, 1]);
        // Match guards also emit logical ops. Require any/all to combine
        // lanes of the same mask, not just appear somewhere in the shader.
        let lane_source = |id, lane| {
            ins.iter().find_map(|&(op, a)| {
                (op == Op::CompositeExtract as u32 && a[1] == id && a[3] == lane).then(|| a[2])
            })
        };
        for op in [Op::LogicalAnd, Op::LogicalOr] {
            assert!(ins.iter().any(|&(code, a)| {
                code == op as u32
                    && lane_source(a[2], 0).is_some_and(|m| lane_source(a[3], 1) == Some(m))
            }));
        }
    }

    #[test]
    fn spirv_integer_bits() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/integer_bits.vro");
        let native = checked(&path);
        let p = &native.checked;
        for (name, counts) in [
            ("narrow", 3),
            ("wide", 2),
            ("signed_wide", 2),
            ("product", 0),
        ] {
            let map = FnId(p.functions.iter().position(|f| f.name == name).unwrap());
            let f = &p.functions[map.0];
            let words = compute(
                p,
                ComputeOp::MapToHost { map: Some(map) },
                &f.params[0].ty,
                &f.return_ty,
                f.span,
            )
            .unwrap();
            let ins = inspect(name, &words, [COMPUTE_WIDTH, 1]);
            assert_eq!(
                ins.iter()
                    .filter(|(op, _)| *op == Op::BitCount as u32)
                    .count(),
                counts
            );
        }
    }

    #[test]
    fn checked_aggregate_abi_and_f64_control_flow() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vulkan_checked.vro");
        let native = checked(&path);
        let p = &native.checked;
        let (&id, _) = p.gpu.kernels.iter().next().unwrap();
        let words = kernel(p, id).unwrap();
        let ins = inspect("record-fill", &words, [1, 1]);
        assert!(ins.iter().any(|(op, _)| *op == Op::AtomicAnd as u32));
        assert!(ins.iter().any(|(op, _)| *op == Op::AtomicOr as u32));

        let map = FnId(p.functions.iter().position(|f| f.name == "bits").unwrap());
        let f = &p.functions[map.0];
        let words = compute(
            p,
            ComputeOp::MapToHost { map: Some(map) },
            &f.params[0].ty,
            &f.return_ty,
            f.span,
        )
        .unwrap();
        let ins = inspect("strict-f64", &words, [COMPUTE_WIDTH, 1]);
        assert!(ins.contains(&(17, &[10]))); // Float64
        assert!(
            ins.iter()
                .filter(|(op, _)| *op == Op::ReturnValue as u32)
                .count()
                >= 2
        );
        assert!(
            ins.iter()
                .filter(|(op, _)| *op == Op::SelectionMerge as u32)
                .count()
                >= 2
        );
    }

    #[test]
    fn compute_and_generics() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let path = dir.path().join("main.vro");
        fs::write(&path,r#"
import std.compute
import std.compute.DeviceMutSpan
import std.gpu
portable fn plus(a: f32, b: f32) -> f32 { return a + b }
portable fn map(a: f32) -> f32 {
    return comptime if true { return a * 2.0 } else { a }
}
pub kernel[gpu] fn fill[T: Transfer + Copy, const N: int](grid: gpu.Grid[1, N], mut xs: DeviceMutSpan[T], value: T)
    requires N > 0
{
    for mut x in grid.partition(mut xs) { x = value }
}
fn main() -> ! gpu.Error {
    let d = gpu.open()?
    var a = d.allocate_zeroed.[u32](9)?
    var b = d.allocate_zeroed.[u64](4)?
    var x = mut a.span()
    var y = mut b.span()
    d.submit(fill, gpu.tiled.[1, 3]((1, 1)), mut x, 8u32)?.wait()?
    d.submit(fill.[u64, 2], gpu.tiled.[1, 2]((1, 1)), mut y, 7)?.wait()?
    let t = compute.Tensor.from_span([1.0f32]) catch _ => { return }
    if let Some(target) = compute.accelerator() {
        let _ = compute.map_reduce(target, t, map, plus, seed: 0.0, policy: .FixedTree) catch _ => { return }
    }
}
"#).unwrap();
        let p = checked(&path);
        let p = &p.checked;
        assert_eq!(p.gpu.kernels.len(), 2);
        for (&id, k) in &p.gpu.kernels {
            let cols = k.shape[1].as_const_integer().unwrap() as u32;
            let words = kernel(p, id).unwrap();
            let ins = inspect(&format!("fill-{cols}"), &words, [cols, 1]);
            assert!(ins.iter().any(|(op, a)| *op == 71 && a[1..] == [33, 1]));
        }
        let find = |name: &str| FnId(p.functions.iter().position(|f| f.name == name).unwrap());
        let map = find("map");
        let plus = find("plus");
        let span = p.functions[map.0].span;
        for (name, op, tin, tout, required) in [
            (
                "map_to_host",
                ComputeOp::MapToHost { map: Some(map) },
                Type::F32,
                Type::F32,
                133,
            ),
            (
                "map_reduce",
                ComputeOp::MapReduce {
                    map: Some(map),
                    reduce: Some(plus),
                },
                Type::F32,
                Type::F32,
                129,
            ),
            (
                "histogram_u8",
                ComputeOp::HistogramU8,
                Type::U8,
                Type::U64,
                234,
            ),
        ] {
            let words = compute(p, op, &tin, &tout, span).unwrap();
            let ins = inspect(name, &words, [COMPUTE_WIDTH, 1]);
            assert!(ins.iter().any(|(op, _)| *op == required));
            if name == "histogram_u8" {
                barrier(&ins);
            }
        }
    }
}
