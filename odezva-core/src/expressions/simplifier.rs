use super::{
    Real,
    ast::{AstNode, Atom, BinOpKind, Lookup, MathFunction, UnaryOpKind},
    numeric::{
        NumericalError, check_key_column, checked_binary, checked_function, checked_lookup,
        checked_unary, checked_value,
    },
};

pub fn simplify(node: AstNode) -> Result<AstNode, NumericalError> {
    match node {
        AstNode::Atom(Atom::Const(value)) => Ok(AstNode::Atom(Atom::Const(checked_value(value)?))),
        AstNode::Atom(Atom::BuiltinConst(builtin)) => Ok(constant(checked_value(builtin.value())?)),
        AstNode::Atom(_) => Ok(node),
        AstNode::UnaryOp { kind, node } => {
            let node = simplify(*node)?;

            if let Some(value) = constant_value(&node) {
                Ok(constant(checked_unary(kind, value)?))
            } else {
                Ok(AstNode::UnaryOp {
                    kind,
                    node: Box::new(node),
                })
            }
        }
        AstNode::BinOp { kind, left, right } => {
            let left = simplify(*left)?;
            let right = simplify(*right)?;

            if let (Some(left_value), Some(right_value)) =
                (constant_value(&left), constant_value(&right))
            {
                return Ok(constant(checked_binary(kind, left_value, right_value)?));
            }

            if kind == BinOpKind::Pow && is_constant(&right, -1.0) {
                return Ok(AstNode::UnaryOp {
                    kind: UnaryOpKind::Inv,
                    node: Box::new(left),
                });
            }

            match kind {
                BinOpKind::Sub if is_positive_zero(&right) => Ok(left),
                BinOpKind::Mul if is_constant(&right, 1.0) => Ok(left),
                BinOpKind::Mul if is_constant(&left, 1.0) => Ok(right),
                BinOpKind::Div if is_constant(&right, 1.0) => Ok(left),
                BinOpKind::Pow if is_constant(&right, 1.0) => Ok(left),
                _ => Ok(AstNode::BinOp {
                    kind,
                    left: Box::new(left),
                    right: Box::new(right),
                }),
            }
        }
        AstNode::Function { kind, arguments } => {
            let mut arguments = arguments
                .into_iter()
                .map(simplify)
                .collect::<Result<Vec<_>, _>>()?;
            let constant_arguments: Option<Vec<_>> = arguments.iter().map(constant_value).collect();

            if let Some(values) = constant_arguments {
                return Ok(constant(checked_function(kind, &values)?));
            }

            if kind == MathFunction::Pow && arguments.len() == 2 && is_constant(&arguments[1], -1.0)
            {
                return Ok(AstNode::UnaryOp {
                    kind: UnaryOpKind::Inv,
                    node: Box::new(arguments.remove(0)),
                });
            }

            Ok(AstNode::Function { kind, arguments })
        }
        AstNode::Lookup(lookup) => {
            let Lookup {
                kind,
                argument,
                key,
                value,
            } = *lookup;
            let argument = simplify(argument)?;
            if let (Some(x), Some(keys), Some(values)) =
                (constant_value(&argument), &key.data, &value.data)
            {
                check_key_column(keys)?;
                return Ok(constant(checked_lookup(kind, x, keys, values)?));
            }
            Ok(AstNode::Lookup(Box::new(Lookup {
                kind,
                argument,
                key,
                value,
            })))
        }
    }
}

fn constant(value: Real) -> AstNode {
    AstNode::Atom(Atom::Const(value))
}

fn constant_value(node: &AstNode) -> Option<Real> {
    match node {
        AstNode::Atom(Atom::Const(value)) => Some(*value),
        _ => None,
    }
}

fn is_constant(node: &AstNode, expected: Real) -> bool {
    constant_value(node).is_some_and(|value| value.to_bits() == expected.to_bits())
}

fn is_positive_zero(node: &AstNode) -> bool {
    is_constant(node, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expressions::parser::parse_expression;

    fn parse_source(source: &str) -> AstNode {
        parse_expression(source).unwrap()
    }

    #[test]
    fn parser_preserves_power_and_simplifier_recognizes_inverse() {
        let parsed = parse_source("x ^ -1");
        assert!(matches!(
            &parsed,
            AstNode::BinOp {
                kind: BinOpKind::Pow,
                ..
            }
        ));

        let simplified = simplify(parsed).unwrap();
        assert!(matches!(
            simplified,
            AstNode::UnaryOp {
                kind: UnaryOpKind::Inv,
                ..
            }
        ));
    }

    #[test]
    fn recognizes_inverse_written_as_pow_function() {
        let simplified = simplify(parse_source("pow(x, -1)")).unwrap();

        assert_eq!(simplified.normalized_text(), "x^-1");
    }

    #[test]
    fn parenthesizes_an_inverse_used_as_a_power_base() {
        let simplified = simplify(parse_source("(x ^ -1) ^ 2")).unwrap();

        assert_eq!(simplified.normalized_text(), "(x^-1) ^ 2");
    }

    #[test]
    fn folds_builtin_constants_arithmetic_and_functions() {
        let simplified = simplify(parse_source("sin(PI / 2) + 2 * 3")).unwrap();

        assert_eq!(simplified, constant(7.0));
    }

    #[test]
    fn applies_safe_symbolic_identities() {
        let simplified = simplify(parse_source("x - 0 + y * 1 + 1 * z + $t / 1")).unwrap();
        assert_eq!(simplified.normalized_text(), "x + y + z + $t");

        let simplified = simplify(parse_source("x ^ 1")).unwrap();
        assert_eq!(simplified.normalized_text(), "x");
    }

    #[test]
    fn preserves_addition_by_zero_because_of_signed_zero() {
        let simplified = simplify(parse_source("x + 0")).unwrap();

        assert_eq!(simplified.normalized_text(), "x + 0");
    }

    #[test]
    fn reports_invalid_constant_subexpressions() {
        assert_eq!(
            simplify(parse_source("sqrt(-1)")),
            Err(NumericalError::Function(MathFunction::Sqrt))
        );
        assert_eq!(
            simplify(parse_source("1e308 * 1e308")),
            Err(NumericalError::Operator(BinOpKind::Mul))
        );
    }
}
