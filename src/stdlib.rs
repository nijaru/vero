//! Fixed embedded standard modules; no package lookup or user-controlled trust.
use crate::{
    ir::{Builtin, TrapKind},
    source::Source,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Module {
    Alloc,
    Bytes,
    Core,
    Fmt,
    Io,
    Iter,
    Num,
    Option,
    Process,
    Slice,
    Text,
}

impl Module {
    pub fn named(path: &[String]) -> Option<Self> {
        match path {
            [name] if name == "alloc" => Some(Self::Alloc),
            [name] if name == "bytes" => Some(Self::Bytes),
            [name] if name == "core" => Some(Self::Core),
            [name] if name == "fmt" => Some(Self::Fmt),
            [name] if name == "io" => Some(Self::Io),
            [name] if name == "iter" => Some(Self::Iter),
            [name] if name == "num" => Some(Self::Num),
            [name] if name == "option" => Some(Self::Option),
            [name] if name == "process" => Some(Self::Process),
            [name] if name == "slice" => Some(Self::Slice),
            [name] if name == "text" => Some(Self::Text),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Alloc => "std::alloc",
            Self::Bytes => "std::bytes",
            Self::Core => "std::core",
            Self::Fmt => "std::fmt",
            Self::Io => "std::io",
            Self::Iter => "std::iter",
            Self::Num => "std::num",
            Self::Option => "std::option",
            Self::Process => "std::process",
            Self::Slice => "std::slice",
            Self::Text => "std::text",
        }
    }

    pub fn source(self) -> Source {
        match self {
            Self::Alloc => Source::new("<std/alloc.vro>", include_str!("../std/alloc.vro")),
            Self::Bytes => Source::new("<std/bytes.vro>", include_str!("../std/bytes.vro")),
            Self::Core => Source::new("<std/core.vro>", include_str!("../std/core.vro")),
            Self::Fmt => Source::new("<std/fmt.vro>", include_str!("../std/fmt.vro")),
            Self::Io => Source::new("<std/io.vro>", include_str!("../std/io.vro")),
            Self::Iter => Source::new("<std/iter.vro>", include_str!("../std/iter.vro")),
            Self::Num => Source::new("<std/num.vro>", include_str!("../std/num.vro")),
            Self::Option => Source::new("<std/option.vro>", include_str!("../std/option.vro")),
            Self::Process => Source::new("<std/process.vro>", include_str!("../std/process.vro")),
            Self::Slice => Source::new("<std/slice.vro>", include_str!("../std/slice.vro")),
            Self::Text => Source::new("<std/text.vro>", include_str!("../std/text.vro")),
        }
    }

    // These operations are recognized only in the embedded defining module,
    // never by a filesystem path, import alias, or user-authored module name.
    pub fn intrinsic(self, name: &str) -> Option<Builtin> {
        match (self, name) {
            (Self::Core | Self::Option, "_trap") => Some(Builtin::Trap(TrapKind::Precondition)),
            (Self::Process, "_argument_count") => Some(Builtin::ArgumentCount),
            (Self::Process, "_argument") => Some(Builtin::Argument),
            (Self::Io, "_read_file") => Some(Builtin::ReadFile),
            (Self::Io, "_read_stdin") => Some(Builtin::ReadStdin),
            (Self::Io, "_stdout_write_all") => Some(Builtin::StdoutWriteAll),
            (Self::Io, "_stderr_write_all") => Some(Builtin::StderrWriteAll),
            (Self::Io, "_stdout_write_int") => Some(Builtin::StdoutWriteInt),
            (Self::Io, "_stderr_write_int") => Some(Builtin::StderrWriteInt),
            // A shared byte slice already has the ByteView ABI. This checked
            // bridge stays private until the source byte aliases are unified.
            (Self::Io, "_slice_bytes") => Some(Builtin::AsBytes),
            (Self::Alloc, "_bytes_new") => Some(Builtin::Bytes),
            (Self::Alloc, "_bytes_try_reserve") => Some(Builtin::TryReserveBytes),
            (Self::Alloc, "_bytes_try_extend") => Some(Builtin::TryExtendBytes),
            (Self::Alloc, "_bytes_try_push") => Some(Builtin::TryPushBytes),
            (Self::Text, "_allocation_oom") => Some(Builtin::Trap(TrapKind::OutOfMemory)),
            (Self::Text, "_allocation_overflow") => Some(Builtin::Trap(TrapKind::CapacityOverflow)),
            (Self::Text, "_text_try_append_within") => Some(Builtin::TryAppendTextWithin),
            (Self::Text, "_text_view") => Some(Builtin::TrustedTextView),
            (Self::Text, "_frozen_text_view") => Some(Builtin::FrozenTextView),
            (Self::Text, "_frozen_text_len") => Some(Builtin::FrozenTextLen),
            (Self::Text, "_text_empty") => Some(Builtin::EmptyTextBacking),
            (Self::Text, "_text_freeze") => Some(Builtin::FreezeTextBacking),
            (Self::Text, "_text_share") => Some(Builtin::ShareTextBacking),
            (Self::Text, "_text_recover_bytes") => Some(Builtin::RecoverTextBytes),
            _ => None,
        }
    }
}
