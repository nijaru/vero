//! Source-owned storage presence, separate from descriptor DATA and readiness.
use super::{FunctionChecker, Initialization};
use crate::{
    ir::{Place, PlaceRoot, Ty, borrowing::Component},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn initialize_owned(&mut self, root: PlaceRoot, ty: &Ty) {
        for fields in self.program.owned_nodes(&self.inference.ty(ty)) {
            self.capabilities.set_node_initialized(
                &Place {
                    root: root.clone(),
                    fields,
                },
                true,
            );
        }
    }

    pub(super) fn set_owned_subtree(&mut self, place: &Place, initialized: bool) {
        let nodes = self
            .capabilities
            .owner_initialization_nodes(&place.root)
            .filter(|(node, _)| node.fields.starts_with(&place.fields))
            .map(|(node, _)| node.clone())
            .collect::<Vec<_>>();
        for node in nodes {
            self.capabilities.set_node_initialized(&node, initialized);
        }
    }

    pub(super) fn retire_owned(&mut self, place: &Place) {
        let retired: std::collections::BTreeSet<_> = self
            .storage(&place.root)
            .expect("owned storage")
            .subtree(&place.fields)
            .positions()
            .cloned()
            .collect();
        self.storage_mut(&place.root)
            .replace(&place.fields, &Default::default());
        if !retired.is_empty() {
            self.capabilities.forget(&retired);
        }
        self.set_owned_subtree(place, false);
    }

    pub(super) fn owned_node(&self, place: &Place) -> bool {
        self.capabilities.node_presence(place).is_some()
    }

    // Selecting an address requires present ancestors, not every sibling ready.
    // Reading/acquiring it additionally requires all of its descendants ready.
    pub(super) fn available_owned(&self, place: &Place, whole: bool, span: Span) -> Result<()> {
        if matches!(place.root, PlaceRoot::Local(_) | PlaceRoot::Temporary(_)) {
            // An empty product still has its own presence fact. A missing
            // schema is an internal invariant failure, not vacuous readiness.
            self.capabilities.node_initialization(&Place {
                root: place.root.clone(),
                fields: vec![],
            });
        }
        let missing = self
            .capabilities
            .owner_initialization_nodes(&place.root)
            .any(|(node, state)| {
                (place.fields.starts_with(&node.fields)
                    || (whole && node.fields.starts_with(&place.fields)))
                    && !state.is_initialized()
            });
        if !missing {
            return Ok(());
        }
        let (name, moved) = match place.root {
            PlaceRoot::Local(local) => (
                self.locals[local].name.as_str(),
                self.states[&local]
                    .moved_at
                    .iter()
                    .find(|(path, _)| {
                        place.fields.starts_with(path) || (whole && path.starts_with(&place.fields))
                    })
                    .map(|(_, span)| *span),
            ),
            _ => ("temporary", None),
        };
        let diagnostic = Diagnostic::new(
            span,
            "B001",
            format!("{name} was moved or is only partially initialized"),
        );
        Err(match moved {
            Some(moved) => diagnostic.related(moved, "moved here"),
            None => diagnostic,
        })
    }

    pub(super) fn storage_available(&self, place: &Place, span: Span) -> Result<()> {
        self.available_storage_lifetime(place, span)?;
        for target in self.physical(place) {
            self.available_owned(&target, false, span)?;
        }
        Ok(())
    }

    pub(super) fn replacement_available(&self, place: &Place, span: Span) -> Result<()> {
        if self.owned_node(place) {
            self.available_storage_lifetime(place, span)?;
            if !place.fields.is_empty() {
                let mut parent = place.clone();
                parent.fields.pop();
                self.storage_available(&parent, span)?;
            }
            Ok(())
        } else {
            self.available(place, span)
        }
    }

    pub(super) fn transferable_field(&self, place: &Place, span: Span) -> Result<()> {
        if !matches!(place.root, PlaceRoot::Local(_) | PlaceRoot::Temporary(_)) {
            return Err(Diagnostic::new(
                span,
                "B001",
                "cannot extract ownership from borrowed storage",
            ));
        }
        if place
            .fields
            .iter()
            .any(|edge| !matches!(edge, Component::Field(_)))
        {
            return Err(Diagnostic::new(
                span,
                "B001",
                "ownership transfer requires statically resolved owned record fields",
            ));
        }
        if !self.owned_node(place) {
            return Err(Diagnostic::new(
                span,
                "B001",
                "cannot move a field out of a type with custom Drop",
            ));
        }
        Ok(())
    }

    pub(super) fn node_presence(&self, place: &Place) -> Option<Initialization> {
        self.capabilities.node_presence(place)
    }
}
