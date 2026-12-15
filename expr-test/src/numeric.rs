//! Checked finite-number operations shared by every evaluation path.

use crate::{
    Real,
    ast::{BinOpKind, MathFunction, UnaryOpKind},
};

/// Failure of the expression language's finite-number contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NumericalError {
    /// Division or inversion used a positive or negative zero divisor.
    #[error("division by zero")]
    DivisionByZero,

    /// A binary operator produced a non-finite result.
    ///
    /// Power uses this variant for both `^` and `pow()` when its canonical
    /// square, or its general case, produces a non-finite result.
    #[error("operator `{0}` produced a non-finite result")]
    Operator(BinOpKind),

    /// An inverse, including power with exponent `-1`, produced a non-finite result.
    #[error("inverse produced a non-finite result")]
    Inverse,

    /// A mathematical function other than `pow()` produced a non-finite result.
    #[error("function `{0}` produced a non-finite result")]
    Function(MathFunction),

    /// A function was called with the wrong number of arguments.
    #[error("function `{function}` expects {expected} arguments, received {actual}")]
    FunctionArgumentCount {
        /// Function being evaluated.
        function: MathFunction,
        /// Number of arguments required by the function.
        expected: usize,
        /// Number of supplied arguments.
        actual: usize,
    },

    /// A supplied or intermediate value was not finite.
    #[error("numeric value is non-finite")]
    NonFiniteValue,
}

/// Accepts a finite value and rejects NaN or either infinity.
///
/// # Errors
///
/// Returns [`NumericalError::NonFiniteValue`] if `value` is not finite.
pub fn checked_value(value: Real) -> Result<Real, NumericalError> {
    value
        .is_finite()
        .then_some(value)
        .ok_or(NumericalError::NonFiniteValue)
}

/// Applies a unary AST operation using finite-number semantics.
///
/// # Errors
///
/// Returns [`NumericalError::NonFiniteValue`] for a non-finite input and
/// [`NumericalError::DivisionByZero`] when inverting either signed zero. A
/// finite, nonzero input whose reciprocal overflows returns
/// [`NumericalError::Inverse`].
pub fn checked_unary(kind: UnaryOpKind, value: Real) -> Result<Real, NumericalError> {
    checked_value(value)?;

    match kind {
        UnaryOpKind::Neg => Ok(-value),
        UnaryOpKind::Inv if value == 0.0 => Err(NumericalError::DivisionByZero),
        UnaryOpKind::Inv => checked_result(1.0 / value, NumericalError::Inverse),
    }
}

/// Applies a binary AST operation using finite-number semantics.
///
/// # Errors
///
/// Rejects non-finite inputs, division by either signed zero, and non-finite
/// results. Power with exact exponent `2` or `-1` follows the language's
/// canonical square or inverse semantics.
pub fn checked_binary(kind: BinOpKind, left: Real, right: Real) -> Result<Real, NumericalError> {
    checked_value(left)?;
    checked_value(right)?;

    if kind == BinOpKind::Pow {
        return checked_power_finite(left, right);
    }

    if kind == BinOpKind::Div && right == 0.0 {
        return Err(NumericalError::DivisionByZero);
    }

    let result = match kind {
        BinOpKind::Add => left + right,
        BinOpKind::Sub => left - right,
        BinOpKind::Mul => left * right,
        BinOpKind::Div => left / right,
        BinOpKind::Pow => unreachable!("power returned above"),
    };

    checked_result(result, NumericalError::Operator(kind))
}

/// Evaluates a mathematical function using finite-number semantics.
///
/// # Errors
///
/// Rejects an incorrect argument count, any non-finite argument, or a
/// non-finite function result. `pow()` shares canonical power semantics and
/// diagnostics with the `^` operator.
pub fn checked_function(
    function: MathFunction,
    arguments: &[Real],
) -> Result<Real, NumericalError> {
    let expected = function.argument_count();
    if arguments.len() != expected {
        return Err(NumericalError::FunctionArgumentCount {
            function,
            expected,
            actual: arguments.len(),
        });
    }

    for &argument in arguments {
        checked_value(argument)?;
    }

    if function == MathFunction::Pow {
        return checked_power_finite(arguments[0], arguments[1]);
    }

    checked_result(
        function.evaluate_unchecked(arguments),
        NumericalError::Function(function),
    )
}

/// Applies the canonical power operation to finite operands.
///
/// Exact exponents `2` and `-1` use multiplication and reciprocal semantics,
/// respectively. Keeping this dispatch shared makes optimized bytecode and
/// generic power evaluation bit-identical.
#[inline]
pub(crate) fn checked_power_finite(base: Real, exponent: Real) -> Result<Real, NumericalError> {
    debug_assert!(base.is_finite());
    debug_assert!(exponent.is_finite());

    if exponent == -1.0 {
        if base == 0.0 {
            return Err(NumericalError::DivisionByZero);
        }

        return checked_result(1.0 / base, NumericalError::Inverse);
    }

    let value = if exponent == 2.0 {
        base * base
    } else {
        base.powf(exponent)
    };
    checked_result(value, NumericalError::Operator(BinOpKind::Pow))
}

fn checked_result(value: Real, error: NumericalError) -> Result<Real, NumericalError> {
    value.is_finite().then_some(value).ok_or(error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_finite_inputs_and_results() {
        assert_eq!(
            checked_value(Real::NAN),
            Err(NumericalError::NonFiniteValue)
        );
        assert_eq!(
            checked_binary(BinOpKind::Div, 1.0, 0.0),
            Err(NumericalError::DivisionByZero)
        );
        assert_eq!(
            checked_binary(BinOpKind::Mul, 1e308, 1e308),
            Err(NumericalError::Operator(BinOpKind::Mul))
        );
        assert_eq!(
            checked_function(MathFunction::Sqrt, &[-1.0]),
            Err(NumericalError::Function(MathFunction::Sqrt))
        );
    }

    #[test]
    fn validates_function_argument_count() {
        assert_eq!(
            checked_function(MathFunction::Sin, &[1.0, 2.0]),
            Err(NumericalError::FunctionArgumentCount {
                function: MathFunction::Sin,
                expected: 1,
                actual: 2,
            })
        );
    }

    #[test]
    fn canonical_power_uses_square_and_inverse_semantics_for_both_syntaxes() {
        let square_base: Real = 15.427_248_620_541_512;
        let squared = square_base * square_base;
        assert_ne!(squared.to_bits(), square_base.powf(2.0).to_bits());

        assert_eq!(
            checked_binary(BinOpKind::Pow, square_base, 2.0)
                .unwrap()
                .to_bits(),
            squared.to_bits()
        );
        assert_eq!(
            checked_function(MathFunction::Pow, &[square_base, 2.0])
                .unwrap()
                .to_bits(),
            squared.to_bits()
        );

        let inverse_base: Real = 9_736_952_537_270.89;
        let inverse = 1.0 / inverse_base;
        assert_ne!(inverse.to_bits(), inverse_base.powf(-1.0).to_bits());

        assert_eq!(
            checked_binary(BinOpKind::Pow, inverse_base, -1.0)
                .unwrap()
                .to_bits(),
            inverse.to_bits()
        );
        assert_eq!(
            checked_function(MathFunction::Pow, &[inverse_base, -1.0])
                .unwrap()
                .to_bits(),
            inverse.to_bits()
        );
    }

    #[test]
    fn canonical_power_errors_do_not_depend_on_source_syntax() {
        for result in [
            checked_binary(BinOpKind::Pow, 0.0, -1.0),
            checked_function(MathFunction::Pow, &[0.0, -1.0]),
        ] {
            assert_eq!(result, Err(NumericalError::DivisionByZero));
        }

        let smallest_subnormal = Real::from_bits(1);
        for result in [
            checked_binary(BinOpKind::Pow, smallest_subnormal, -1.0),
            checked_function(MathFunction::Pow, &[smallest_subnormal, -1.0]),
        ] {
            assert_eq!(result, Err(NumericalError::Inverse));
        }

        for result in [
            checked_binary(BinOpKind::Pow, Real::MAX, 2.0),
            checked_function(MathFunction::Pow, &[Real::MAX, 2.0]),
        ] {
            assert_eq!(result, Err(NumericalError::Operator(BinOpKind::Pow)));
        }
    }

    #[test]
    fn documents_signed_zero_behavior_used_by_simplification() {
        let negative_zero = -0.0_f64;

        assert_eq!(
            checked_binary(BinOpKind::Sub, negative_zero, 0.0)
                .unwrap()
                .to_bits(),
            negative_zero.to_bits()
        );
        assert_eq!(
            checked_binary(BinOpKind::Mul, negative_zero, 1.0)
                .unwrap()
                .to_bits(),
            negative_zero.to_bits()
        );
        assert_eq!(
            checked_binary(BinOpKind::Div, negative_zero, 1.0)
                .unwrap()
                .to_bits(),
            negative_zero.to_bits()
        );
        assert_eq!(
            checked_binary(BinOpKind::Pow, negative_zero, 1.0)
                .unwrap()
                .to_bits(),
            negative_zero.to_bits()
        );

        assert_ne!(
            checked_binary(BinOpKind::Add, negative_zero, 0.0)
                .unwrap()
                .to_bits(),
            negative_zero.to_bits()
        );
    }
}
