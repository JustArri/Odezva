use ast::VarKind;
use serde::{Deserialize, Serialize};

pub mod ast;
pub mod engine;
pub mod lexer;
pub mod lines;
pub mod numeric;
pub mod parser;
pub mod runtime;
pub mod simplifier;

pub use crate::Real;

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ParameterId(pub usize);

impl std::fmt::Display for ParameterId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ExpressionId(pub usize);

impl std::fmt::Display for ExpressionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TableId(pub usize);

impl std::fmt::Display for TableId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterReference {
    pub span: Span,
    pub name: String,
    pub target: Option<ParameterId>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Variables {
    pub t: Real,
    pub x: Real,
    pub y: Real,
    pub z: Real,
    /// The copy indices' previews: copy 0 unless set.
    #[serde(default, skip_serializing_if = "CopyIndex::is_zero")]
    pub copy: CopyIndex,
    /// A stretch's parameter's preview.
    #[serde(default, skip_serializing_if = "is_zero_real")]
    pub u: Real,
}

fn is_zero_real(value: &Real) -> bool {
    *value == 0.0
}

/// Which copy an expression is evaluated for: `$i`, `$j` and `$k` of the
/// nearest array, `$n` of the nearest mirror, polar or symmetric node.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CopyIndex {
    #[serde(default)]
    pub i: u32,
    #[serde(default)]
    pub j: u32,
    #[serde(default)]
    pub k: u32,
    #[serde(default)]
    pub n: u32,
    /// The state a masked array gives the copy.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub m: u32,
}

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

impl CopyIndex {
    pub const ZERO: Self = Self {
        i: 0,
        j: 0,
        k: 0,
        n: 0,
        m: 0,
    };

    pub fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }

    /// The value of index variable `kind`; `None` for others.
    pub fn get(&self, kind: VarKind) -> Option<u32> {
        match kind {
            VarKind::I => Some(self.i),
            VarKind::J => Some(self.j),
            VarKind::K => Some(self.k),
            VarKind::N => Some(self.n),
            VarKind::M => Some(self.m),
            _ => None,
        }
    }

    /// Only the indices `used` names, the others 0: two copies whose used
    /// indices agree evaluate alike.
    pub fn restricted(self, used: engine::VariableDependencies) -> Self {
        Self {
            i: if used.i { self.i } else { 0 },
            j: if used.j { self.j } else { 0 },
            k: if used.k { self.k } else { 0 },
            n: if used.n { self.n } else { 0 },
            m: if used.m { self.m } else { 0 },
        }
    }
}
