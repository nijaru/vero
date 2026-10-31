//! Immutable coordinate subtrees shared by checker snapshots. Allocation identity
//! only short-circuits comparison; independently allocated equal values still
//! identify the same coordinate.
use std::{cmp::Ordering, ops::Deref, sync::Arc};

#[derive(Debug)]
pub struct Shared<T>(Arc<T>);

impl<T> From<T> for Shared<T> {
    fn from(value: T) -> Self {
        Self(Arc::new(value))
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Deref for Shared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> AsRef<T> for Shared<T> {
    fn as_ref(&self) -> &T {
        &self.0
    }
}

impl<T: Eq> PartialEq for Shared<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl<T: Eq> Eq for Shared<T> {}

impl<T: Ord> PartialOrd for Shared<T> {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl<T: Ord> Ord for Shared<T> {
    fn cmp(&self, other: &Self) -> Ordering {
        if Arc::ptr_eq(&self.0, &other.0) {
            Ordering::Equal
        } else {
            self.0.cmp(&other.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sharing_preserves_structural_equality_and_ordering() {
        let values = [vec![], vec![0], vec![0, 1], vec![1]];
        for left in &values {
            let shared = Shared::from(left.clone());
            for right in &values {
                let distinct = Shared::from(right.clone());
                for candidate in [shared.clone(), distinct] {
                    assert_eq!(shared == candidate, *left == *candidate);
                    assert_eq!(shared.cmp(&candidate), left.cmp(&candidate));
                }
            }
        }
    }
}
