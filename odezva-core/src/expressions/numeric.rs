use super::{
    Real,
    ast::{BinOpKind, LookupKind, MathFunction, UnaryOpKind},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NumericalError {
    #[error("division by zero")]
    DivisionByZero,

    #[error("operator `{0}` produced a non-finite result")]
    Operator(BinOpKind),

    #[error("inverse produced a non-finite result")]
    Inverse,

    #[error("function `{0}` produced a non-finite result")]
    Function(MathFunction),

    #[error("function `{function}` expects {expected} arguments, received {actual}")]
    FunctionArgumentCount {
        function: MathFunction,
        expected: usize,
        actual: usize,
    },

    #[error("numeric value is non-finite")]
    NonFiniteValue,

    #[error("the value is outside the key column's range")]
    OutsideTable,

    #[error("the key column is not strictly rising or falling")]
    KeyNotMonotone,
}

/// Whether `keys` can be looked up along: two or more, strictly rising or
/// strictly falling.
pub fn check_key_column(keys: &[Real]) -> Result<(), NumericalError> {
    let rising = keys.len() >= 2 && keys[1] > keys[0];
    let monotone = keys.len() >= 2
        && keys.windows(2).all(|pair| {
            if rising {
                pair[1] > pair[0]
            } else {
                pair[1] < pair[0]
            }
        });
    monotone.then_some(()).ok_or(NumericalError::KeyNotMonotone)
}

/// `values` at `x` along `keys`, which [`check_key_column`] passed: by
/// straight lines between rows, or by a Catmull–Rom cubic through them,
/// whose slope at a row is the difference across its neighbors (one-sided
/// at the ends). Outside the keys' range is an error.
pub fn checked_lookup(
    kind: LookupKind,
    x: Real,
    keys: &[Real],
    values: &[Real],
) -> Result<Real, NumericalError> {
    checked_value(x)?;
    let n = keys.len();
    debug_assert!(n >= 2 && values.len() == n);
    let rising = keys[n - 1] > keys[0];
    let (low, high) = if rising {
        (keys[0], keys[n - 1])
    } else {
        (keys[n - 1], keys[0])
    };
    if !(low..=high).contains(&x) {
        return Err(NumericalError::OutsideTable);
    }
    let after = if rising {
        keys.partition_point(|&key| key <= x)
    } else {
        keys.partition_point(|&key| key >= x)
    };
    let i = after.saturating_sub(1).min(n - 2);
    let h = keys[i + 1] - keys[i];
    let t = (x - keys[i]) / h;
    let value = match kind {
        LookupKind::Interp => values[i] + (values[i + 1] - values[i]) * t,
        LookupKind::Spline => {
            let slope = |j: usize| {
                let (a, b) = (j.saturating_sub(1), (j + 1).min(n - 1));
                (values[b] - values[a]) / (keys[b] - keys[a])
            };
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * values[i]
                + (t3 - 2.0 * t2 + t) * h * slope(i)
                + (-2.0 * t3 + 3.0 * t2) * values[i + 1]
                + (t3 - t2) * h * slope(i + 1)
        }
    };
    checked_value(value)
}

pub fn checked_value(value: Real) -> Result<Real, NumericalError> {
    value
        .is_finite()
        .then_some(value)
        .ok_or(NumericalError::NonFiniteValue)
}

pub fn checked_unary(kind: UnaryOpKind, value: Real) -> Result<Real, NumericalError> {
    checked_value(value)?;

    match kind {
        UnaryOpKind::Neg => Ok(-value),
        UnaryOpKind::Inv if value == 0.0 => Err(NumericalError::DivisionByZero),
        UnaryOpKind::Inv => checked_result(1.0 / value, NumericalError::Inverse),
    }
}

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

pub fn checked_function(
    function: MathFunction,
    arguments: &[Real],
) -> Result<Real, NumericalError> {
    if !function.takes(arguments.len()) {
        let (fewest, most) = function.argument_counts();
        return Err(NumericalError::FunctionArgumentCount {
            function,
            expected: if arguments.len() < fewest {
                fewest
            } else {
                most
            },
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
