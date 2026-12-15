//! Abstract syntax tree and vocabulary for the expression language.
//!
//! Parsing produces [`AstNode`] values, while Engine binding information is
//! stored separately. Nodes can be rendered back to normalized source text for
//! diagnostics, persistence, and inspection.
//!
//! The public parser bounds produced trees by
//! [`crate::parser::MAX_AST_DEPTH`] and [`crate::parser::MAX_AST_NODES`].
//! Programmatically constructed trees bypass that trusted boundary and should
//! be validated to equivalent limits before use by recursive consumers.

use crate::{Real, Span};
use std::str::FromStr;

/// One node in a scalar expression syntax tree.
#[derive(Debug, Clone, PartialEq)]
pub enum AstNode {
    /// A leaf value, parameter reference, or application variable.
    Atom(Atom),
    /// An operation with left and right operands.
    BinOp {
        /// Operator applied to the operands.
        kind: BinOpKind,
        /// Left operand.
        left: Box<AstNode>,
        /// Right operand.
        right: Box<AstNode>,
    },
    /// An operation with one operand.
    UnaryOp {
        /// Operator applied to the operand.
        kind: UnaryOpKind,
        /// Operand of the operation.
        node: Box<AstNode>,
    },
    /// A call to a built-in mathematical function.
    Function {
        /// Function being called.
        kind: MathFunction,
        /// Function arguments in source order.
        arguments: Vec<AstNode>,
    },
}

impl AstNode {
    /// Renders the tree with explicit parentheses around every operator operand.
    pub fn normalized_text_parenthesized(&self) -> String {
        match self {
            AstNode::Atom(atom) => atom.text(),
            AstNode::BinOp { kind, left, right } => {
                format!(
                    "({}) {} ({})",
                    left.normalized_text_parenthesized(),
                    kind.as_str(),
                    right.normalized_text_parenthesized()
                )
            }
            AstNode::UnaryOp { kind, node } => match kind {
                UnaryOpKind::Neg => format!("-({})", node.normalized_text_parenthesized()),
                UnaryOpKind::Inv => format!("({})^-1", node.normalized_text_parenthesized()),
            },
            AstNode::Function { kind, arguments } => format!(
                "{}({})",
                kind.as_str(),
                arguments
                    .iter()
                    .map(AstNode::normalized_text_parenthesized)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// Renders parseable normalized text with only the required parentheses.
    ///
    /// Operator grouping, including right-associative exponentiation and
    /// prefix signs, is preserved.
    pub fn normalized_text(&self) -> String {
        self.text_with_context(RenderContext::TopLevel)
    }

    fn precedence(&self) -> u8 {
        match self {
            // Negative constants are printed with a leading `-`, so they have
            // the same syntactic precedence as a prefix negation rather than
            // that of an ordinary atom.
            AstNode::Atom(Atom::Const(value)) if value.is_sign_negative() => 30,
            AstNode::Atom(_) => 100,
            AstNode::Function { .. } => 100,
            AstNode::UnaryOp {
                kind: UnaryOpKind::Neg,
                ..
            } => 30,
            AstNode::UnaryOp {
                kind: UnaryOpKind::Inv,
                ..
            } => BinOpKind::Pow.precedence(),
            AstNode::BinOp { kind, .. } => kind.precedence(),
        }
    }

    fn text_with_context(&self, context: RenderContext) -> String {
        let text = match self {
            AstNode::Atom(atom) => atom.text(),

            AstNode::BinOp { kind, left, right } => {
                format!(
                    "{} {} {}",
                    left.text_with_context(RenderContext::BinaryOperand {
                        parent: *kind,
                        side: OperandSide::Left,
                    }),
                    kind.as_str(),
                    right.text_with_context(RenderContext::BinaryOperand {
                        parent: *kind,
                        side: OperandSide::Right,
                    }),
                )
            }

            AstNode::UnaryOp { kind, node } => match kind {
                UnaryOpKind::Neg => {
                    format!("-{}", node.text_with_context(RenderContext::PrefixOperand))
                }

                UnaryOpKind::Inv => format!(
                    "{}^-1",
                    node.text_with_context(RenderContext::BinaryOperand {
                        parent: BinOpKind::Pow,
                        side: OperandSide::Left,
                    })
                ),
            },

            AstNode::Function { kind, arguments } => format!(
                "{}({})",
                kind.as_str(),
                arguments
                    .iter()
                    .map(|argument| argument.text_with_context(RenderContext::TopLevel))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };

        if self.needs_parentheses(context) {
            format!("({text})")
        } else {
            text
        }
    }

    fn needs_parentheses(&self, context: RenderContext) -> bool {
        match context {
            RenderContext::TopLevel => false,
            RenderContext::PrefixOperand => self.precedence() < 30,
            RenderContext::BinaryOperand { parent, side } => {
                // The grammar deliberately permits signed exponents without
                // parentheses, as in `x ^ -2`.
                if parent == BinOpKind::Pow && side == OperandSide::Right && self.has_leading_sign()
                {
                    return false;
                }

                let precedence = self.precedence();
                let parent_precedence = parent.precedence();

                if precedence != parent_precedence {
                    return precedence < parent_precedence;
                }

                // Addition, subtraction, multiplication, and division are
                // left-associative. Exponentiation is right-associative. At
                // equal precedence, parenthesize the child on the opposite
                // side so printing and reparsing preserve the AST grouping.
                match parent {
                    BinOpKind::Pow => side == OperandSide::Left,
                    _ => side == OperandSide::Right,
                }
            }
        }
    }

    fn has_leading_sign(&self) -> bool {
        match self {
            AstNode::UnaryOp {
                kind: UnaryOpKind::Neg,
                ..
            } => true,
            AstNode::Atom(Atom::Const(value)) => value.is_sign_negative(),
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
enum RenderContext {
    TopLevel,
    PrefixOperand,
    BinaryOperand {
        parent: BinOpKind,
        side: OperandSide,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum OperandSide {
    Left,
    Right,
}

/// A leaf value in an [`AstNode`].
#[derive(Debug, Clone, PartialEq)]
pub enum Atom {
    /// A numeric literal or folded constant value.
    Const(Real),
    /// A named constant supplied by the expression language.
    BuiltinConst(BuiltinConst),
    /// An unresolved parameter name and its location in the source.
    Param {
        /// Parameter name as written by the user.
        name: String,
        /// Half-open byte range of the name in the parsed source.
        span: Span,
    },
    /// An application variable such as `$t` or `$x`.
    Var(VarKind),
}

impl Atom {
    /// Renders this atom using expression-language syntax.
    pub fn text(&self) -> String {
        match self {
            Atom::Const(l) => format!("{l}"),
            Atom::BuiltinConst(constant) => constant.as_str().into(),
            Atom::Param { name, .. } => name.clone(),
            Atom::Var(v) => format!("${}", v.as_str()),
        }
    }
}

/// A named mathematical or electromagnetic constant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinConst {
    /// Circle constant π (`PI`).
    Pi,
    /// Full-turn circle constant τ (`TAU`).
    Tau,
    /// Euler's number (`E`).
    E,
    /// Speed of light in vacuum (`C_0`), in meters per second.
    SpeedOfLight,
    /// Vacuum electric permittivity (`EPSILON_0`), in farads per meter.
    VacuumPermittivity,
    /// Vacuum magnetic permeability (`MU_0`), in newtons per ampere squared.
    VacuumPermeability,
    /// Characteristic impedance of vacuum (`Z_0`), in ohms.
    VacuumImpedance,
}

impl BuiltinConst {
    /// Returns the case-sensitive expression-language name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pi => "PI",
            Self::Tau => "TAU",
            Self::E => "E",
            Self::SpeedOfLight => "C_0",
            Self::VacuumPermittivity => "EPSILON_0",
            Self::VacuumPermeability => "MU_0",
            Self::VacuumImpedance => "Z_0",
        }
    }

    /// Returns the constant's finite numeric value.
    pub fn value(self) -> Real {
        match self {
            Self::Pi => std::f64::consts::PI,
            Self::Tau => std::f64::consts::TAU,
            Self::E => std::f64::consts::E,
            Self::SpeedOfLight => 299_792_458.0,
            Self::VacuumPermittivity => 8.854_187_818_8e-12,
            Self::VacuumPermeability => 1.256_637_061_27e-6,
            Self::VacuumImpedance => 376.730_313_412,
        }
    }
}

impl FromStr for BuiltinConst {
    type Err = UnknownBuiltinConst;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "PI" => Ok(Self::Pi),
            "TAU" => Ok(Self::Tau),
            "E" => Ok(Self::E),
            "C_0" => Ok(Self::SpeedOfLight),
            "EPSILON_0" => Ok(Self::VacuumPermittivity),
            "MU_0" => Ok(Self::VacuumPermeability),
            "Z_0" => Ok(Self::VacuumImpedance),
            _ => Err(UnknownBuiltinConst),
        }
    }
}

/// Error returned when a name is not a recognized [`BuiltinConst`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownBuiltinConst;

/// Application variable available to expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VarKind {
    /// Simulation time (`$t`).
    T,
    /// X coordinate (`$x`).
    X,
    /// Y coordinate (`$y`).
    Y,
    /// Z coordinate (`$z`).
    Z,
}

impl std::fmt::Display for VarKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl VarKind {
    /// Returns the variable name without its leading `$`.
    pub fn as_str(&self) -> &'static str {
        match self {
            VarKind::T => "t",
            VarKind::X => "x",
            VarKind::Y => "y",
            VarKind::Z => "z",
        }
    }
}

/// Error returned when a name is not a recognized [`VarKind`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnknownVariable;

impl FromStr for VarKind {
    type Err = UnknownVariable;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "t" => Ok(Self::T),
            "x" => Ok(Self::X),
            "y" => Ok(Self::Y),
            "z" => Ok(Self::Z),
            _ => Err(UnknownVariable),
        }
    }
}

/// Binary operator supported by the expression language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOpKind {
    /// Addition (`+`).
    Add,
    /// Subtraction (`-`).
    Sub,
    /// Multiplication (`*`).
    Mul,
    /// Division (`/`).
    Div,
    /// Exponentiation (`^`).
    Pow,
}

impl BinOpKind {
    /// Returns the operator's expression-language symbol.
    pub fn as_str(&self) -> &'static str {
        match self {
            BinOpKind::Add => "+",
            BinOpKind::Sub => "-",
            BinOpKind::Mul => "*",
            BinOpKind::Div => "/",
            BinOpKind::Pow => "^",
        }
    }

    /// Returns the binding precedence used by parsing and normalized rendering.
    ///
    /// A larger value binds more tightly.
    pub fn precedence(&self) -> u8 {
        match self {
            BinOpKind::Add | BinOpKind::Sub => 10,
            BinOpKind::Mul | BinOpKind::Div => 20,
            BinOpKind::Pow => 40,
        }
    }
}

impl std::fmt::Display for BinOpKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Unary operation used by parsed or simplified expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOpKind {
    /// Arithmetic negation.
    Neg,
    /// Multiplicative inverse introduced by simplification.
    Inv,
}

/// Built-in mathematical function callable from an expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathFunction {
    /// Absolute value.
    Abs,
    /// Square root.
    Sqrt,
    /// Cube root.
    Cbrt,
    /// Base-e exponential.
    Exp,
    /// Base-2 exponential.
    Exp2,
    /// Natural logarithm.
    Ln,
    /// Base-2 logarithm.
    Log2,
    /// Base-10 logarithm.
    Log10,
    /// Sine of an angle in radians.
    Sin,
    /// Cosine of an angle in radians.
    Cos,
    /// Tangent of an angle in radians.
    Tan,
    /// Inverse sine, returning radians.
    Asin,
    /// Inverse cosine, returning radians.
    Acos,
    /// Inverse tangent, returning radians.
    Atan,
    /// Hyperbolic sine.
    Sinh,
    /// Hyperbolic cosine.
    Cosh,
    /// Hyperbolic tangent.
    Tanh,
    /// Inverse hyperbolic sine.
    Asinh,
    /// Inverse hyperbolic cosine.
    Acosh,
    /// Inverse hyperbolic tangent.
    Atanh,
    /// Greatest integer less than or equal to the argument.
    Floor,
    /// Smallest integer greater than or equal to the argument.
    Ceil,
    /// Nearest integer, with halfway cases rounded away from zero.
    Round,
    /// Integer part obtained by rounding toward zero.
    Trunc,
    /// Fractional part relative to truncation toward zero.
    Fract,
    /// `-1` or `1` according to the argument's sign, including signed zero.
    Signum,
    /// Four-quadrant inverse tangent of `(y, x)`.
    Atan2,
    /// Hypotenuse computed from two arguments.
    Hypot,
    /// Minimum of two arguments.
    Min,
    /// Maximum of two arguments.
    Max,
    /// First argument raised to the second argument.
    Pow,
    /// Logarithm of the first argument in the base given by the second.
    Log,
}

impl MathFunction {
    /// Returns the case-sensitive expression-language function name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Abs => "abs",
            Self::Sqrt => "sqrt",
            Self::Cbrt => "cbrt",
            Self::Exp => "exp",
            Self::Exp2 => "exp2",
            Self::Ln => "ln",
            Self::Log2 => "log2",
            Self::Log10 => "log10",
            Self::Sin => "sin",
            Self::Cos => "cos",
            Self::Tan => "tan",
            Self::Asin => "asin",
            Self::Acos => "acos",
            Self::Atan => "atan",
            Self::Sinh => "sinh",
            Self::Cosh => "cosh",
            Self::Tanh => "tanh",
            Self::Asinh => "asinh",
            Self::Acosh => "acosh",
            Self::Atanh => "atanh",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
            Self::Round => "round",
            Self::Trunc => "trunc",
            Self::Fract => "fract",
            Self::Signum => "signum",
            Self::Atan2 => "atan2",
            Self::Hypot => "hypot",
            Self::Min => "min",
            Self::Max => "max",
            Self::Pow => "pow",
            Self::Log => "log",
        }
    }

    /// Returns the required number of arguments.
    pub fn argument_count(self) -> usize {
        match self {
            Self::Atan2 | Self::Hypot | Self::Min | Self::Max | Self::Pow | Self::Log => 2,
            _ => 1,
        }
    }

    pub(crate) fn evaluate_unchecked(self, arguments: &[Real]) -> Real {
        debug_assert_eq!(arguments.len(), self.argument_count());

        match self {
            Self::Abs => arguments[0].abs(),
            Self::Sqrt => arguments[0].sqrt(),
            Self::Cbrt => arguments[0].cbrt(),
            Self::Exp => arguments[0].exp(),
            Self::Exp2 => arguments[0].exp2(),
            Self::Ln => arguments[0].ln(),
            Self::Log2 => arguments[0].log2(),
            Self::Log10 => arguments[0].log10(),
            Self::Sin => arguments[0].sin(),
            Self::Cos => arguments[0].cos(),
            Self::Tan => arguments[0].tan(),
            Self::Asin => arguments[0].asin(),
            Self::Acos => arguments[0].acos(),
            Self::Atan => arguments[0].atan(),
            Self::Sinh => arguments[0].sinh(),
            Self::Cosh => arguments[0].cosh(),
            Self::Tanh => arguments[0].tanh(),
            Self::Asinh => arguments[0].asinh(),
            Self::Acosh => arguments[0].acosh(),
            Self::Atanh => arguments[0].atanh(),
            Self::Floor => arguments[0].floor(),
            Self::Ceil => arguments[0].ceil(),
            Self::Round => arguments[0].round(),
            Self::Trunc => arguments[0].trunc(),
            Self::Fract => arguments[0].fract(),
            Self::Signum => arguments[0].signum(),
            Self::Atan2 => arguments[0].atan2(arguments[1]),
            Self::Hypot => arguments[0].hypot(arguments[1]),
            Self::Min => arguments[0].min(arguments[1]),
            Self::Max => arguments[0].max(arguments[1]),
            Self::Pow => arguments[0].powf(arguments[1]),
            Self::Log => arguments[0].log(arguments[1]),
        }
    }
}

impl std::fmt::Display for MathFunction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MathFunction {
    type Err = UnknownFunction;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "abs" => Ok(Self::Abs),
            "sqrt" => Ok(Self::Sqrt),
            "cbrt" => Ok(Self::Cbrt),
            "exp" => Ok(Self::Exp),
            "exp2" => Ok(Self::Exp2),
            "ln" => Ok(Self::Ln),
            "log2" => Ok(Self::Log2),
            "log10" => Ok(Self::Log10),
            "sin" => Ok(Self::Sin),
            "cos" => Ok(Self::Cos),
            "tan" => Ok(Self::Tan),
            "asin" => Ok(Self::Asin),
            "acos" => Ok(Self::Acos),
            "atan" => Ok(Self::Atan),
            "sinh" => Ok(Self::Sinh),
            "cosh" => Ok(Self::Cosh),
            "tanh" => Ok(Self::Tanh),
            "asinh" => Ok(Self::Asinh),
            "acosh" => Ok(Self::Acosh),
            "atanh" => Ok(Self::Atanh),
            "floor" => Ok(Self::Floor),
            "ceil" => Ok(Self::Ceil),
            "round" => Ok(Self::Round),
            "trunc" => Ok(Self::Trunc),
            "fract" => Ok(Self::Fract),
            "signum" => Ok(Self::Signum),
            "atan2" => Ok(Self::Atan2),
            "hypot" => Ok(Self::Hypot),
            "min" => Ok(Self::Min),
            "max" => Ok(Self::Max),
            "pow" => Ok(Self::Pow),
            "log" => Ok(Self::Log),
            _ => Err(UnknownFunction),
        }
    }
}

/// Error returned when a name is not a recognized [`MathFunction`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownFunction;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_expression;

    fn assert_normalized_round_trip(source: &str, expected: &str) {
        let parsed = parse_expression(source).unwrap();
        let normalized = parsed.normalized_text();
        assert_eq!(normalized, expected);

        let reparsed = parse_expression(&normalized).unwrap();
        assert_eq!(reparsed, parsed, "normalized source: {normalized}");
    }

    #[test]
    fn normalized_text_preserves_power_associativity() {
        assert_normalized_round_trip("(2 ^ 3) ^ 4", "(2 ^ 3) ^ 4");
        assert_normalized_round_trip("2 ^ (3 ^ 4)", "2 ^ 3 ^ 4");
    }

    #[test]
    fn normalized_text_preserves_prefix_sign_grouping_around_powers() {
        assert_normalized_round_trip("(-2) ^ 2", "(-2) ^ 2");
        assert_normalized_round_trip("-2 ^ 2", "-2 ^ 2");
        assert_normalized_round_trip("2 ^ -2", "2 ^ -2");
        assert_normalized_round_trip("-($x + $y)", "-($x + $y)");
    }

    #[test]
    fn normalized_text_parenthesizes_negative_constant_power_bases() {
        let node = AstNode::BinOp {
            kind: BinOpKind::Pow,
            left: Box::new(AstNode::Atom(Atom::Const(-2.0))),
            right: Box::new(AstNode::Atom(Atom::Const(2.0))),
        };

        assert_eq!(node.normalized_text(), "(-2) ^ 2");
    }

    #[test]
    fn normalized_text_preserves_left_associative_grouping() {
        assert_normalized_round_trip("1 - (2 - 3)", "1 - (2 - 3)");
        assert_normalized_round_trip("1 / (2 * 3)", "1 / (2 * 3)");
    }
}
