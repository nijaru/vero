use crate::check::authority::proof::Proof;

// Candidate retention may include DATA on some alternatives without supplying
// it on all of them. Physical presence is qualified separately by value shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::check::body) struct Supply {
    pub possible: bool,
    guaranteed: Proof,
    when_present: Proof,
}

impl Supply {
    pub fn real() -> Self {
        Self {
            possible: true,
            guaranteed: Proof::yes(),
            when_present: Proof::yes(),
        }
    }

    pub fn lifetime() -> Self {
        Self {
            possible: false,
            guaranteed: Proof::no(),
            when_present: Proof::no(),
        }
    }

    // Only verified current owner shape can introduce vacuous truth. Missing
    // addresses, candidates, or roles are not evidence of physical absence.
    pub fn absent() -> Self {
        Self {
            possible: false,
            guaranteed: Proof::no(),
            when_present: Proof::yes(),
        }
    }

    pub fn alternatives<'a>(values: impl IntoIterator<Item = &'a Self>) -> Self {
        let mut values = values.into_iter();
        let Some(first) = values.next() else {
            return Self::lifetime();
        };
        let mut result = first.clone();
        for value in values {
            result.possible |= value.possible;
            result.guaranteed = result.guaranteed.and(&value.guaranteed);
            result.when_present = result.when_present.and(&value.when_present);
        }
        result
    }

    pub fn without_universal(mut self) -> Self {
        self.guaranteed = Proof::no();
        self
    }

    pub fn within(mut self, ancestor: &Self) -> Self {
        self.guaranteed = self.guaranteed.and(&ancestor.guaranteed);
        self.when_present = self.when_present.and(&ancestor.when_present);
        self
    }

    pub fn called(mut self, universal: &Proof, conditional: &Proof, suppliers: &Proof) -> Self {
        self.guaranteed = self.guaranteed.and(universal);
        self.when_present = conditional.and(suppliers);
        self
    }

    pub fn when_present(&self) -> &Proof {
        &self.when_present
    }

    #[cfg(test)]
    pub fn guarantee(&self) -> &Proof {
        &self.guaranteed
    }
}
