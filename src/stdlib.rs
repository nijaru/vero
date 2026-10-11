//! Fixed embedded standard modules; no package lookup or user-controlled trust.
use crate::{ir::Builtin, source::Source};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Module {
    Alloc,
    Text,
}

impl Module {
    pub fn named(path: &[String]) -> Option<Self> {
        match path {
            [name] if name == "alloc" => Some(Self::Alloc),
            [name] if name == "text" => Some(Self::Text),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Alloc => "std::alloc",
            Self::Text => "std::text",
        }
    }

    pub fn source(self) -> Source {
        match self {
            Self::Alloc => Source {
                path: "<std/alloc.vro>".into(),
                text: include_str!("../std/alloc.vro").into(),
            },
            Self::Text => Source {
                path: "<std/text.vro>".into(),
                text: include_str!("../std/text.vro").into(),
            },
        }
    }

    // These operations are recognized only in the embedded defining module,
    // never by a filesystem path, import alias, or user-authored module name.
    pub fn intrinsic(self, name: &str) -> Option<Builtin> {
        match (self, name) {
            (Self::Alloc, "_bytes_try_reserve") => Some(Builtin::TryReserveBytes),
            (Self::Text, "_text_view") => Some(Builtin::TrustedTextView),
            (Self::Text, "_text_copy") => Some(Builtin::CopyTextBytes),
            (Self::Text, "_text_append") => Some(Builtin::AppendTextBytes),
            _ => None,
        }
    }
}
