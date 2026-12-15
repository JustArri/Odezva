//! Application-specific scalar expressions for parametric geometry and EM
//! simulation inputs.
//!
//! [`engine::Engine`] owns the editable expression graph and reports the
//! effects of parameter changes. [`runtime::ExpressionRuntime`] compiles a
//! fixed selection from that graph for repeated evaluation over a replaceable
//! coordinate discretization. Language syntax and runtime lifecycle are
//! described in `LANGUAGE.md` and `RUNTIME.md` at the crate root.

#![warn(missing_docs)]

pub mod ast;
pub mod engine;
pub mod lexer;
pub mod numeric;
pub mod parser;
pub mod runtime;
pub mod simplifier;

/// Floating-point representation used by expressions and runtime values.
pub type Real = f64;

/// Stable identifier for a parameter owned by an [`engine::Engine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParameterId(pub usize);

impl std::fmt::Display for ParameterId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Stable identifier for an expression owned by an [`engine::Engine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExpressionId(pub usize);

impl std::fmt::Display for ExpressionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Half-open byte range within expression source text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    /// Inclusive starting byte offset.
    pub start: usize,
    /// Exclusive ending byte offset.
    pub end: usize,
}

/// A parameter name occurrence and its currently resolved engine target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterReference {
    /// Location of the name in the expression source.
    pub span: Span,
    /// Parameter name as written in the source.
    pub name: String,
    /// Resolved parameter, or `None` when the name is currently unresolved.
    pub target: Option<ParameterId>,
}

/// Values of the application variables for one scalar engine evaluation.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Variables {
    /// Time variable `$t`.
    pub t: Real,
    /// Spatial variable `$x`.
    pub x: Real,
    /// Spatial variable `$y`.
    pub y: Real,
    /// Spatial variable `$z`.
    pub z: Real,
}
