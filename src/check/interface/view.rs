//! One projected set of facts for both CLI presentations. Not an API artifact.
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fmt::{self, Write},
};

#[derive(Serialize)]
pub(super) struct View<'a> {
    pub module: &'a str,
    pub declarations: Vec<DeclarationView>,
}

#[derive(Serialize)]
pub(super) struct DeclarationView {
    pub name: String,
    pub public: bool,
    #[serde(flatten)]
    pub details: Details,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Details {
    Function {
        #[serde(flatten)]
        contract: Callable,
        #[serde(skip_serializing_if = "Option::is_none")]
        implementation: Option<String>,
    },
    TraitMethod {
        #[serde(flatten)]
        contract: Callable,
    },
    Alias {
        #[serde(flatten)]
        header: Header,
        target: String,
    },
    Record {
        #[serde(flatten)]
        header: Header,
        properties: Properties,
        fields: Vec<NamedType>,
        members: Vec<DeclarationView>,
    },
    Enum {
        #[serde(flatten)]
        header: Header,
        properties: Properties,
        variants: Vec<(String, Option<VariantPayload>)>,
        members: Vec<DeclarationView>,
    },
    Trait {
        associated_types: Vec<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        associated_bounds: Vec<AssociatedBound>,
        members: Vec<DeclarationView>,
    },
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum VariantPayload {
    Positional(String),
    Named { fields: Vec<NamedType> },
}

#[derive(Serialize)]
pub(super) struct AssociatedBound {
    pub member: String,
    #[serde(rename = "trait")]
    pub trait_name: String,
    pub equalities: BTreeMap<String, String>,
}

#[derive(Serialize)]
pub(super) struct Header {
    pub binders: Vec<Binder>,
    pub bounds: Vec<String>,
}

#[derive(Serialize)]
pub(super) struct Binder {
    pub kind: &'static str,
    pub name: String,
    pub role: &'static str,
}

#[derive(Serialize)]
pub(super) struct NamedType {
    pub name: String,
    pub ty: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modifier: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Callable {
    #[serde(flatten)]
    pub header: Header,
    pub parameters: Vec<NamedType>,
    pub result: String,
}

#[derive(Serialize)]
pub(super) struct Properties {
    pub copy: &'static str,
    pub provably_uninhabited: bool,
    pub custom_drop: bool,
    pub must_use: bool,
}

impl View<'_> {
    pub fn render(&self, json: bool) -> Result<String, String> {
        if json {
            return serde_json::to_string_pretty(self)
                .map(|json| json + "\n")
                .map_err(|error| format!("cannot serialize checked interface: {error}"));
        }
        let mut out = String::new();
        writeln!(&mut out, "module {}", self.module).unwrap();
        for declaration in &self.declarations {
            declaration.write(&mut out, "").unwrap();
        }
        Ok(out)
    }
}

impl DeclarationView {
    fn write(&self, out: &mut String, indent: &str) -> fmt::Result {
        write!(out, "{indent}{}", if self.public { "pub " } else { "" })?;
        match &self.details {
            Details::Function {
                contract,
                implementation,
            } => {
                writeln!(out, "fn {}{contract}", self.name)?;
                if let Some(target) = implementation {
                    writeln!(out, "{indent}  implementation: {target}")?;
                }
            }
            Details::TraitMethod { contract } => writeln!(out, "trait fn {}{contract}", self.name)?,
            Details::Alias { header, target } => {
                writeln!(
                    out,
                    "type {}{} = {target}{}",
                    self.name,
                    header.slots(),
                    header.bounds()
                )?;
            }
            Details::Record {
                header,
                properties,
                fields,
                members,
            } => {
                writeln!(
                    out,
                    "struct {}{}{}",
                    self.name,
                    header.slots(),
                    header.bounds()
                )?;
                properties.write(out, indent)?;
                for field in fields {
                    writeln!(out, "{indent}  {field}")?;
                }
                Self::members(out, indent, members)?;
            }
            Details::Enum {
                header,
                properties,
                variants,
                members,
            } => {
                writeln!(
                    out,
                    "enum {}{}{}",
                    self.name,
                    header.slots(),
                    header.bounds()
                )?;
                properties.write(out, indent)?;
                for (name, payload) in variants {
                    write!(out, "{indent}  .{name}")?;
                    match payload {
                        None => {}
                        Some(VariantPayload::Positional(ty)) => write!(out, "({ty})")?,
                        Some(VariantPayload::Named { fields }) if fields.is_empty() => {
                            write!(out, " {{}}")?
                        }
                        Some(VariantPayload::Named { fields }) => {
                            write!(out, " {{ ")?;
                            for (index, field) in fields.iter().enumerate() {
                                if index > 0 {
                                    write!(out, ", ")?;
                                }
                                write!(out, "{field}")?;
                            }
                            write!(out, " }}")?;
                        }
                    }
                    writeln!(out)?;
                }
                Self::members(out, indent, members)?;
            }
            Details::Trait {
                associated_types,
                associated_bounds,
                members,
            } => {
                writeln!(out, "trait {}", self.name)?;
                let mut bounds = associated_bounds.iter().peekable();
                for name in associated_types {
                    write!(out, "{indent}  type {name}")?;
                    if let Some(bound) = bounds.next_if(|bound| &bound.member == name) {
                        write!(out, ": {}", bound.trait_name)?;
                        if !bound.equalities.is_empty() {
                            write!(out, "[")?;
                            for (index, (member, expected)) in bound.equalities.iter().enumerate() {
                                if index > 0 {
                                    write!(out, ", ")?;
                                }
                                write!(out, "{member} = {expected}")?;
                            }
                            write!(out, "]")?;
                        }
                    }
                    writeln!(out)?;
                }
                Self::members(out, indent, members)?;
            }
        }
        Ok(())
    }

    fn members(out: &mut String, indent: &str, members: &[Self]) -> fmt::Result {
        let nested = format!("{indent}  ");
        for member in members {
            member.write(out, &nested)?;
        }
        Ok(())
    }
}

impl Header {
    fn slots(&self) -> String {
        let names = |role| {
            self.binders
                .iter()
                .filter(move |binder| binder.role == role)
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let explicit = names("explicit");
        if explicit.is_empty() {
            String::new()
        } else {
            format!("[{explicit}]")
        }
    }

    fn bounds(&self) -> String {
        if self.bounds.is_empty() {
            String::new()
        } else {
            format!(" where {}", self.bounds.join(", "))
        }
    }
}

impl fmt::Display for Binder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.kind == "origin" {
            f.write_str("origin ")?;
        }
        f.write_str(&self.name)
    }
}

impl fmt::Display for Callable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parameters = self
            .parameters
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        write!(
            f,
            "{}({parameters}) -> {}{}",
            self.header.slots(),
            self.result,
            self.header.bounds()
        )?;
        for (role, label) in [
            ("implementation", "implementation binders"),
            ("implicit", "implicit binders"),
        ] {
            let binders = self
                .header
                .binders
                .iter()
                .filter(|binder| binder.role == role)
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            if !binders.is_empty() {
                write!(f, "; {label}: {binders}")?;
            }
        }
        Ok(())
    }
}

impl fmt::Display for NamedType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(modifier) = self.modifier {
            write!(f, "{modifier} ")?;
        }
        write!(f, "{}: {}", self.name, self.ty)?;
        if let Some(default) = &self.default {
            write!(f, " = {default}")?;
        }
        Ok(())
    }
}

impl Properties {
    fn write(&self, out: &mut String, indent: &str) -> fmt::Result {
        write!(out, "{indent}  Copy: {}", self.copy)?;
        for (present, name) in [
            (self.provably_uninhabited, "Uninhabited"),
            (self.custom_drop, "custom Drop"),
            (self.must_use, "@must_use"),
        ] {
            if present {
                write!(out, ", {name}")?;
            }
        }
        writeln!(out)
    }
}
