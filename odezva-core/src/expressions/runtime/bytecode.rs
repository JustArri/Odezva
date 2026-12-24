use crate::expressions::{
    Real,
    ast::{BinOpKind, LookupKind, MathFunction},
    engine::DependencyClass,
    numeric::NumericalError,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RuntimeId(pub usize);

impl std::fmt::Display for RuntimeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Register(pub u16);

#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeEntry {
    Constant(Real),
    Program(Program),
}

impl RuntimeEntry {
    pub fn dependency_class(&self) -> DependencyClass {
        match self {
            Self::Constant(_) => DependencyClass::Constant,
            Self::Program(program) => program.dependency_class,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    dependency_class: DependencyClass,
    instructions: Box<[Instruction]>,
    /// The columns [`Instruction::Lookup`] reads, by index.
    lookups: Box<[LookupTable]>,
    result: Register,
}

/// `interp` or `spline` over a key column checked to be monotone.
#[derive(Debug, Clone, PartialEq)]
pub struct LookupTable {
    pub kind: LookupKind,
    pub keys: std::sync::Arc<[Real]>,
    pub values: std::sync::Arc<[Real]>,
}

impl Program {
    pub(super) fn new(
        dependency_class: DependencyClass,
        instructions: Vec<Instruction>,
        lookups: Vec<LookupTable>,
        result: Register,
    ) -> Self {
        Self {
            dependency_class,
            instructions: instructions.into_boxed_slice(),
            lookups: lookups.into_boxed_slice(),
            result,
        }
    }

    pub fn lookups(&self) -> &[LookupTable] {
        &self.lookups
    }

    pub fn dependency_class(&self) -> DependencyClass {
        self.dependency_class
    }

    pub fn instructions(&self) -> &[Instruction] {
        &self.instructions
    }

    pub fn result(&self) -> Register {
        self.result
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Instruction {
    Constant(Real),
    LoadEntry(RuntimeId),
    LoadTime,
    LoadX,
    LoadY,
    LoadZ,

    Neg(Register),
    Inv(Register),
    Add(Register, Register),
    Sub(Register, Register),
    Mul(Register, Register),
    Div(Register, Register),
    Pow(Register, Register),
    Square(Register),

    Abs(Register),
    Sqrt(Register),
    Cbrt(Register),
    Exp(Register),
    Exp2(Register),
    Ln(Register),
    Log2(Register),
    Log10(Register),
    Sin(Register),
    Cos(Register),
    Tan(Register),
    Asin(Register),
    Acos(Register),
    Atan(Register),
    Sinh(Register),
    Cosh(Register),
    Tanh(Register),
    Asinh(Register),
    Acosh(Register),
    Atanh(Register),
    Floor(Register),
    Ceil(Register),
    Round(Register),
    Trunc(Register),
    Fract(Register),
    Signum(Register),

    Atan2(Register, Register),
    Hypot(Register, Register),
    Min(Register, Register),
    Max(Register, Register),
    Log(Register, Register),

    /// The program's lookup table at the index, at the register's value.
    Lookup(u16, Register),
    /// A board line function of the first `count` registers.
    Line(crate::expressions::lines::LineFunction, [Register; 5], u8),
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
            Self::Line(line, _, _) => NumericalError::Function(MathFunction::Line(line)),
            Self::Constant(_)
            | Self::LoadEntry(_)
            | Self::LoadTime
            | Self::LoadX
            | Self::LoadY
            | Self::LoadZ
            | Self::Neg(_)
            | Self::Lookup(_, _) => NumericalError::NonFiniteValue,
        }
    }
}
