//! Names for parts of a codebase that can be claimed.

use serde::{Deserialize, Serialize};

/// A path, optionally followed by `#symbol`: `src/auth.rs#login`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Area(String);

impl Area {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether editing one could affect the other: equal, or one contains it.
    pub fn overlaps(&self, other: &Area) -> bool {
        self.contains(other) || other.contains(self)
    }

    fn contains(&self, inner: &Area) -> bool {
        inner
            .0
            .strip_prefix(&self.0)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '#']))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlap(a: &str, b: &str) -> bool {
        let (a, b) = (Area::new(a), Area::new(b));
        assert_eq!(a.overlaps(&b), b.overlaps(&a), "must be symmetric");
        a.overlaps(&b)
    }

    #[test]
    fn a_file_overlaps_the_symbols_inside_it() {
        assert!(overlap("src/auth.rs", "src/auth.rs#login"));
    }

    #[test]
    fn a_folder_overlaps_the_files_inside_it() {
        assert!(overlap("src/auth", "src/auth/login.rs#f"));
    }

    #[test]
    fn two_symbols_in_one_file_do_not_overlap() {
        assert!(!overlap("src/auth.rs#login", "src/auth.rs#logout"));
    }

    #[test]
    fn a_shared_name_prefix_is_not_containment() {
        assert!(!overlap("src/auth", "src/authz.rs"));
        assert!(!overlap("a.rs#log", "a.rs#login"));
    }
}
