//! Immutable expression compilation and batch evaluation.
//!
//! [`ExpressionRuntime`] keeps a fixed set of compiled expressions while its
//! coordinate discretization and variable-dependent results change between
//! solver runs.

mod builder;
mod bytecode;
mod evaluator;

use self::{
    builder::RuntimeBuilder,
    evaluator::{
        Coordinates, EntryValues, FIELD_CHUNK_SIZE, ProgramError, evaluate_field_program,
        evaluate_scalar_program,
    },
};
use crate::{
    ExpressionId, ParameterId, Real,
    ast::VarKind,
    engine::{DependencyClass, Engine, EngineError},
    numeric::NumericalError,
};
pub use bytecode::{Instruction, Program, Register, RuntimeEntry, RuntimeId};

/// One point in the Runtime's spatial discretization.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Coordinate {
    /// Coordinate along the x-axis.
    pub x: Real,
    /// Coordinate along the y-axis.
    pub y: Real,
    /// Coordinate along the z-axis.
    pub z: Real,
}

impl Coordinate {
    /// Creates a coordinate from its Cartesian components.
    pub fn new(x: Real, y: Real, z: Real) -> Self {
        Self { x, y, z }
    }
}

impl From<(Real, Real, Real)> for Coordinate {
    fn from((x, y, z): (Real, Real, Real)) -> Self {
        Self { x, y, z }
    }
}

impl From<[Real; 3]> for Coordinate {
    fn from([x, y, z]: [Real; 3]) -> Self {
        Self { x, y, z }
    }
}

/// Mapping from one requested Engine expression to its dense Runtime entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeOutput {
    /// ID of the expression in the Engine used to build the Runtime.
    pub expression_id: ExpressionId,
    /// ID of the compiled entry that produces this output.
    pub runtime_id: RuntimeId,
}

/// Error returned while compiling an [`ExpressionRuntime`].
#[derive(Debug, thiserror::Error)]
pub enum RuntimeBuildError {
    /// A requested expression could not be validated or compiled.
    #[error("failed to build runtime expression {expression_id}: {source}")]
    Expression {
        /// Engine ID of the expression that failed.
        expression_id: ExpressionId,
        /// Specific validation or compilation failure.
        #[source]
        source: RuntimeBuildErrorKind,
    },

    /// The initial coordinate discretization is invalid.
    #[error(transparent)]
    Coordinates(
        /// Coordinate validation failure.
        #[from]
        CoordinateError,
    ),
}

/// Location and axis of a non-finite coordinate component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("coordinate {coordinate} has a non-finite `${axis}` value")]
pub struct CoordinateError {
    /// Zero-based index of the invalid coordinate.
    pub coordinate: usize,
    /// Axis containing the invalid component.
    pub axis: VarKind,
}

/// Validation or compilation failure for one requested expression.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeBuildErrorKind {
    /// The Engine expression or one of its dependencies is invalid.
    #[error(transparent)]
    Engine(
        /// Engine validation failure.
        #[from]
        EngineError,
    ),

    /// The compiled program cannot address all of its temporary registers.
    #[error("expression requires more than 65536 registers")]
    ProgramTooLarge,
}

/// Error returned while evaluating compiled Runtime entries.
///
/// Individual operations use the same numerical diagnostics as the Engine.
/// When several operations fail, this reports the first one in Runtime
/// group/chunk execution order, which need not be the Engine's scalar
/// left-to-right selection.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RuntimeError {
    /// A time evaluation was requested with a non-finite value.
    #[error("time must have a finite value")]
    NonFiniteTime,

    /// An instruction produced an invalid numerical result.
    #[error(
        "runtime entry {entry} from engine expression {expression_id} failed at instruction {instruction}{coordinate_text}: {source}",
        coordinate_text = coordinate.map(|value| format!(" for coordinate {value}")).unwrap_or_default()
    )]
    Numerical {
        /// Runtime entry whose program failed.
        entry: RuntimeId,
        /// Engine expression compiled into the failing entry.
        expression_id: ExpressionId,
        /// Zero-based index of the failing instruction.
        instruction: usize,
        /// Coordinate index for field evaluation, or `None` for a scalar value.
        ///
        /// Field programs execute in bytecode order over coordinate chunks, so
        /// this is not guaranteed to be the lowest coordinate that would fail.
        coordinate: Option<usize>,
        /// Canonical numerical failure produced by the bytecode operation.
        source: NumericalError,
    },
}

/// Borrowed result of a compiled Runtime entry.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RuntimeValues<'a> {
    /// One scalar shared by every coordinate.
    Uniform(
        /// Scalar result.
        Real,
    ),
    /// One value for each coordinate in the current discretization.
    PerCoordinate(
        /// Results in current-coordinate order.
        &'a [Real],
    ),
}

/// Requested output together with its current evaluation result.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuntimeOutputView<'a> {
    /// ID of the expression in the Engine used to build the Runtime.
    pub expression_id: ExpressionId,
    /// ID of the compiled entry that produces this output.
    pub runtime_id: RuntimeId,
    /// Current value, or `None` when its dependency group is invalid.
    pub values: Option<RuntimeValues<'a>>,
}

/// Error returned by [`ExpressionRuntime::fill_output`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FillOutputError {
    /// The requested output position does not exist.
    #[error("invalid output index")]
    InvalidOutputIndex,

    /// The requested output's dependency group has not been evaluated.
    #[error("output expression {0} has not been evaluated")]
    NotEvaluated(
        /// Engine ID of the unevaluated expression.
        ExpressionId,
    ),

    /// The destination cannot hold exactly one value per coordinate.
    #[error("output buffer length mismatch: expected {expected}, received {actual}")]
    LengthMismatch {
        /// Current number of coordinates.
        expected: usize,
        /// Number of values in the supplied destination.
        actual: usize,
    },
}

/// Compiled expression programs plus reusable batch-evaluation storage.
///
/// Entries are topologically ordered and use dense IDs equal to their indexes.
/// Reachable parameters occupy entries alongside the requested root
/// expressions, allowing their dynamic results to be shared. A complete
/// coordinate discretization can be replaced between solver runs without
/// recompiling and is stored internally as separate `x`, `y`, and `z` arrays.
#[derive(Debug, Clone)]
pub struct ExpressionRuntime {
    entries: Vec<RuntimeEntry>,
    entry_expression_ids: Box<[ExpressionId]>,
    outputs: Vec<RuntimeOutput>,
    parameters: Vec<(ParameterId, RuntimeId)>,
    coordinates: Coordinates,
    values: Vec<EntryValues>,
    time: GroupState,
    space: GroupState,
    space_time: GroupState,
    scalar_registers: Vec<Real>,
    field_registers: Vec<Real>,
    max_field_registers: usize,
    current_time: Real,
}

impl ExpressionRuntime {
    /// Compiles the requested Engine expressions for a coordinate discretization.
    ///
    /// Requested expressions keep their order in [`Self::outputs`], including
    /// duplicates. Only parameters reachable from those expressions are built.
    pub fn new<I, C>(
        engine: &Engine,
        expression_ids: impl IntoIterator<Item = ExpressionId>,
        coordinates: I,
    ) -> Result<Self, RuntimeBuildError>
    where
        I: IntoIterator<Item = C>,
        C: Into<Coordinate>,
    {
        let coordinates = Coordinates::new(coordinates)?;
        let expression_ids = expression_ids.into_iter();
        let (expression_count, _) = expression_ids.size_hint();
        let mut builder = RuntimeBuilder::new(engine);
        let mut outputs = Vec::with_capacity(expression_count);

        for expression_id in expression_ids {
            let runtime_id = builder.build_output(expression_id).map_err(|source| {
                RuntimeBuildError::Expression {
                    expression_id,
                    source,
                }
            })?;
            outputs.push(RuntimeOutput {
                expression_id,
                runtime_id,
            });
        }
        let build = builder.finish();

        let coordinate_count = coordinates.len();
        let values: Vec<_> = build
            .entries
            .iter()
            .map(|entry| match entry {
                RuntimeEntry::Constant(value) => EntryValues::Uniform(*value),
                RuntimeEntry::Program(program)
                    if matches!(
                        program.dependency_class(),
                        DependencyClass::Space | DependencyClass::SpaceTime
                    ) =>
                {
                    EntryValues::PerCoordinate(vec![0.0; coordinate_count])
                }
                RuntimeEntry::Program(_) => EntryValues::Uniform(0.0),
            })
            .collect();
        let mut time_entries = Vec::new();
        let mut space_entries = Vec::new();
        let mut space_time_entries = Vec::new();
        for (index, entry) in build.entries.iter().enumerate() {
            let entries = match entry.dependency_class() {
                DependencyClass::Constant => continue,
                DependencyClass::Time => &mut time_entries,
                DependencyClass::Space => &mut space_entries,
                DependencyClass::SpaceTime => &mut space_time_entries,
            };
            entries.push(RuntimeId(index));
        }
        let chunk_len = coordinate_count.min(FIELD_CHUNK_SIZE);

        Ok(Self {
            scalar_registers: vec![0.0; build.max_scalar_registers],
            field_registers: vec![0.0; build.max_field_registers * chunk_len],
            max_field_registers: build.max_field_registers,
            entries: build.entries,
            entry_expression_ids: build.entry_expression_ids.into_boxed_slice(),
            outputs,
            parameters: build.parameters,
            coordinates,
            values,
            time: GroupState::new(time_entries),
            space: GroupState::new(space_entries),
            space_time: GroupState::new(space_time_entries),
            current_time: 0.0,
        })
    }

    /// Returns all compiled entries in dependency order.
    pub fn entries(&self) -> &[RuntimeEntry] {
        &self.entries
    }

    /// Returns the Engine expression compiled into a dense Runtime entry.
    pub fn source_expression_id(&self, id: RuntimeId) -> Option<ExpressionId> {
        self.entry_expression_ids.get(id.0).copied()
    }

    /// Returns output mappings in the order requested during construction.
    pub fn outputs(&self) -> &[RuntimeOutput] {
        &self.outputs
    }

    /// Returns the number of coordinates in the current discretization.
    pub fn coordinate_count(&self) -> usize {
        self.coordinates.len()
    }

    /// Iterates over the current coordinate discretization.
    pub fn coordinates(&self) -> impl ExactSizeIterator<Item = Coordinate> + '_ {
        self.coordinates.iter()
    }

    /// Replaces the complete coordinate discretization without recompiling.
    ///
    /// Validation is transactional: invalid input leaves the current run
    /// state unchanged. A successful replacement preserves constants and
    /// time-only values while invalidating space and space-time results.
    pub fn set_coordinates<I, C>(&mut self, coordinates: I) -> Result<(), CoordinateError>
    where
        I: IntoIterator<Item = C>,
        C: Into<Coordinate>,
    {
        let coordinates = Coordinates::new(coordinates)?;
        let coordinate_count = coordinates.len();

        for values in &mut self.values {
            if let EntryValues::PerCoordinate(values) = values {
                values.resize(coordinate_count, 0.0);
            }
        }

        let field_register_count =
            self.max_field_registers * coordinate_count.min(FIELD_CHUNK_SIZE);
        self.field_registers.resize(field_register_count, 0.0);
        self.coordinates = coordinates;
        self.space.invalidate();
        self.space_time.invalidate();

        Ok(())
    }

    /// Returns the dense Runtime ID assigned to an included Engine parameter.
    pub fn parameter_id(&self, engine_id: ParameterId) -> Option<RuntimeId> {
        self.parameters
            .iter()
            .find_map(|&(parameter_id, runtime_id)| {
                (parameter_id == engine_id).then_some(runtime_id)
            })
    }

    /// Returns an entry's value when its dependency group is valid.
    pub fn values(&self, id: RuntimeId) -> Option<RuntimeValues<'_>> {
        let entry = self.entries.get(id.0)?;
        self.group_is_valid(entry.dependency_class())
            .then(|| match &self.values[id.0] {
                EntryValues::Uniform(value) => RuntimeValues::Uniform(*value),
                EntryValues::PerCoordinate(values) => {
                    RuntimeValues::PerCoordinate(values.as_slice())
                }
            })
    }

    /// Iterates over current output values in requested-expression order.
    pub fn output_values(&self) -> impl ExactSizeIterator<Item = Option<RuntimeValues<'_>>> + '_ {
        self.outputs
            .iter()
            .map(|output| self.values(output.runtime_id))
    }

    /// Returns one requested output by its position in [`Self::outputs`].
    pub fn output(&self, index: usize) -> Option<RuntimeOutputView<'_>> {
        let output = self.outputs.get(index)?;
        Some(RuntimeOutputView {
            expression_id: output.expression_id,
            runtime_id: output.runtime_id,
            values: self.values(output.runtime_id),
        })
    }

    /// Writes one output as a coordinate map. Uniform values are broadcast.
    pub fn fill_output(
        &self,
        output_index: usize,
        destination: &mut [Real],
    ) -> Result<(), FillOutputError> {
        let output = self
            .outputs
            .get(output_index)
            .ok_or(FillOutputError::InvalidOutputIndex)?;
        let expected = self.coordinates.len();

        if destination.len() != expected {
            return Err(FillOutputError::LengthMismatch {
                expected,
                actual: destination.len(),
            });
        }

        match self
            .values(output.runtime_id)
            .ok_or(FillOutputError::NotEvaluated(output.expression_id))?
        {
            RuntimeValues::Uniform(value) => destination.fill(value),
            RuntimeValues::PerCoordinate(values) => destination.copy_from_slice(values),
        }

        Ok(())
    }

    /// Forces reevaluation of every space-only entry for the current coordinates.
    ///
    /// Forcing the space group invalidates space-time values which depend on it.
    /// A numerical failure leaves the complete space group unavailable.
    pub fn evaluate_space(&mut self) -> Result<(), RuntimeError> {
        self.space.invalidate();
        self.space_time.invalidate();
        self.evaluate_class(DependencyClass::Space, self.current_time)
    }

    /// Forces reevaluation of every time-only entry and invalidates space-time values.
    ///
    /// A numerical failure leaves the complete time group unavailable.
    pub fn evaluate_time(&mut self, time: Real) -> Result<(), RuntimeError> {
        validate_time(time)?;
        self.evaluate_time_validated(time)
    }

    /// Forces reevaluation of all space-time entries.
    ///
    /// Space-only dependencies are initialized when needed. Time-only
    /// dependencies are updated when `time` differs from the currently stored
    /// time, but are not needlessly forced again for the same value.
    /// Prerequisite groups that complete before a later failure remain valid;
    /// the failing group and groups depending on it remain unavailable.
    pub fn evaluate_time_space(&mut self, time: Real) -> Result<(), RuntimeError> {
        validate_time(time)?;
        self.evaluate_time_space_validated(time)
    }

    /// Forces all variable-dependent groups to be reevaluated.
    ///
    /// Groups complete independently. If a later group fails, any earlier
    /// group completed by this call remains valid; the failing group and groups
    /// depending on it remain unavailable.
    pub fn evaluate_all(&mut self, time: Real) -> Result<(), RuntimeError> {
        validate_time(time)?;
        self.evaluate_space()?;
        self.evaluate_time_validated(time)?;
        self.evaluate_time_space_validated(time)
    }

    fn evaluate_time_validated(&mut self, time: Real) -> Result<(), RuntimeError> {
        self.time.invalidate();
        self.space_time.invalidate();
        self.current_time = time;
        self.evaluate_class(DependencyClass::Time, time)
    }

    fn evaluate_time_space_validated(&mut self, time: Real) -> Result<(), RuntimeError> {
        if !self.space.is_valid() {
            self.evaluate_space()?;
        }
        if self.current_time.to_bits() != time.to_bits() || !self.time.is_valid() {
            self.evaluate_time_validated(time)?;
        }

        self.space_time.invalidate();
        self.evaluate_class(DependencyClass::SpaceTime, time)
    }

    fn evaluate_class(&mut self, class: DependencyClass, time: Real) -> Result<(), RuntimeError> {
        let entry_ids = match class {
            DependencyClass::Constant => return Ok(()),
            DependencyClass::Time => &self.time.entries,
            DependencyClass::Space => &self.space.entries,
            DependencyClass::SpaceTime => &self.space_time.entries,
        };

        for &RuntimeId(entry_index) in entry_ids {
            let RuntimeEntry::Program(program) = &self.entries[entry_index] else {
                unreachable!("a variable-dependent group contains a constant entry");
            };

            let (dependencies, current_and_later) = self.values.split_at_mut(entry_index);
            let current = &mut current_and_later[0];
            let result = match current {
                EntryValues::Uniform(value) => {
                    evaluate_scalar_program(program, time, dependencies, &mut self.scalar_registers)
                        .map(|result| *value = result)
                }
                EntryValues::PerCoordinate(values) => evaluate_field_program(
                    program,
                    time,
                    &self.coordinates,
                    dependencies,
                    &mut self.field_registers,
                    values,
                ),
            };

            match result {
                Ok(()) => {}
                Err(ProgramError {
                    instruction,
                    coordinate,
                    source,
                }) => {
                    return Err(RuntimeError::Numerical {
                        entry: RuntimeId(entry_index),
                        expression_id: self.entry_expression_ids[entry_index],
                        instruction,
                        coordinate,
                        source,
                    });
                }
            }
        }

        self.group_mut(class).mark_evaluated();
        Ok(())
    }

    fn group_is_valid(&self, class: DependencyClass) -> bool {
        match class {
            DependencyClass::Constant => true,
            DependencyClass::Time => self.time.is_valid(),
            DependencyClass::Space => self.space.is_valid(),
            DependencyClass::SpaceTime => self.space_time.is_valid(),
        }
    }

    fn group_mut(&mut self, class: DependencyClass) -> &mut GroupState {
        match class {
            DependencyClass::Constant => unreachable!("constants do not have a generation"),
            DependencyClass::Time => &mut self.time,
            DependencyClass::Space => &mut self.space,
            DependencyClass::SpaceTime => &mut self.space_time,
        }
    }
}

#[derive(Debug, Clone)]
struct GroupState {
    generation: u64,
    evaluated_generation: u64,
    entries: Box<[RuntimeId]>,
}

impl GroupState {
    fn new(entries: Vec<RuntimeId>) -> Self {
        let evaluated_generation = u64::from(entries.is_empty());
        Self {
            generation: 1,
            evaluated_generation,
            entries: entries.into_boxed_slice(),
        }
    }

    fn is_valid(&self) -> bool {
        self.evaluated_generation == self.generation
    }

    fn mark_evaluated(&mut self) {
        self.evaluated_generation = self.generation;
    }

    fn invalidate(&mut self) {
        if self.entries.is_empty() {
            return;
        }

        self.generation = self.generation.wrapping_add(1);

        if self.generation == 0 {
            self.generation = 1;
            self.evaluated_generation = 0;
        }
    }
}

fn validate_time(time: Real) -> Result<(), RuntimeError> {
    time.is_finite()
        .then_some(())
        .ok_or(RuntimeError::NonFiniteTime)
}

#[cfg(test)]
mod tests;
