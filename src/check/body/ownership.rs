//! Sparse source-owned presence, separate from descriptor DATA and readiness.
//! Untouched subtrees inherit an ancestor's relational presence; only operations
//! on selected subtrees create overrides. Whole writes reset those overrides.
use super::{FunctionChecker, Initialization};
use crate::{
    ir::{Place, PlaceRoot, borrowing::Component},
    source::{Diagnostic, Result, Span},
};

impl FunctionChecker<'_> {
    pub(super) fn initialize_owned(&mut self, root: PlaceRoot) {
        self.set_owned_subtree(
            &Place {
                root,
                fields: vec![],
            },
            true,
        );
    }

    pub(super) fn set_owned_subtree(&mut self, place: &Place, initialized: bool) {
        let nodes = self
            .capabilities
            .owner_initialization_nodes(&place.root)
            .filter(|(node, _)| node.fields.starts_with(&place.fields))
            .map(|(node, _)| node.clone())
            .chain([place.clone()])
            .collect::<std::collections::BTreeSet<_>>();
        self.capabilities.set_initialized_nodes(nodes, initialized);
    }

    pub(super) fn retire_owned(&mut self, place: &Place) {
        let retired: std::collections::BTreeSet<_> = self
            .storage(&place.root)
            .expect("owned storage")
            .subtree(&place.fields)
            .observations()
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
        let ty = match place.root {
            PlaceRoot::Local(local) => &self.locals[local].ty,
            PlaceRoot::Temporary(span) => &self.temporary_contents[&span].ty,
            _ => return false,
        };
        let mut ty = self.inference.ty(ty);
        for edge in &place.fields {
            let Component::Field(field) = edge else {
                return false;
            };
            if self.program.product_len(&ty).is_none() || self.program.destructor(&ty).is_some() {
                return false;
            }
            ty = self.program.field_type(&ty, *field);
        }
        true
    }

    // Check a conditional dependency only in worlds where a required node
    // is not initialized. The caller must prove that no such world selects
    // the dependency, including frozen validity requirements when relevant.
    pub(super) fn available_when_selected(
        &self,
        target: &Place,
        whole: bool,
        span: Span,
        selected: impl Fn(&super::capabilities::Frame) -> bool,
    ) -> Result<()> {
        let available = self.available_owned(target, whole, span);
        if available.is_ok() || !matches!(target.root, PlaceRoot::Temporary(_)) {
            return available;
        }
        for (node, state) in self.capabilities.owner_initialization_nodes(&target.root) {
            if (target.fields.starts_with(&node.fields)
                || (whole && node.fields.starts_with(&target.fields)))
                && !state.is_initialized()
            {
                let mut absent = self.capabilities.clone();
                if absent.restrict_node_initialized(node, false) && selected(&absent) {
                    return available;
                }
            }
        }
        Ok(())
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
        self.owned_node(place)
            .then(|| self.capabilities.node_initialization(place))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::{Names, aliases::Aliases, body::Prepared};

    #[test]
    fn untouched_type_dags_need_one_presence_fact_not_one_per_logical_field() {
        let mut source = "struct D0{};".to_string();
        for level in 1..=8 {
            source.push_str(&format!(
                "struct D{level}{{left:D{},right:D{}}};",
                level - 1,
                level - 1
            ));
        }
        source.push_str("fn f(value:D8)->void{()}");
        let program = crate::check_source(&source).unwrap();
        let syntax = crate::parser::parse(&source, 0).unwrap();
        let crate::ast::Decl::Function(function) = syntax.declarations.last().unwrap() else {
            unreachable!()
        };
        let names = Names {
            inputs: &[],
            module_owners: &[],
            local_members: &[],
            symbols: vec![],
            methods: Default::default(),
            traits: Default::default(),
            aliases: Aliases::new(vec![]),
        };
        let prepared = Prepared::resolve(&program, &names, 0, 0, function).unwrap();
        let mut warnings = vec![];
        let suppliers = crate::check::families::Suppliers::new(&program);
        let mut checker = FunctionChecker::new(&suppliers, &mut warnings, 0, prepared);
        assert_eq!(checker.capabilities.initialization_nodes().count(), 1);
        let root = Place::binding(0);
        let leaf = Place {
            root: root.root.clone(),
            fields: vec![Component::Field(0); 8],
        };
        checker.retire_owned(&leaf);
        assert_eq!(checker.capabilities.initialization_nodes().count(), 2);
        assert_eq!(
            checker
                .available_owned(&root, true, function.span)
                .unwrap_err()
                .code,
            "B001"
        );
        let left = Place {
            root: root.root.clone(),
            fields: vec![Component::Field(0)],
        };
        checker.set_owned_subtree(&left, false);
        assert_eq!(checker.capabilities.initialization_nodes().count(), 3);
        assert_eq!(
            checker
                .replacement_available(&leaf, function.span)
                .unwrap_err()
                .code,
            "B001"
        );
        checker.set_owned_subtree(&left, true);
        checker.available_owned(&root, true, function.span).unwrap();
        checker
            .cleanup_owner(&crate::ir::cleanup::Owner::Local(0), function.span)
            .unwrap();
        assert_eq!(
            checker.capabilities.initialization_nodes().count(),
            3,
            "cleanup must not expand untouched descendants"
        );
        assert_eq!(
            checker.capabilities.initialization(0),
            Initialization::Uninitialized
        );
    }
}
