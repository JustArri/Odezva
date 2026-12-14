use crate::{
    Real,
    ast::{BinOpKind, MathFunction},
    engine::DependencyClass,
    numeric::NumericalError,
};

/// Dense index of an entry in [`super::ExpressionRuntime`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuntimeId(
    /// Zero-based index into [`super::ExpressionRuntime::entries`].
    pub usize,
);

impl std::fmt::Display for RuntimeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Temporary value produced inside one bytecode program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Register(
    /// Zero-based instruction index that produced the value.
    pub u16,
);

/// One topologically ordered value in a compiled Runtime.
#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeEntry {
    /// A value that has no variable dependencies and needs no evaluation.
    Constant(
        /// Folded value.
        Real,
    ),
    /// Register bytecode for a variable-dependent value.
    Program(
        /// Compiled program.
        Program,
    ),
}

impl RuntimeEntry {
    /// Returns which variable group must evaluate this entry.
    pub fn dependency_class(&self) -> DependencyClass {
        match self {
            Self::Constant(_) => DependencyClass::Constant,
            Self::Program(program) => program.dependency_class,
        }
    }
}

/// Compiled register bytecode for one Runtime entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    dependency_class: DependencyClass,
    instructions: Box<[Instruction]>,
    result: Register,
}

impl Program {
    pub(super) fn new(
        dependency_class: DependencyClass,
        instructions: Vec<Instruction>,
        result: Register,
    ) -> Self {
        Self {
            dependency_class,
            instructions: instructions.into_boxed_slice(),
            result,
        }
    }

    /// Returns the program's transitive variable-dependency class.
    pub fn dependency_class(&self) -> DependencyClass {
        self.dependency_class
    }

    /// Returns instructions in evaluation order.
    pub fn instructions(&self) -> &[Instruction] {
        &self.instructions
    }

    /// Returns the register containing the program's final value.
    pub fn result(&self) -> Register {
        self.result
    }
}

/// Register bytecode. The destination register is the instruction's index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Instruction {
    /// Loads an immediate scalar constant.
    Constant(
        /// Immediate value.
        Real,
    ),
    /// Loads the already evaluated value of an earlier Runtime entry.
    LoadEntry(
        /// Earlier entry to read.
        RuntimeId,
    ),
    /// Loads the current time.
    LoadTime,
    /// Loads the current coordinate's x component.
    LoadX,
    /// Loads the current coordinate's y component.
    LoadY,
    /// Loads the current coordinate's z component.
    LoadZ,

    /// Negates the operand register.
    Neg(
        /// Input register.
        Register,
    ),
    /// Computes the reciprocal of the operand register.
    Inv(
        /// Input register.
        Register,
    ),
    /// Adds the left and right operand registers.
    Add(
        /// Left operand.
        Register,
        /// Right operand.
        Register,
    ),
    /// Subtracts the right operand register from the left.
    Sub(
        /// Left operand.
        Register,
        /// Right operand.
        Register,
    ),
    /// Multiplies the left and right operand registers.
    Mul(
        /// Left operand.
        Register,
        /// Right operand.
        Register,
    ),
    /// Divides the left operand register by the right.
    Div(
        /// Dividend register.
        Register,
        /// Divisor register.
        Register,
    ),
    /// Raises the left operand register to the power in the right.
    Pow(
        /// Base register.
        Register,
        /// Exponent register.
        Register,
    ),
    /// Multiplies the operand register by itself.
    Square(
        /// Input register.
        Register,
    ),

    /// Computes the absolute value of the operand register.
    Abs(
        /// Input register.
        Register,
    ),
    /// Computes the square root of the operand register.
    Sqrt(
        /// Input register.
        Register,
    ),
    /// Computes the cube root of the operand register.
    Cbrt(
        /// Input register.
        Register,
    ),
    /// Computes the natural exponential of the operand register.
    Exp(
        /// Input register.
        Register,
    ),
    /// Computes two raised to the operand-register value.
    Exp2(
        /// Input register.
        Register,
    ),
    /// Computes the natural logarithm of the operand register.
    Ln(
        /// Input register.
        Register,
    ),
    /// Computes the base-two logarithm of the operand register.
    Log2(
        /// Input register.
        Register,
    ),
    /// Computes the base-ten logarithm of the operand register.
    Log10(
        /// Input register.
        Register,
    ),
    /// Computes the sine of the operand register.
    Sin(
        /// Input register.
        Register,
    ),
    /// Computes the cosine of the operand register.
    Cos(
        /// Input register.
        Register,
    ),
    /// Computes the tangent of the operand register.
    Tan(
        /// Input register.
        Register,
    ),
    /// Computes the inverse sine of the operand register.
    Asin(
        /// Input register.
        Register,
    ),
    /// Computes the inverse cosine of the operand register.
    Acos(
        /// Input register.
        Register,
    ),
    /// Computes the inverse tangent of the operand register.
    Atan(
        /// Input register.
        Register,
    ),
    /// Computes the hyperbolic sine of the operand register.
    Sinh(
        /// Input register.
        Register,
    ),
    /// Computes the hyperbolic cosine of the operand register.
    Cosh(
        /// Input register.
        Register,
    ),
    /// Computes the hyperbolic tangent of the operand register.
    Tanh(
        /// Input register.
        Register,
    ),
    /// Computes the inverse hyperbolic sine of the operand register.
    Asinh(
        /// Input register.
        Register,
    ),
    /// Computes the inverse hyperbolic cosine of the operand register.
    Acosh(
        /// Input register.
        Register,
    ),
    /// Computes the inverse hyperbolic tangent of the operand register.
    Atanh(
        /// Input register.
        Register,
    ),
    /// Rounds the operand register toward negative infinity.
    Floor(
        /// Input register.
        Register,
    ),
    /// Rounds the operand register toward positive infinity.
    Ceil(
        /// Input register.
        Register,
    ),
    /// Rounds the operand register to the nearest integer.
    Round(
        /// Input register.
        Register,
    ),
    /// Rounds the operand register toward zero.
    Trunc(
        /// Input register.
        Register,
    ),
    /// Extracts the fractional part of the operand register.
    Fract(
        /// Input register.
        Register,
    ),
    /// Returns the sign of the operand register.
    Signum(
        /// Input register.
        Register,
    ),

    /// Computes the four-quadrant arctangent of the two operand registers.
    Atan2(
        /// Vertical-component register.
        Register,
        /// Horizontal-component register.
        Register,
    ),
    /// Computes the Euclidean hypotenuse of the two operand registers.
    Hypot(
        /// First component register.
        Register,
        /// Second component register.
        Register,
    ),
    /// Selects the smaller of the two operand registers.
    Min(
        /// First operand.
        Register,
        /// Second operand.
        Register,
    ),
    /// Selects the larger of the two operand registers.
    Max(
        /// First operand.
        Register,
        /// Second operand.
        Register,
    ),
    /// Computes the logarithm of the first operand in the second operand's base.
    Log(
        /// Value register.
        Register,
        /// Base register.
        Register,
    ),
}

impl Instruction {
    pub(super) fn numerical_error(self) -> NumericalError {
        match self {
            Self::Inv(_) => NumericalError::Inverse,
            Self::Add(_, _) => NumericalError::Operator(BinOpKind::Add),
            Self::Sub(_, _) => NumericalError::Operator(BinOpKind::Sub),
            Self::Mul(_, _) => NumericalError::Operator(BinOpKind::Mul),
            Self::Div(_, _) => NumericalError::Operator(BinOpKind::Div),
            Self::Pow(_, _) | Self::Square(_) => NumericalError::Operator(BinOpKind::Pow),
            Self::Abs(_) => NumericalError::Function(MathFunction::Abs),
            Self::Sqrt(_) => NumericalError::Function(MathFunction::Sqrt),
            Self::Cbrt(_) => NumericalError::Function(MathFunction::Cbrt),
            Self::Exp(_) => NumericalError::Function(MathFunction::Exp),
            Self::Exp2(_) => NumericalError::Function(MathFunction::Exp2),
            Self::Ln(_) => NumericalError::Function(MathFunction::Ln),
            Self::Log2(_) => NumericalError::Function(MathFunction::Log2),
            Self::Log10(_) => NumericalError::Function(MathFunction::Log10),
            Self::Sin(_) => NumericalError::Function(MathFunction::Sin),
            Self::Cos(_) => NumericalError::Function(MathFunction::Cos),
            Self::Tan(_) => NumericalError::Function(MathFunction::Tan),
            Self::Asin(_) => NumericalError::Function(MathFunction::Asin),
            Self::Acos(_) => NumericalError::Function(MathFunction::Acos),
            Self::Atan(_) => NumericalError::Function(MathFunction::Atan),
            Self::Sinh(_) => NumericalError::Function(MathFunction::Sinh),
            Self::Cosh(_) => NumericalError::Function(MathFunction::Cosh),
            Self::Tanh(_) => NumericalError::Function(MathFunction::Tanh),
            Self::Asinh(_) => NumericalError::Function(MathFunction::Asinh),
            Self::Acosh(_) => NumericalError::Function(MathFunction::Acosh),
            Self::Atanh(_) => NumericalError::Function(MathFunction::Atanh),
            Self::Floor(_) => NumericalError::Function(MathFunction::Floor),
            Self::Ceil(_) => NumericalError::Function(MathFunction::Ceil),
            Self::Round(_) => NumericalError::Function(MathFunction::Round),
            Self::Trunc(_) => NumericalError::Function(MathFunction::Trunc),
            Self::Fract(_) => NumericalError::Function(MathFunction::Fract),
            Self::Signum(_) => NumericalError::Function(MathFunction::Signum),
            Self::Atan2(_, _) => NumericalError::Function(MathFunction::Atan2),
            Self::Hypot(_, _) => NumericalError::Function(MathFunction::Hypot),
            Self::Min(_, _) => NumericalError::Function(MathFunction::Min),
            Self::Max(_, _) => NumericalError::Function(MathFunction::Max),
            Self::Log(_, _) => NumericalError::Function(MathFunction::Log),
            Self::Constant(_)
            | Self::LoadEntry(_)
            | Self::LoadTime
            | Self::LoadX
            | Self::LoadY
            | Self::LoadZ
            | Self::Neg(_) => NumericalError::NonFiniteValue,
        }
    }
}
