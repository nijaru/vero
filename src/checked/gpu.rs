//! Checked GPU descriptors and launch metadata, shared by checking and lowering.
use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum GpuType {
    Device,
    Buffer,
    Span,
    MutSpan,
    Launch,
    Grid,
    Block,
    Tile,
    TileRow,
    Partition,
    Completion,
}

impl GpuType {
    pub(crate) fn dimensions(self, args: &[Type]) -> &[Type] {
        match self {
            Self::Grid | Self::Block | Self::Launch => args,
            Self::Tile | Self::TileRow => &args[1..],
            _ => &[],
        }
    }

    pub(crate) fn owns_resource(self) -> bool {
        matches!(self, Self::Device | Self::Buffer | Self::Completion)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct GpuProgram {
    pub types: BTreeMap<StructId, (GpuType, Vec<Type>)>,
    pub kernels: BTreeMap<FnId, Kernel>,
    pub portable_headers: BTreeMap<FnId, Span>,
    pub additions: BTreeMap<FnId, AdditionalCapabilities>,
    /// Cache dependencies of kernel proofs and inferred capability checks,
    /// including host-callable helpers and edges absent from executable MIR.
    pub reachable_functions: std::collections::BTreeSet<FnId>,
    pub device_functions: std::collections::BTreeSet<FnId>,
    pub strict_functions: std::collections::BTreeSet<FnId>,
    pub compute_runtime: bool,
}

impl GpuProgram {
    pub fn additions(&self, id: FnId) -> AdditionalCapabilities {
        self.additions.get(&id).copied().unwrap_or_default()
    }

    pub fn kind(&self, ty: &Type) -> Option<GpuType> {
        self.descriptor(ty).map(|(kind, _)| kind)
    }

    pub fn descriptor<'a>(&'a self, ty: &'a Type) -> Option<(GpuType, &'a [Type])> {
        let Type::Struct(id, args) = ty else {
            return None;
        };
        let (kind, concrete) = self.types.get(id)?;
        Some((*kind, if args.is_empty() { concrete } else { args }))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Kernel {
    pub shape: [Type; 2],
    pub weaker_profile: Option<Span>,
    pub strict_f32: bool,
    pub requires: Option<Admission>,
    pub partitioned: Vec<usize>,
}

/// Only expressions that can be evaluated on the host before dispatch.
#[derive(Clone, Debug, serde::Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub(crate) enum Admission {
    Integer(i64),
    ConstParam(usize),
    Bool(bool),
    Groups(usize),
    Length(usize),
    Binary {
        op: BinaryOp,
        left: Box<Self>,
        right: Box<Self>,
    },
    Not(Box<Self>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GpuOp {
    Open,
    Linear,
    Tiled,
    Upload,
    Zeroed,
    Filled,
    Span,
    SpanMut,
    AsSpan,
    Len,
    Download,
    Wait,
    Submit(FnId),
    Groups,
    Block,
    Index,
    Lane,
    Tabulate(Option<FnId>),
    Sync,
    Partition,
    MaskedLoad,
    MaskedStore,
}

impl GpuOp {
    /// Entering the host driver can block, including during initialization.
    /// Device-side synchronization does not park the calling host thread.
    pub(crate) fn may_block(self) -> bool {
        match self {
            Self::Open
            | Self::Upload
            | Self::Zeroed
            | Self::Filled
            | Self::Download
            | Self::Wait
            | Self::Submit(_) => true,
            Self::Linear
            | Self::Tiled
            | Self::Span
            | Self::SpanMut
            | Self::AsSpan
            | Self::Len
            | Self::Groups
            | Self::Block
            | Self::Index
            | Self::Lane
            | Self::Tabulate(_)
            | Self::Sync
            | Self::Partition
            | Self::MaskedLoad
            | Self::MaskedStore => false,
        }
    }

    pub(crate) fn device_only(self) -> bool {
        matches!(
            self,
            Self::Groups
                | Self::Block
                | Self::Index
                | Self::Lane
                | Self::Tabulate(_)
                | Self::Sync
                | Self::Partition
                | Self::MaskedLoad
                | Self::MaskedStore
        )
    }
}
