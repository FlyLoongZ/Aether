//! Result shape for mutations that may be handled locally.

/// Outcome of a local mutation path.
///
/// The four cases are distinct on purpose: callers must be able to tell "there
/// was nothing to mutate" from "the store is unavailable", because the first is
/// a 404 and the second must not be silently swallowed.
#[derive(Debug, Clone, PartialEq)]
pub enum LocalMutationOutcome<T> {
    Applied(T),
    NotFound,
    Invalid(String),
    Unavailable,
}
