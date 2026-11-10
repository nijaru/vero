use crate::check::authority::proof::Proof;

// Candidate retention may include DATA on some alternatives without supplying
// it on all of them. Physical presence is qualified separately by value shape.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::check::body) struct Supply {
    pub possible: bool,
    // DATA evidence and typed occurrence shape are independent. In particular,
    // call validity promises cannot prove that an occurrence is absent.
    absent: bool,
    guaranteed: Proof,
    // Public conditional readiness, checked on every normal producer exit.
    when_present: Proof,
    // Independently established conditional proof, not a promise of physical
    // presence. Recursive type-level readiness cannot publish this evidence.
    established_when_present: Proof,
}

impl Supply {
    pub fn real() -> Self {
        Self {
            possible: true,
            absent: false,
            guaranteed: Proof::yes(),
            when_present: Proof::yes(),
            established_when_present: Proof::yes(),
        }
    }

    pub fn lifetime() -> Self {
        Self {
            possible: false,
            absent: false,
            guaranteed: Proof::no(),
            when_present: Proof::no(),
            established_when_present: Proof::no(),
        }
    }

    // Only verified current owner shape can introduce vacuous truth. Missing
    // addresses, candidates, or roles are not evidence of physical absence.
    pub fn absent() -> Self {
        Self {
            possible: false,
            absent: true,
            guaranteed: Proof::no(),
            when_present: Proof::yes(),
            established_when_present: Proof::yes(),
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
            result.absent &= value.absent;
            result.guaranteed = result.guaranteed.and(&value.guaranteed);
            result.when_present = result.when_present.and(&value.when_present);
            result.established_when_present = result
                .established_when_present
                .and(&value.established_when_present);
        }
        result
    }

    pub fn without_universal(mut self) -> Self {
        self.guaranteed = Proof::no();
        self
    }

    pub fn within(mut self, ancestor: &Self) -> Self {
        // An absent ancestor removes this occurrence, but loaded ancestors'
        // DATA requirements still apply before that absence can be exercised.
        self.absent |= ancestor.absent;
        self.possible &= !self.absent;
        self.guaranteed = self.guaranteed.and(&ancestor.guaranteed);
        self.when_present = self.when_present.and(&ancestor.when_present);
        self.established_when_present = self
            .established_when_present
            .and(&ancestor.established_when_present);
        self
    }

    pub fn called(
        mut self,
        universal: &Proof,
        conditional: &Proof,
        suppliers: &Proof,
        established: &Proof,
    ) -> Self {
        self.absent = false;
        self.guaranteed = self.guaranteed.and(universal);
        self.when_present = conditional.and(suppliers);
        self.established_when_present = established.clone();
        self
    }

    pub fn is_absent(&self) -> bool {
        self.absent && self.when_present == Proof::yes()
    }

    pub fn when_present(&self) -> &Proof {
        &self.when_present
    }

    pub fn established_when_present(&self) -> &Proof {
        &self.established_when_present
    }

    #[cfg(test)]
    pub fn guarantee(&self) -> &Proof {
        &self.guaranteed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_valid_typed_shape_proves_absence() {
        let lifetime = Supply::lifetime();
        let absent = Supply::absent();
        assert!(Supply::real().within(&absent).is_absent());
        assert!(!absent.clone().within(&lifetime).is_absent());
        assert!(!Supply::alternatives([&absent, &lifetime]).is_absent());
        // A callee can promise conditional validity without promising that
        // its result or a writable caller slot stays physically absent.
        for source in [lifetime, absent] {
            assert!(
                !source
                    .called(&Proof::yes(), &Proof::yes(), &Proof::yes(), &Proof::yes())
                    .is_absent()
            );
        }
    }
}
