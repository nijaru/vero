use crate::check::authority::proof::Proof;

// Candidate retention may include DATA on some alternatives without supplying
// it on all of them. Physical presence is qualified separately by value shape.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::check::body) struct Supply {
    pub possible: bool,
    guaranteed: Proof,
}

impl Supply {
    pub fn real() -> Self {
        Self {
            possible: true,
            guaranteed: Proof::yes(),
        }
    }

    pub fn lifetime() -> Self {
        Self {
            possible: false,
            guaranteed: Proof::no(),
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
        }
        result
    }

    pub fn qualify(mut self, proof: &Proof) -> Self {
        self.guaranteed = self.guaranteed.and(proof);
        self
    }

    pub fn guarantee(&self) -> &Proof {
        &self.guaranteed
    }
}
