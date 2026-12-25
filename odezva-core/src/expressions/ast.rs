use super::{Real, Span};
use std::{str::FromStr, sync::Arc};

#[derive(Debug, Clone, PartialEq)]
pub enum AstNode {
    Atom(Atom),
    BinOp {
        kind: BinOpKind,
        left: Box<AstNode>,
        right: Box<AstNode>,
    },
    UnaryOp {
        kind: UnaryOpKind,
        node: Box<AstNode>,
    },
    Function {
        kind: MathFunction,
        arguments: Vec<AstNode>,
    },
    Lookup(Box<Lookup>),
}

/// `interp(x, t.key, t.value)` or `spline(x, t.key, t.value)`: `value` at
/// `argument` along `key`, two columns of a table.
#[derive(Debug, Clone, PartialEq)]
pub struct Lookup {
    pub kind: LookupKind,
    pub argument: AstNode,
    pub key: Column,
    pub value: Column,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookupKind {
    /// Straight lines between rows.
    Interp,
    /// A Catmull–Rom cubic through every row.
    Spline,
}

impl LookupKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Interp => "interp",
            Self::Spline => "spline",
        }
    }
}

impl FromStr for LookupKind {
    type Err = UnknownFunction;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "interp" => Ok(Self::Interp),
            "spline" => Ok(Self::Spline),
            _ => Err(UnknownFunction),
        }
    }
}

/// A table's column as written, `table.column`. `data` holds its numbers
/// once the expression is expanded for a runtime.
#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub table: String,
    pub column: String,
    /// The table name's span in the source.
    pub span: Span,
    pub data: Option<Arc<[Real]>>,
}

impl Column {
    pub fn text(&self) -> String {
        format!("{}.{}", self.table, self.column)
    }
}

impl AstNode {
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
            AstNode::Lookup(lookup) => format!(
                "{}({}, {}, {})",
                lookup.kind.as_str(),
                lookup.argument.normalized_text_parenthesized(),
                lookup.key.text(),
                lookup.value.text()
            ),
        }
    }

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
            AstNode::Function { .. } | AstNode::Lookup(_) => 100,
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

            AstNode::Lookup(lookup) => format!(
                "{}({}, {}, {})",
                lookup.kind.as_str(),
                lookup.argument.text_with_context(RenderContext::TopLevel),
                lookup.key.text(),
                lookup.value.text()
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

#[derive(Debug, Clone, PartialEq)]
pub enum Atom {
    Const(Real),
    BuiltinConst(BuiltinConst),
    Param { name: String, span: Span },
    Var(VarKind),
}

impl Atom {
    pub fn text(&self) -> String {
        match self {
            Atom::Const(l) => format!("{l}"),
            Atom::BuiltinConst(constant) => constant.as_str().into(),
            Atom::Param { name, .. } => name.clone(),
            Atom::Var(v) => format!("${}", v.as_str()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinConst {
    Pi,
    Tau,
    E,
    SpeedOfLight,
    VacuumPermittivity,
    VacuumPermeability,
    VacuumImpedance,
}

impl BuiltinConst {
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownBuiltinConst;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VarKind {
    T,
    X,
    Y,
    Z,
    /// The copy's place along an array's first direction.
    I,
    J,
    K,
    /// The copy's number in a mirror, polar or symmetric node.
    N,
    /// The copy's state in a masked array.
    M,
    /// A stretch's parameter, sampled along its range.
    U,
}

impl std::fmt::Display for VarKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl VarKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            VarKind::T => "t",
            VarKind::X => "x",
            VarKind::Y => "y",
            VarKind::Z => "z",
            VarKind::I => "i",
            VarKind::J => "j",
            VarKind::K => "k",
            VarKind::N => "n",
            VarKind::M => "m",
            VarKind::U => "u",
        }
    }
}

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
            "i" => Ok(Self::I),
            "j" => Ok(Self::J),
            "k" => Ok(Self::K),
            "n" => Ok(Self::N),
            "m" => Ok(Self::M),
            "u" => Ok(Self::U),
            _ => Err(UnknownVariable),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOpKind {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
}

impl BinOpKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            BinOpKind::Add => "+",
            BinOpKind::Sub => "-",
            BinOpKind::Mul => "*",
            BinOpKind::Div => "/",
            BinOpKind::Pow => "^",
        }
    }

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOpKind {
    Neg,
    Inv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MathFunction {
    Abs,
    Sqrt,
    Cbrt,
    Exp,
    Exp2,
    Ln,
    Log2,
    Log10,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Asinh,
    Acosh,
    Atanh,
    Floor,
    Ceil,
    Round,
    Trunc,
    Fract,
    Signum,
    Atan2,
    Hypot,
    Min,
    Max,
    Pow,
    Log,
    /// A board transmission line's ([`crate::expressions::lines`]).
    Line(crate::expressions::lines::LineFunction),
}

impl MathFunction {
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
            Self::Line(line) => line.as_str(),
        }
    }

    /// The fewest and the most arguments it takes.
    pub fn argument_counts(self) -> (usize, usize) {
        match self {
            Self::Atan2 | Self::Hypot | Self::Min | Self::Max | Self::Pow | Self::Log => (2, 2),
            Self::Line(line) => line.argument_counts(),
            _ => (1, 1),
        }
    }

    /// Whether it takes `count` arguments.
    pub fn takes(self, count: usize) -> bool {
        let (fewest, most) = self.argument_counts();
        (fewest..=most).contains(&count)
    }

    pub(crate) fn evaluate_unchecked(self, arguments: &[Real]) -> Real {
        debug_assert!(self.takes(arguments.len()));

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
            Self::Line(line) => line.evaluate(arguments),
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
            _ => crate::expressions::lines::LineFunction::from_name(name)
                .map(Self::Line)
                .ok_or(UnknownFunction),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnknownFunction;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expressions::parser::parse_expression;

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
