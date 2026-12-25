use super::{Coordinate, CoordinateError, Instruction, Program};
use crate::expressions::{
    Real,
    ast::{BinOpKind, VarKind},
    numeric::{NumericalError, checked_lookup, checked_power_finite},
};

pub(super) const FIELD_CHUNK_SIZE: usize = 1024;

#[derive(Debug, Clone)]
pub(super) enum EntryValues {
    Uniform(Real),
    PerCoordinate(Vec<Real>),
}

#[derive(Debug, Clone)]
pub(super) struct Coordinates {
    x: Vec<Real>,
    y: Vec<Real>,
    z: Vec<Real>,
}

impl Coordinates {
    pub(super) fn new<I, C>(coordinates: I) -> Result<Self, CoordinateError>
    where
        I: IntoIterator<Item = C>,
        C: Into<Coordinate>,
    {
        let iterator = coordinates.into_iter();
        let (lower_bound, _) = iterator.size_hint();
        let mut result = Self {
            x: Vec::with_capacity(lower_bound),
            y: Vec::with_capacity(lower_bound),
            z: Vec::with_capacity(lower_bound),
        };

        for (index, coordinate) in iterator.enumerate() {
            let coordinate = coordinate.into();
            for (axis, value) in [
                (VarKind::X, coordinate.x),
                (VarKind::Y, coordinate.y),
                (VarKind::Z, coordinate.z),
            ] {
                if !value.is_finite() {
                    return Err(CoordinateError {
                        coordinate: index,
                        axis,
                    });
                }
            }

            result.x.push(coordinate.x);
            result.y.push(coordinate.y);
            result.z.push(coordinate.z);
        }

        Ok(result)
    }

    pub(super) fn len(&self) -> usize {
        self.x.len()
    }

    pub(super) fn iter(&self) -> impl ExactSizeIterator<Item = Coordinate> + '_ {
        self.x
            .iter()
            .zip(&self.y)
            .zip(&self.z)
            .map(|((&x, &y), &z)| Coordinate { x, y, z })
    }
}

#[derive(Debug)]
pub(super) struct ProgramError {
    pub(super) instruction: usize,
    pub(super) coordinate: Option<usize>,
    pub(super) source: NumericalError,
}

#[inline]
pub(super) fn evaluate_scalar_program(
    program: &Program,
    time: Real,
    entries: &[EntryValues],
    registers: &mut [Real],
) -> Result<Real, ProgramError> {
    macro_rules! register {
        ($register:expr) => {
            registers[usize::from($register.0)]
        };
    }

    for (destination, instruction) in program.instructions().iter().enumerate() {
        let value = match *instruction {
            Instruction::Constant(value) => value,
            Instruction::LoadEntry(id) => match entries[id.0] {
                EntryValues::Uniform(value) => value,
                EntryValues::PerCoordinate(_) => {
                    unreachable!("a scalar program cannot depend on a coordinate field")
                }
            },
            Instruction::LoadTime => time,
            Instruction::LoadX | Instruction::LoadY | Instruction::LoadZ => {
                unreachable!("a scalar program cannot load spatial variables")
            }
            Instruction::Neg(input) => -register!(input),
            Instruction::Inv(input) => {
                let input = register!(input);
                if input == 0.0 {
                    return Err(ProgramError {
                        instruction: destination,
                        coordinate: None,
                        source: NumericalError::DivisionByZero,
                    });
                }
                1.0 / input
            }
            Instruction::Add(left, right) => register!(left) + register!(right),
            Instruction::Sub(left, right) => register!(left) - register!(right),
            Instruction::Mul(left, right) => register!(left) * register!(right),
            Instruction::Div(left, right) => {
                let right = register!(right);
                if right == 0.0 {
                    return Err(ProgramError {
                        instruction: destination,
                        coordinate: None,
                        source: NumericalError::DivisionByZero,
                    });
                }
                register!(left) / right
            }
            Instruction::Pow(left, right) => {
                match checked_power_finite(register!(left), register!(right)) {
                    Ok(value) => value,
                    Err(source) => {
                        return Err(ProgramError {
                            instruction: destination,
                            coordinate: None,
                            source,
                        });
                    }
                }
            }
            Instruction::Square(input) => register!(input) * register!(input),
            Instruction::Abs(input) => register!(input).abs(),
            Instruction::Sqrt(input) => register!(input).sqrt(),
            Instruction::Cbrt(input) => register!(input).cbrt(),
            Instruction::Exp(input) => register!(input).exp(),
            Instruction::Exp2(input) => register!(input).exp2(),
            Instruction::Ln(input) => register!(input).ln(),
            Instruction::Log2(input) => register!(input).log2(),
            Instruction::Log10(input) => register!(input).log10(),
            Instruction::Sin(input) => register!(input).sin(),
            Instruction::Cos(input) => register!(input).cos(),
            Instruction::Tan(input) => register!(input).tan(),
            Instruction::Asin(input) => register!(input).asin(),
            Instruction::Acos(input) => register!(input).acos(),
            Instruction::Atan(input) => register!(input).atan(),
            Instruction::Sinh(input) => register!(input).sinh(),
            Instruction::Cosh(input) => register!(input).cosh(),
            Instruction::Tanh(input) => register!(input).tanh(),
            Instruction::Asinh(input) => register!(input).asinh(),
            Instruction::Acosh(input) => register!(input).acosh(),
            Instruction::Atanh(input) => register!(input).atanh(),
            Instruction::Floor(input) => register!(input).floor(),
            Instruction::Ceil(input) => register!(input).ceil(),
            Instruction::Round(input) => register!(input).round(),
            Instruction::Trunc(input) => register!(input).trunc(),
            Instruction::Fract(input) => register!(input).fract(),
            Instruction::Signum(input) => register!(input).signum(),
            Instruction::Atan2(left, right) => register!(left).atan2(register!(right)),
            Instruction::Hypot(left, right) => register!(left).hypot(register!(right)),
            Instruction::Min(left, right) => register!(left).min(register!(right)),
            Instruction::Max(left, right) => register!(left).max(register!(right)),
            Instruction::Log(value, base) => register!(value).log(register!(base)),
            Instruction::Line(line, inputs, count) => {
                let mut values = [0.0; 5];
                for (value, input) in values.iter_mut().zip(&inputs[..usize::from(count)]) {
                    *value = register!(input);
                }
                line.evaluate(&values[..usize::from(count)])
            }
            Instruction::Lookup(index, input) => {
                let table = &program.lookups()[usize::from(index)];
                match checked_lookup(table.kind, register!(input), &table.keys, &table.values) {
                    Ok(value) => value,
                    Err(source) => {
                        return Err(ProgramError {
                            instruction: destination,
                            coordinate: None,
                            source,
                        });
                    }
                }
            }
        };

        if !value.is_finite() {
            return Err(ProgramError {
                instruction: destination,
                coordinate: None,
                source: instruction.numerical_error(),
            });
        }
        registers[destination] = value;
    }

    Ok(registers[usize::from(program.result().0)])
}

#[inline]
pub(super) fn evaluate_field_program(
    program: &Program,
    time: Real,
    coordinates: &Coordinates,
    entries: &[EntryValues],
    registers: &mut [Real],
    output: &mut [Real],
) -> Result<(), ProgramError> {
    debug_assert_eq!(coordinates.len(), output.len());

    for start in (0..coordinates.len()).step_by(FIELD_CHUNK_SIZE) {
        let end = (start + FIELD_CHUNK_SIZE).min(coordinates.len());
        let chunk_len = end - start;

        for (instruction_index, instruction) in program.instructions().iter().enumerate() {
            let destination = instruction_index * chunk_len;

            macro_rules! unary {
                ($input:expr, $argument:ident => $result:expr) => {{
                    let input = usize::from($input.0) * chunk_len;
                    for offset in 0..chunk_len {
                        let $argument = registers[input + offset];
                        let value: Real = $result;
                        if !value.is_finite() {
                            return Err(ProgramError {
                                instruction: instruction_index,
                                coordinate: Some(start + offset),
                                source: instruction.numerical_error(),
                            });
                        }
                        registers[destination + offset] = value;
                    }
                }};
            }

            macro_rules! binary {
                ($left:expr, $right:expr, $left_value:ident, $right_value:ident => $result:expr) => {{
                    let left = usize::from($left.0) * chunk_len;
                    let right = usize::from($right.0) * chunk_len;
                    for offset in 0..chunk_len {
                        let $left_value = registers[left + offset];
                        let $right_value = registers[right + offset];
                        let value: Real = $result;
                        if !value.is_finite() {
                            return Err(ProgramError {
                                instruction: instruction_index,
                                coordinate: Some(start + offset),
                                source: instruction.numerical_error(),
                            });
                        }
                        registers[destination + offset] = value;
                    }
                }};
            }

            match *instruction {
                Instruction::Constant(value) => {
                    registers[destination..destination + chunk_len].fill(value);
                }
                Instruction::LoadEntry(id) => match &entries[id.0] {
                    EntryValues::Uniform(value) => {
                        registers[destination..destination + chunk_len].fill(*value);
                    }
                    EntryValues::PerCoordinate(values) => {
                        registers[destination..destination + chunk_len]
                            .copy_from_slice(&values[start..end]);
                    }
                },
                Instruction::LoadTime => {
                    registers[destination..destination + chunk_len].fill(time);
                }
                Instruction::LoadX => {
                    registers[destination..destination + chunk_len]
                        .copy_from_slice(&coordinates.x[start..end]);
                }
                Instruction::LoadY => {
                    registers[destination..destination + chunk_len]
                        .copy_from_slice(&coordinates.y[start..end]);
                }
                Instruction::LoadZ => {
                    registers[destination..destination + chunk_len]
                        .copy_from_slice(&coordinates.z[start..end]);
                }
                Instruction::Neg(input) => unary!(input, value => -value),
                Instruction::Inv(input) => {
                    let input = usize::from(input.0) * chunk_len;
                    for offset in 0..chunk_len {
                        let value = registers[input + offset];
                        if value == 0.0 {
                            return Err(ProgramError {
                                instruction: instruction_index,
                                coordinate: Some(start + offset),
                                source: NumericalError::DivisionByZero,
                            });
                        }
                        let value = 1.0 / value;
                        if !value.is_finite() {
                            return Err(ProgramError {
                                instruction: instruction_index,
                                coordinate: Some(start + offset),
                                source: NumericalError::Inverse,
                            });
                        }
                        registers[destination + offset] = value;
                    }
                }
                Instruction::Add(left, right) => {
                    binary!(left, right, left, right => left + right)
                }
                Instruction::Sub(left, right) => {
                    binary!(left, right, left, right => left - right)
                }
                Instruction::Mul(left, right) => {
                    binary!(left, right, left, right => left * right)
                }
                Instruction::Div(left, right) => {
                    let left = usize::from(left.0) * chunk_len;
                    let right = usize::from(right.0) * chunk_len;
                    for offset in 0..chunk_len {
                        let divisor = registers[right + offset];
                        if divisor == 0.0 {
                            return Err(ProgramError {
                                instruction: instruction_index,
                                coordinate: Some(start + offset),
                                source: NumericalError::DivisionByZero,
                            });
                        }
                        let value = registers[left + offset] / divisor;
                        if !value.is_finite() {
                            return Err(ProgramError {
                                instruction: instruction_index,
                                coordinate: Some(start + offset),
                                source: NumericalError::Operator(BinOpKind::Div),
                            });
                        }
                        registers[destination + offset] = value;
                    }
                }
                Instruction::Pow(left, right) => {
                    let left = usize::from(left.0) * chunk_len;
                    let right = usize::from(right.0) * chunk_len;
                    for offset in 0..chunk_len {
                        match checked_power_finite(
                            registers[left + offset],
                            registers[right + offset],
                        ) {
                            Ok(value) => registers[destination + offset] = value,
                            Err(source) => {
                                return Err(ProgramError {
                                    instruction: instruction_index,
                                    coordinate: Some(start + offset),
                                    source,
                                });
                            }
                        }
                    }
                }
                Instruction::Square(input) => unary!(input, value => value * value),
                Instruction::Abs(input) => unary!(input, value => value.abs()),
                Instruction::Sqrt(input) => unary!(input, value => value.sqrt()),
                Instruction::Cbrt(input) => unary!(input, value => value.cbrt()),
                Instruction::Exp(input) => unary!(input, value => value.exp()),
                Instruction::Exp2(input) => unary!(input, value => value.exp2()),
                Instruction::Ln(input) => unary!(input, value => value.ln()),
                Instruction::Log2(input) => unary!(input, value => value.log2()),
                Instruction::Log10(input) => unary!(input, value => value.log10()),
                Instruction::Sin(input) => unary!(input, value => value.sin()),
                Instruction::Cos(input) => unary!(input, value => value.cos()),
                Instruction::Tan(input) => unary!(input, value => value.tan()),
                Instruction::Asin(input) => unary!(input, value => value.asin()),
                Instruction::Acos(input) => unary!(input, value => value.acos()),
                Instruction::Atan(input) => unary!(input, value => value.atan()),
                Instruction::Sinh(input) => unary!(input, value => value.sinh()),
                Instruction::Cosh(input) => unary!(input, value => value.cosh()),
                Instruction::Tanh(input) => unary!(input, value => value.tanh()),
                Instruction::Asinh(input) => unary!(input, value => value.asinh()),
                Instruction::Acosh(input) => unary!(input, value => value.acosh()),
                Instruction::Atanh(input) => unary!(input, value => value.atanh()),
                Instruction::Floor(input) => unary!(input, value => value.floor()),
                Instruction::Ceil(input) => unary!(input, value => value.ceil()),
                Instruction::Round(input) => unary!(input, value => value.round()),
                Instruction::Trunc(input) => unary!(input, value => value.trunc()),
                Instruction::Fract(input) => unary!(input, value => value.fract()),
                Instruction::Signum(input) => unary!(input, value => value.signum()),
                Instruction::Atan2(left, right) => {
                    binary!(left, right, left, right => left.atan2(right))
                }
                Instruction::Hypot(left, right) => {
                    binary!(left, right, left, right => left.hypot(right))
                }
                Instruction::Min(left, right) => {
                    binary!(left, right, left, right => left.min(right))
                }
                Instruction::Max(left, right) => {
                    binary!(left, right, left, right => left.max(right))
                }
                Instruction::Log(value, base) => {
                    binary!(value, base, value, base => value.log(base))
                }
                Instruction::Line(line, inputs, count) => {
                    let count = usize::from(count);
                    for offset in 0..chunk_len {
                        let mut values = [0.0; 5];
                        for (value, input) in values.iter_mut().zip(&inputs[..count]) {
                            *value = registers[usize::from(input.0) * chunk_len + offset];
                        }
                        let value = line.evaluate(&values[..count]);
                        if !value.is_finite() {
                            return Err(ProgramError {
                                instruction: instruction_index,
                                coordinate: Some(start + offset),
                                source: instruction.numerical_error(),
                            });
                        }
                        registers[destination + offset] = value;
                    }
                }
                Instruction::Lookup(index, input) => {
                    let table = &program.lookups()[usize::from(index)];
                    let input = usize::from(input.0) * chunk_len;
                    for offset in 0..chunk_len {
                        match checked_lookup(
                            table.kind,
                            registers[input + offset],
                            &table.keys,
                            &table.values,
                        ) {
                            Ok(value) => registers[destination + offset] = value,
                            Err(source) => {
                                return Err(ProgramError {
                                    instruction: instruction_index,
                                    coordinate: Some(start + offset),
                                    source,
                                });
                            }
                        }
                    }
                }
            }
        }

        let result = usize::from(program.result().0) * chunk_len;
        output[start..end].copy_from_slice(&registers[result..result + chunk_len]);
    }

    Ok(())
}
