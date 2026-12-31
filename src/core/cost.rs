//! What a phrase cost and how sure we are about it.

/// Cost of one phrase, in provider credits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cost {
    /// Reported by the provider for this very request.
    Exact(f64),
    /// Derived from the change in the account balance.
    Approximate(f64),
    /// Audio length times the model rate.
    Estimated(f64),
    /// The provider does not charge, such as a local model.
    Free,
    /// No source worked. The interface must never show this as zero.
    Unknown,
}
