use crate::expressions::{
    ExpressionId, ParameterId, ParameterReference, Real, Span, TableId, Variables,
    ast::{AstNode, Atom, BuiltinConst, VarKind},
    lexer::{TokenKind, lex},
    parser::{self, parse_expression},
};
pub use crate::expressions::{numeric::NumericalError, parser::ExpressionError};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

mod change_set;
mod dependency;
mod evaluation;
mod table;
#[cfg(test)]
mod tests;
mod value;

pub use table::{Table, TableEdit, tables_read};
pub use value::{ExpressionErrorKind, ExpressionValue};

#[derive(Debug, Clone)]
pub struct Expression {
    source: String,
    parsed: Result<Arc<ParsedExpression>, ExpressionError>,
    parameter: Option<ParameterId>,
    /// The table whose cell it is.
    table: Option<TableId>,
    evaluation: Option<Result<Real, EvaluationError>>,
    /// Transitive application-variable dependencies, cached with a successful
    /// evaluation.
    variables: Option<VariableDependencies>,
}

#[derive(Debug)]
pub enum ExpressionStatus<'a> {
    SyntaxError(&'a ExpressionError),
    UnresolvedParameters(Vec<&'a str>),
    Unevaluated,
    /// A value that does not depend on any application variable.
    Value(Real),
    /// A value that depends on application variables. `preview` is the value at
    /// the Engine's current variable values, not the value the solver will see.
    Varying {
        preview: Real,
        variables: VariableDependencies,
    },
    CircularDependency(&'a [ParameterId]),
    NumericalError(&'a NumericalError),
    /// A table it reads is missing or has no constant value.
    TableError(&'a str),
    InvalidEvaluation,
}

#[derive(Debug)]
pub struct ExpressionView<'a> {
    pub id: ExpressionId,
    pub source: &'a str,
    pub parameter_id: Option<ParameterId>,
    pub status: ExpressionStatus<'a>,
}

#[derive(Debug)]
pub struct ParameterView<'a> {
    pub id: ParameterId,
    pub name: &'a str,
    pub description: &'a str,
    pub expression_id: ExpressionId,
    pub expression_source: &'a str,
    pub status: ExpressionStatus<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("expression {expression_id} does not exist")]
pub struct ExpressionLookupError {
    pub expression_id: ExpressionId,
}

impl Expression {
    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn parsed(&self) -> Result<&ParsedExpression, &ExpressionError> {
        self.parsed.as_deref()
    }

    /// Transitive application-variable dependencies; available once the
    /// expression has evaluated successfully.
    pub fn variables(&self) -> Option<VariableDependencies> {
        self.variables
    }

    pub fn parameter_id(&self) -> Option<ParameterId> {
        self.parameter
    }

    /// The table whose cell it is.
    pub fn table_id(&self) -> Option<TableId> {
        self.table
    }

    pub fn evaluation(&self) -> Option<Result<Real, &EvaluationError>> {
        self.evaluation
            .as_ref()
            .map(|result| result.as_ref().map(|value| *value))
    }

    pub fn status(&self) -> ExpressionStatus<'_> {
        let parsed = match &self.parsed {
            Ok(parsed) => parsed,
            Err(error) => return ExpressionStatus::SyntaxError(error),
        };

        let mut unresolved = Vec::new();
        for reference in &parsed.references {
            if reference.target.is_none() && !unresolved.contains(&reference.name.as_str()) {
                unresolved.push(reference.name.as_str());
            }
        }

        if !unresolved.is_empty() {
            return ExpressionStatus::UnresolvedParameters(unresolved);
        }

        match &self.evaluation {
            None => ExpressionStatus::Unevaluated,
            Some(Ok(value)) => match self.variables {
                Some(variables) if !variables.is_constant() => ExpressionStatus::Varying {
                    preview: *value,
                    variables,
                },
                _ => ExpressionStatus::Value(*value),
            },
            Some(Err(EvaluationError::UnresolvedParameters(names))) => {
                ExpressionStatus::UnresolvedParameters(names.iter().map(String::as_str).collect())
            }
            Some(Err(EvaluationError::CircularDependency(cycle))) => {
                ExpressionStatus::CircularDependency(cycle)
            }
            Some(Err(EvaluationError::Numerical(error))) => ExpressionStatus::NumericalError(error),
            Some(Err(EvaluationError::Table(message))) => ExpressionStatus::TableError(message),
            Some(Err(
                EvaluationError::ParameterDepthExceeded { .. }
                | EvaluationError::ComposedDepthExceeded { .. },
            )) => unreachable!("context-dependent depth errors are never cached"),
            Some(Err(EvaluationError::InvalidExpression)) => ExpressionStatus::InvalidEvaluation,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParsedExpression {
    ast_root: AstNode,
    references: Vec<ParameterReference>,
}

impl ParsedExpression {
    pub fn ast_root(&self) -> &AstNode {
        &self.ast_root
    }

    pub fn references(&self) -> &[ParameterReference] {
        &self.references
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariableDependencies {
    pub time: bool,
    pub x: bool,
    pub y: bool,
    pub z: bool,
    /// Copy indices: known when the model is built, one value per copy,
    /// so they leave the value constant for a solver.
    #[serde(default, skip_serializing_if = "is_false")]
    pub i: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub j: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub k: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub n: bool,
    /// A masked array's copy state, known as the indices are.
    #[serde(default, skip_serializing_if = "is_false")]
    pub m: bool,
    /// A stretch's parameter: sampled into points when the model is built.
    #[serde(default, skip_serializing_if = "is_false")]
    pub u: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl VariableDependencies {
    /// No variables.
    pub const NONE: Self = Self {
        time: false,
        x: false,
        y: false,
        z: false,
        i: false,
        j: false,
        k: false,
        n: false,
        m: false,
        u: false,
    };

    /// A stretch's parameter.
    pub const U: Self = Self {
        u: true,
        ..Self::NONE
    };

    /// The copy indices.
    pub const COPY: Self = Self {
        i: true,
        j: true,
        k: true,
        n: true,
        m: true,
        ..Self::NONE
    };

    /// Time only.
    pub const TIME: Self = Self {
        time: true,
        ..Self::NONE
    };

    /// The three coordinates, not time.
    pub const SPACE: Self = Self {
        x: true,
        y: true,
        z: true,
        ..Self::NONE
    };

    /// Time and all three coordinates.
    pub const ALL: Self = Self {
        time: true,
        x: true,
        y: true,
        z: true,
        ..Self::NONE
    };

    /// These and the copy indices.
    pub const fn with_copies(self) -> Self {
        Self {
            i: true,
            j: true,
            k: true,
            n: true,
            m: true,
            ..self
        }
    }

    /// The variables of `self` that are not in `allowed`.
    pub fn excluding(self, allowed: Self) -> Self {
        Self {
            time: self.time && !allowed.time,
            x: self.x && !allowed.x,
            y: self.y && !allowed.y,
            z: self.z && !allowed.z,
            i: self.i && !allowed.i,
            j: self.j && !allowed.j,
            k: self.k && !allowed.k,
            n: self.n && !allowed.n,
            m: self.m && !allowed.m,
            u: self.u && !allowed.u,
        }
    }

    /// Whether it uses a copy index.
    pub fn copies(self) -> bool {
        self.i || self.j || self.k || self.n || self.m
    }

    /// Without the copy indices: what is left once a copy is chosen.
    pub fn without_copies(self) -> Self {
        Self {
            i: false,
            j: false,
            k: false,
            n: false,
            m: false,
            ..self
        }
    }

    /// Variable names as written in expressions, for example `["$t", "$x"]`.
    pub fn names(self) -> Vec<&'static str> {
        [
            (self.time, "$t"),
            (self.x, "$x"),
            (self.y, "$y"),
            (self.z, "$z"),
            (self.i, "$i"),
            (self.j, "$j"),
            (self.k, "$k"),
            (self.n, "$n"),
            (self.m, "$m"),
            (self.u, "$u"),
        ]
        .into_iter()
        .filter_map(|(used, name)| used.then_some(name))
        .collect()
    }

    /// Variables an expression source uses directly, not through parameters.
    /// `None` when the source does not parse.
    pub fn of_source(source: &str) -> Option<Self> {
        let ast = parse_expression(source).ok()?;
        let mut variables = Self::NONE;
        dependency::collect_variable_dependencies(&ast, &mut variables);
        Some(variables)
    }

    /// Whether it uses no variable, copy indices included.
    pub fn is_constant(self) -> bool {
        !self.time && !self.x && !self.y && !self.z && !self.copies() && !self.u
    }

    pub fn class(self) -> DependencyClass {
        match (self.time, self.x || self.y || self.z) {
            (false, false) => DependencyClass::Constant,
            (true, false) => DependencyClass::Time,
            (false, true) => DependencyClass::Space,
            (true, true) => DependencyClass::SpaceTime,
        }
    }

    /// Adds `other`'s copy indices.
    pub fn merge_copies(&mut self, other: VariableDependencies) {
        self.i |= other.i;
        self.j |= other.j;
        self.k |= other.k;
        self.n |= other.n;
        self.m |= other.m;
    }

    pub(super) fn merge(&mut self, other: VariableDependencies) {
        self.time |= other.time;
        self.x |= other.x;
        self.y |= other.y;
        self.z |= other.z;
        self.i |= other.i;
        self.j |= other.j;
        self.k |= other.k;
        self.n |= other.n;
        self.m |= other.m;
        self.u |= other.u;
    }

    fn insert(&mut self, kind: VarKind) {
        match kind {
            VarKind::T => self.time = true,
            VarKind::X => self.x = true,
            VarKind::Y => self.y = true,
            VarKind::Z => self.z = true,
            VarKind::I => self.i = true,
            VarKind::J => self.j = true,
            VarKind::K => self.k = true,
            VarKind::N => self.n = true,
            VarKind::M => self.m = true,
            VarKind::U => self.u = true,
        }
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DependencyClass {
    Constant,
    Time,
    Space,
    SpaceTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpressionDependencies {
    pub variables: VariableDependencies,
    pub parameters: Vec<ParameterId>,
}

impl ExpressionDependencies {
    pub fn class(&self) -> DependencyClass {
        self.variables.class()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DependencyError {
    #[error("invalid expression")]
    InvalidExpression,

    #[error("unresolved parameters: {0:?}")]
    UnresolvedParameters(Vec<String>),

    #[error("circular dependency: {0:?}")]
    CircularDependency(Vec<ParameterId>),

    #[error("parameter dependency depth exceeds the limit of {limit}")]
    ParameterDepthExceeded { limit: usize },

    #[error("expanded expression exceeds the complexity limit of {limit} AST nodes")]
    ComplexityLimitExceeded { limit: usize },

    #[error("composed expression depth exceeds the limit of {limit}")]
    ComposedDepthExceeded { limit: usize },
}

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("invalid expression id")]
    InvalidExpressionId,

    #[error("cannot delete an expression owned by a parameter")]
    ExpressionOwnedByParameter,

    #[error("cannot delete a table's cell")]
    ExpressionOwnedByTable,

    #[error("invalid table id")]
    InvalidTableId,

    #[error("{0}")]
    TableShape(String),

    #[error("invalid parameter id")]
    InvalidParameterId,

    #[error("name already exists")]
    NameAlreadyExists,

    #[error("empty name")]
    EmptyName,

    #[error("invalid name")]
    InvalidName,

    #[error("name is reserved")]
    ReservedName,

    #[error("variable `${0}` must have a finite value")]
    NonFiniteVariable(VarKind),

    #[error("parameter `{0}` has no value to put in its place")]
    NoValueToInline(String),

    #[error(transparent)]
    Evaluation(#[from] EvaluationError),

    #[error(transparent)]
    Dependency(#[from] DependencyError),

    #[error(transparent)]
    Numerical(#[from] NumericalError),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EvaluationError {
    #[error("unresolved parameters: {0:?}")]
    UnresolvedParameters(Vec<String>),

    #[error("circular dependency: {0:?}")]
    CircularDependency(Vec<ParameterId>),

    #[error("parameter evaluation depth exceeds the limit of {limit}")]
    ParameterDepthExceeded { limit: usize },

    #[error("composed evaluation depth exceeds the limit of {limit}")]
    ComposedDepthExceeded { limit: usize },

    #[error("invalid expression")]
    InvalidExpression,

    #[error(transparent)]
    Numerical(#[from] NumericalError),

    #[error("{0}")]
    Table(String),
}

#[derive(Debug, Clone)]
pub struct Parameter {
    name: String,
    description: String,
    expression_id: ExpressionId,
}

impl Parameter {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn expression_id(&self) -> ExpressionId {
        self.expression_id
    }
}

/// What an Engine mutation changed. Mutations only mark values stale; call
/// [`Engine::evaluate_pending`] to evaluate them. Change sets can be merged to
/// accumulate the edits made between two evaluations.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ChangeSet {
    created_expressions: Vec<ExpressionId>,
    created_parameters: Vec<ParameterId>,
    updated_expressions: Vec<ExpressionId>,
    updated_parameters: Vec<ParameterId>,
    invalidated_expressions: Vec<ExpressionId>,
    invalidated_parameters: Vec<ParameterId>,
    deleted_expressions: Vec<ExpressionId>,
    deleted_parameters: Vec<ParameterId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionEvaluation {
    pub expression_id: ExpressionId,
    pub result: Result<Real, EvaluationError>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EvaluationChange {
    pub expression_id: ExpressionId,
    pub previous: Result<Real, EvaluationError>,
    pub current: Result<Real, EvaluationError>,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct EvaluationReport {
    pub evaluations: Vec<ExpressionEvaluation>,
    pub changes: Vec<EvaluationChange>,
}

/// Interactive expression store for parameter editing and the UI.
///
/// Mutations return a [`ChangeSet`] and mark affected values stale.
/// [`Engine::evaluate_pending`] evaluates everything stale since the last call
/// and reports the values that changed. Solver runs use the compiled
/// [`crate::expressions::runtime::ExpressionRuntime`] instead.
#[derive(Debug, Default, Clone)]
pub struct Engine {
    next_expr_id: usize,
    next_param_id: usize,
    expressions: HashMap<ExpressionId, Expression>,
    parameters: HashMap<ParameterId, Parameter>,
    parameter_by_name: HashMap<String, ParameterId>,
    next_table_id: usize,
    tables: HashMap<TableId, Table>,
    table_by_name: HashMap<String, TableId>,
    variables: Variables,
    /// Expressions awaiting evaluation, with their evaluation from before they
    /// were first invalidated (`None` for new or never-evaluated expressions).
    pending: BTreeMap<ExpressionId, Option<Result<Real, EvaluationError>>>,
    /// No expression or parameter id below these is free. New ones take the
    /// lowest free id, so that an edit undone gives back the ids it took
    /// and the project reads as before.
    low_expr_id: usize,
    low_param_id: usize,
}

/// The lowest id from `low` on that `used` says is free, which `low` moves past.
fn lowest_free(low: &mut usize, used: impl Fn(usize) -> bool) -> usize {
    while used(*low) {
        *low += 1;
    }
    *low += 1;
    *low - 1
}

/// A project's expressions and parameters as saved. Fields refer to
/// expressions by id.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = Expressions))]
#[derive(Serialize, Deserialize)]
struct StoredEngine {
    next_expr_id: usize,
    next_param_id: usize,
    expressions: Vec<StoredExpression>,
    parameters: Vec<StoredParameter>,
    #[serde(default, skip_serializing_if = "is_zero")]
    next_table_id: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tables: Vec<StoredTable>,
    variables: Variables,
}

fn is_zero(value: &usize) -> bool {
    *value == 0
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Serialize, Deserialize)]
struct StoredTable {
    id: usize,
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    description: String,
    columns: Vec<String>,
    /// Each row's cells, by expression id.
    rows: Vec<Vec<usize>>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Serialize, Deserialize)]
struct StoredExpression {
    id: usize,
    source: String,
    parameter: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    table: Option<usize>,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Serialize, Deserialize)]
struct StoredParameter {
    id: usize,
    name: String,
    description: String,
    expression_id: usize,
}

#[cfg(feature = "openapi")]
impl utoipa::PartialSchema for Engine {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        <StoredEngine as utoipa::PartialSchema>::schema()
    }
}

#[cfg(feature = "openapi")]
impl utoipa::ToSchema for Engine {
    fn name() -> std::borrow::Cow<'static, str> {
        <StoredEngine as utoipa::ToSchema>::name()
    }

    fn schemas(
        schemas: &mut Vec<(
            String,
            utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>,
        )>,
    ) {
        <StoredEngine as utoipa::ToSchema>::schemas(schemas)
    }
}

impl Serialize for Engine {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut expressions: Vec<_> = self
            .expressions
            .iter()
            .map(|(id, expression)| StoredExpression {
                id: id.0,
                source: expression.source.clone(),
                parameter: expression.parameter.map(|id| id.0),
                table: expression.table.map(|id| id.0),
            })
            .collect();
        expressions.sort_unstable_by_key(|expression| expression.id);

        let mut parameters: Vec<_> = self
            .parameters
            .iter()
            .map(|(id, parameter)| StoredParameter {
                id: id.0,
                name: parameter.name.clone(),
                description: parameter.description.clone(),
                expression_id: parameter.expression_id.0,
            })
            .collect();
        parameters.sort_unstable_by_key(|parameter| parameter.id);

        let mut tables: Vec<_> = self
            .tables
            .iter()
            .map(|(id, table)| StoredTable {
                id: id.0,
                name: table.name.clone(),
                description: table.description.clone(),
                columns: table.columns.clone(),
                rows: table
                    .rows
                    .iter()
                    .map(|row| row.iter().map(|cell| cell.0).collect())
                    .collect(),
            })
            .collect();
        tables.sort_unstable_by_key(|table| table.id);

        // Past the highest id, not the highest ever taken, so that an edit
        // undone leaves the counters as they were.
        StoredEngine {
            next_expr_id: self
                .expressions
                .keys()
                .map(|id| id.0 + 1)
                .max()
                .unwrap_or(0),
            next_param_id: self.parameters.keys().map(|id| id.0 + 1).max().unwrap_or(0),
            expressions,
            parameters,
            next_table_id: self.next_table_id,
            tables,
            variables: self.variables,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Engine {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let stored = StoredEngine::deserialize(deserializer)?;
        Engine::from_stored(stored).map_err(D::Error::custom)
    }
}

impl Engine {
    /// Rebuilds an Engine from stored data, rejecting anything that would break
    /// its invariants. Stored files may be edited by hand, so nothing is trusted.
    fn from_stored(stored: StoredEngine) -> Result<Self, String> {
        for kind in [VarKind::T, VarKind::X, VarKind::Y, VarKind::Z] {
            if !variable(&stored.variables, &kind).is_finite() {
                return Err(format!("variable `${kind}` must have a finite value"));
            }
        }

        let mut engine = Engine {
            variables: stored.variables,
            ..Engine::default()
        };

        for expression in stored.expressions {
            let id = ExpressionId(expression.id);
            if engine.expressions.contains_key(&id) {
                return Err(format!("duplicate expression id {id}"));
            }

            let source = expression.source;
            engine.expressions.insert(
                id,
                Expression {
                    parsed: create_parsed_expr(&source).map(Arc::new),
                    source,
                    parameter: expression.parameter.map(ParameterId),
                    table: expression.table.map(TableId),
                    evaluation: None,
                    variables: None,
                },
            );
        }

        let mut owned_expressions = HashSet::new();
        for parameter in stored.parameters {
            let id = ParameterId(parameter.id);
            let expression_id = ExpressionId(parameter.expression_id);

            if engine.parameters.contains_key(&id) {
                return Err(format!("duplicate parameter id {id}"));
            }
            engine
                .check_parameter_name(&parameter.name)
                .map_err(|error| format!("parameter {id} `{}`: {error}", parameter.name))?;

            let owner = engine
                .expressions
                .get(&expression_id)
                .ok_or_else(|| {
                    format!("parameter {id} refers to missing expression {expression_id}")
                })?
                .parameter;
            if owner != Some(id) || !owned_expressions.insert(expression_id) {
                return Err(format!(
                    "expression {expression_id} is not owned by parameter {id}"
                ));
            }

            engine.parameter_by_name.insert(parameter.name.clone(), id);
            engine.parameters.insert(
                id,
                Parameter {
                    name: parameter.name,
                    description: parameter.description,
                    expression_id,
                },
            );
        }

        for table in stored.tables {
            let id = TableId(table.id);
            if engine.tables.contains_key(&id) {
                return Err(format!("duplicate table id {id}"));
            }
            engine
                .check_parameter_name(&table.name)
                .map_err(|error| format!("table {id} `{}`: {error}", table.name))?;
            let cells: Vec<Vec<String>> = table
                .rows
                .iter()
                .map(|row| row.iter().map(|_| String::new()).collect())
                .collect();
            table::check_shape(&table.columns, &cells)
                .map_err(|error| format!("table `{}`: {error}", table.name))?;
            let mut rows = Vec::with_capacity(table.rows.len());
            for row in table.rows {
                let mut cells = Vec::with_capacity(row.len());
                for cell in row {
                    let cell = ExpressionId(cell);
                    let owner = engine
                        .expressions
                        .get(&cell)
                        .ok_or_else(|| format!("table {id} refers to missing expression {cell}"))?;
                    if owner.table != Some(id)
                        || owner.parameter.is_some()
                        || !owned_expressions.insert(cell)
                    {
                        return Err(format!("expression {cell} is not owned by table {id}"));
                    }
                    cells.push(cell);
                }
                rows.push(cells);
            }
            engine.table_by_name.insert(table.name.clone(), id);
            engine.tables.insert(
                id,
                Table {
                    name: table.name,
                    description: table.description,
                    columns: table.columns,
                    rows,
                },
            );
        }

        for (id, expression) in &engine.expressions {
            if let Some(parameter_id) = expression.parameter
                && !owned_expressions.contains(id)
            {
                return Err(format!(
                    "expression {id} claims missing parameter {parameter_id}"
                ));
            }
            if let Some(table_id) = expression.table
                && !owned_expressions.contains(id)
            {
                return Err(format!("expression {id} claims missing table {table_id}"));
            }
        }

        // Counters only need to stay ahead of the stored ids; repair rather than
        // reject a counter that a hand edit left behind. Bounded, so that
        // counting on cannot wrap onto a live id.
        const MAX_ID: usize = 1 << 32;
        if engine.expressions.keys().any(|id| id.0 >= MAX_ID)
            || engine.parameters.keys().any(|id| id.0 >= MAX_ID)
            || engine.tables.keys().any(|id| id.0 >= MAX_ID)
            || stored.next_expr_id > MAX_ID
            || stored.next_param_id > MAX_ID
            || stored.next_table_id > MAX_ID
        {
            return Err(format!("an expression or parameter id is above {MAX_ID}"));
        }
        let next_expr_id = engine.expressions.keys().map(|id| id.0 + 1).max();
        let next_param_id = engine.parameters.keys().map(|id| id.0 + 1).max();
        engine.next_expr_id = stored.next_expr_id.max(next_expr_id.unwrap_or(0));
        engine.next_param_id = stored.next_param_id.max(next_param_id.unwrap_or(0));
        let next_table_id = engine.tables.keys().map(|id| id.0 + 1).max();
        engine.next_table_id = stored.next_table_id.max(next_table_id.unwrap_or(0));

        engine.resolve_all();
        engine.pending = engine.expressions.keys().map(|&id| (id, None)).collect();
        engine.evaluate_pending();
        Ok(engine)
    }
}

impl Engine {
    pub const MAX_PARAMETER_DEPTH: usize = parser::MAX_AST_DEPTH;

    pub const MAX_COMPOSED_DEPTH: usize = parser::MAX_AST_DEPTH;

    pub const MAX_SIMPLIFIED_AST_NODES: usize = 65_536;

    pub fn expression(&self, id: ExpressionId) -> Option<&Expression> {
        self.expressions.get(&id)
    }

    pub fn expression_view(&self, id: ExpressionId) -> Option<ExpressionView<'_>> {
        let expression = self.expressions.get(&id)?;

        Some(ExpressionView {
            id,
            source: expression.source(),
            parameter_id: expression.parameter_id(),
            status: expression.status(),
        })
    }

    pub fn expression_views(
        &self,
        ids: impl IntoIterator<Item = ExpressionId>,
    ) -> Result<Vec<ExpressionView<'_>>, ExpressionLookupError> {
        ids.into_iter()
            .map(|id| {
                self.expression_view(id)
                    .ok_or(ExpressionLookupError { expression_id: id })
            })
            .collect()
    }

    pub fn expressions(&self) -> impl Iterator<Item = (ExpressionId, &Expression)> {
        self.expressions
            .iter()
            .map(|(&id, expression)| (id, expression))
    }

    pub fn parameter(&self, id: ParameterId) -> Option<&Parameter> {
        self.parameters.get(&id)
    }

    pub fn parameter_view(&self, id: ParameterId) -> Option<ParameterView<'_>> {
        let parameter = self.parameters.get(&id)?;
        let expression = self
            .expressions
            .get(&parameter.expression_id)
            .expect("parameter expression disappeared");

        Some(ParameterView {
            id,
            name: parameter.name(),
            description: parameter.description(),
            expression_id: parameter.expression_id(),
            expression_source: expression.source(),
            status: expression.status(),
        })
    }

    pub fn parameter_views(&self) -> Vec<ParameterView<'_>> {
        let mut ids: Vec<_> = self.parameters.keys().copied().collect();
        ids.sort_unstable();
        ids.into_iter()
            .map(|id| {
                self.parameter_view(id)
                    .expect("parameter disappeared while creating its view")
            })
            .collect()
    }

    pub fn parameters(&self) -> impl Iterator<Item = (ParameterId, &Parameter)> {
        self.parameters
            .iter()
            .map(|(&id, parameter)| (id, parameter))
    }

    pub fn parameter_id(&self, name: &str) -> Option<ParameterId> {
        self.parameter_by_name.get(name).copied()
    }

    pub fn variables(&self) -> &Variables {
        &self.variables
    }

    pub fn set_variable(&mut self, kind: VarKind, value: Real) -> Result<ChangeSet, EngineError> {
        if !value.is_finite() {
            return Err(EngineError::NonFiniteVariable(kind));
        }

        let old_value = variable(&self.variables, &kind);

        if old_value.to_bits() == value.to_bits() {
            return Ok(ChangeSet::default());
        }

        match kind {
            VarKind::T => self.variables.t = value,
            VarKind::X => self.variables.x = value,
            VarKind::Y => self.variables.y = value,
            VarKind::Z => self.variables.z = value,
            VarKind::U => self.variables.u = value,
            VarKind::I | VarKind::J | VarKind::K | VarKind::N | VarKind::M => {
                if value < 0.0 || value.fract() != 0.0 || value > u32::MAX as Real {
                    return Err(EngineError::NonFiniteVariable(kind));
                }
                let index = value as u32;
                let copy = &mut self.variables.copy;
                match kind {
                    VarKind::I => copy.i = index,
                    VarKind::J => copy.j = index,
                    VarKind::K => copy.k = index,
                    VarKind::M => copy.m = index,
                    _ => copy.n = index,
                }
            }
        }

        let affected_expressions: Vec<ExpressionId> = self
            .expressions
            .iter()
            .filter_map(|(&id, expression)| {
                let parsed = expression.parsed.as_ref().ok()?;

                depends_on_variable(&parsed.ast_root, &kind).then_some(id)
            })
            .collect();

        Ok(self.finish_changes(
            ChangeSet::default(),
            affected_expressions,
            std::iter::empty(),
        ))
    }

    pub fn create_parameter(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        expression: impl Into<String>,
    ) -> Result<(ParameterId, ChangeSet), EngineError> {
        let name = name.into();
        self.check_parameter_name(&name)?;

        let parameters = &self.parameters;
        let id = ParameterId(lowest_free(&mut self.low_param_id, |id| {
            parameters.contains_key(&ParameterId(id))
        }));
        self.next_param_id = self.next_param_id.max(id.0 + 1);

        let expression_id = self.create_expression_internal(expression.into(), Some(id));

        self.parameters.insert(
            id,
            Parameter {
                name: name.clone(),
                description: description.into(),
                expression_id,
            },
        );

        self.parameter_by_name.insert(name, id);

        self.resolve_all();

        let changes = ChangeSet {
            created_expressions: vec![expression_id],
            created_parameters: vec![id],
            ..ChangeSet::default()
        };
        let changes = self.finish_changes(changes, [expression_id], [id]);

        Ok((id, changes))
    }

    pub fn delete_parameter(&mut self, id: ParameterId) -> Result<ChangeSet, EngineError> {
        let parameter = self
            .parameters
            .remove(&id)
            .ok_or(EngineError::InvalidParameterId)?;

        self.parameter_by_name.remove(&parameter.name);

        self.expressions
            .remove(&parameter.expression_id)
            .expect("parameter expression disappeared");
        self.low_param_id = self.low_param_id.min(id.0);
        self.low_expr_id = self.low_expr_id.min(parameter.expression_id.0);

        let changes = ChangeSet {
            deleted_expressions: vec![parameter.expression_id],
            deleted_parameters: vec![id],
            ..ChangeSet::default()
        };
        let changes = self.finish_changes(changes, [], [id]);
        self.resolve_all();

        Ok(changes)
    }

    /// The expressions that reference parameter `id`, parameters' included.
    pub fn references_to(&self, id: ParameterId) -> Vec<ExpressionId> {
        self.expressions
            .iter()
            .filter(|(_, expression)| {
                expression.parsed.as_ref().is_ok_and(|parsed| {
                    parsed
                        .references
                        .iter()
                        .any(|reference| reference.target == Some(id))
                })
            })
            .map(|(&expression_id, _)| expression_id)
            .collect()
    }

    /// Puts parameter `id`'s value in place of every reference to it, then
    /// deletes it: the expressions keep their values. A parameter is a
    /// plain number, which each field reads in its own unit, so its value
    /// in place means the same. One that varies with `$i` and the like puts
    /// its expression in place instead, in parentheses. Returns each rewritten expression with its
    /// source before and after.
    #[allow(clippy::type_complexity)]
    pub fn inline_parameter(
        &mut self,
        id: ParameterId,
    ) -> Result<(ChangeSet, Vec<(ExpressionId, String, String)>), EngineError> {
        let parameter = self
            .parameters
            .get(&id)
            .ok_or(EngineError::InvalidParameterId)?;
        let expression = self
            .expressions
            .get(&parameter.expression_id)
            .ok_or(EngineError::InvalidExpressionId)?;
        let text = match expression.status() {
            // Shortest text that reads back as the same number; a negative
            // one in parentheses, so `2*w` stays a product.
            ExpressionStatus::Value(value) if value.is_finite() && value < 0.0 => {
                format!("({value})")
            }
            ExpressionStatus::Value(value) if value.is_finite() => format!("{value}"),
            // One value per copy: its expression keeps them.
            ExpressionStatus::Varying { .. } => format!("({})", expression.source.trim()),
            _ => return Err(EngineError::NoValueToInline(parameter.name.clone())),
        };

        let mut updated = Vec::new();
        let mut rewritten = Vec::new();
        for expression_id in self.references_to(id) {
            let expression = self
                .expressions
                .get_mut(&expression_id)
                .expect("a referencing expression exists");
            let before = expression.source.clone();
            let mut spans: Vec<Span> = expression
                .parsed
                .as_ref()
                .expect("a referencing expression parses")
                .references
                .iter()
                .filter_map(|reference| (reference.target == Some(id)).then_some(reference.span))
                .collect();
            spans.sort_by_key(|span| std::cmp::Reverse(span.start));
            for span in spans {
                expression.source.replace_range(span.start..span.end, &text);
            }
            expression.parsed = create_parsed_expr(&expression.source).map(Arc::new);
            rewritten.push((expression_id, before, expression.source.clone()));
            updated.push(expression_id);
        }

        self.resolve_all();
        let rewrites = ChangeSet {
            updated_expressions: updated.clone(),
            ..ChangeSet::default()
        };
        let mut changes = self.finish_changes(rewrites, updated, []);
        changes.merge(self.delete_parameter(id)?);
        Ok((changes, rewritten))
    }

    pub fn set_parameter_name(
        &mut self,
        id: ParameterId,
        new_name: impl Into<String>,
    ) -> Result<ChangeSet, EngineError> {
        let new_name = new_name.into();
        let old_name = self
            .parameters
            .get(&id)
            .ok_or(EngineError::InvalidParameterId)?
            .name
            .clone();

        if old_name == new_name {
            return Ok(ChangeSet::default());
        }

        self.check_parameter_name(&new_name)?;

        let mut rewrites: Vec<(ExpressionId, Vec<Span>)> = Vec::new();

        for (&expression_id, expression) in &self.expressions {
            let Ok(parsed) = &expression.parsed else {
                continue;
            };

            let spans: Vec<Span> = parsed
                .references
                .iter()
                .filter_map(|reference| (reference.target == Some(id)).then_some(reference.span))
                .collect();

            if !spans.is_empty() {
                rewrites.push((expression_id, spans));
            }
        }

        for (expression_id, spans) in &mut rewrites {
            spans.sort_by_key(|span| std::cmp::Reverse(span.start));

            let expression = self
                .expressions
                .get_mut(expression_id)
                .expect("expression disappeared during parameter rename");

            for span in spans {
                expression
                    .source
                    .replace_range(span.start..span.end, &new_name);
            }
        }

        self.parameters
            .get_mut(&id)
            .expect("parameter disappeared during parameter rename")
            .name = new_name.clone();

        self.parameter_by_name.remove(&old_name);
        self.parameter_by_name.insert(new_name, id);

        for (expression_id, _) in &rewrites {
            let parsed = {
                let expression = self
                    .expressions
                    .get(expression_id)
                    .expect("expression disappeared during parameter rename");

                create_parsed_expr(&expression.source).map(Arc::new)
            };

            self.expressions
                .get_mut(expression_id)
                .expect("expression disappeared during parameter rename")
                .parsed = parsed;
        }

        self.resolve_all();

        let changes = ChangeSet {
            updated_expressions: rewrites
                .iter()
                .map(|(expression_id, _)| *expression_id)
                .collect(),
            updated_parameters: vec![id],
            ..ChangeSet::default()
        };

        Ok(self.finish_changes(changes, [], [id]))
    }

    pub fn set_parameter_expression(
        &mut self,
        id: ParameterId,
        source: impl Into<String>,
    ) -> Result<ChangeSet, EngineError> {
        let expression_id = self
            .parameters
            .get(&id)
            .ok_or(EngineError::InvalidParameterId)?
            .expression_id;

        self.set_expression(expression_id, source)
    }

    pub fn set_parameter_description(
        &mut self,
        id: ParameterId,
        description: impl Into<String>,
    ) -> Result<ChangeSet, EngineError> {
        let description = description.into();
        let param = self
            .parameters
            .get_mut(&id)
            .ok_or(EngineError::InvalidParameterId)?;

        if param.description == description {
            return Ok(ChangeSet::default());
        }

        param.description = description;
        Ok(ChangeSet {
            updated_parameters: vec![id],
            ..ChangeSet::default()
        })
    }

    pub fn set_expression(
        &mut self,
        id: ExpressionId,
        source: impl Into<String>,
    ) -> Result<ChangeSet, EngineError> {
        let source = source.into();
        {
            let expression = self
                .expressions
                .get(&id)
                .ok_or(EngineError::InvalidExpressionId)?;

            if expression.source == source {
                return Ok(ChangeSet::default());
            }
        }

        let parsed = self.parse_resolved(&source);

        let expression = self
            .expressions
            .get_mut(&id)
            .expect("expression disappeared");

        expression.source = source;
        expression.parsed = parsed;

        let changes = ChangeSet {
            updated_expressions: vec![id],
            ..ChangeSet::default()
        };

        Ok(self.finish_changes(changes, [id], []))
    }

    pub fn create_expression(&mut self, source: impl Into<String>) -> (ExpressionId, ChangeSet) {
        let id = self.create_expression_internal(source.into(), None);
        let changes = ChangeSet {
            created_expressions: vec![id],
            ..ChangeSet::default()
        };
        let changes = self.finish_changes(changes, [id], []);

        (id, changes)
    }

    fn create_expression_internal(
        &mut self,
        source: String,
        parameter: Option<ParameterId>,
    ) -> ExpressionId {
        let expressions = &self.expressions;
        let id = ExpressionId(lowest_free(&mut self.low_expr_id, |id| {
            expressions.contains_key(&ExpressionId(id))
        }));
        self.next_expr_id = self.next_expr_id.max(id.0 + 1);

        let parsed = self.parse_resolved(&source);

        self.expressions.insert(
            id,
            Expression {
                source,
                parsed,
                parameter,
                table: None,
                evaluation: None,
                variables: None,
            },
        );

        id
    }

    pub fn delete_expression(&mut self, id: ExpressionId) -> Result<ChangeSet, EngineError> {
        let expression = self
            .expressions
            .get(&id)
            .ok_or(EngineError::InvalidExpressionId)?;

        if expression.parameter.is_some() {
            return Err(EngineError::ExpressionOwnedByParameter);
        }
        if expression.table.is_some() {
            return Err(EngineError::ExpressionOwnedByTable);
        }

        self.expressions
            .remove(&id)
            .expect("expression disappeared");
        self.low_expr_id = self.low_expr_id.min(id.0);
        self.pending.remove(&id);

        Ok(ChangeSet {
            deleted_expressions: vec![id],
            ..ChangeSet::default()
        })
    }

    fn check_parameter_name(&self, name: &str) -> Result<(), EngineError> {
        if name.is_empty() {
            return Err(EngineError::EmptyName);
        }

        if !matches!(
            lex(name).map_err(|_| EngineError::InvalidName)?.as_slice(),
            [token] if token.kind == TokenKind::Ident
        ) {
            return Err(EngineError::InvalidName);
        }

        if name.parse::<BuiltinConst>().is_ok() {
            return Err(EngineError::ReservedName);
        }

        if self.parameter_by_name.contains_key(name) || self.table_by_name.contains_key(name) {
            return Err(EngineError::NameAlreadyExists);
        }

        Ok(())
    }

    fn parse_resolved(&self, source: &str) -> Result<Arc<ParsedExpression>, ExpressionError> {
        let mut parsed = create_parsed_expr(source)?;
        resolve_references(
            &parsed.ast_root,
            &self.parameter_by_name,
            &mut parsed.references,
        );
        Ok(Arc::new(parsed))
    }

    fn resolve_all(&mut self) {
        for expression in self.expressions.values_mut() {
            let Ok(parsed) = &mut expression.parsed else {
                continue;
            };

            let parsed = Arc::make_mut(parsed);
            parsed.references.clear();
            resolve_references(
                &parsed.ast_root,
                &self.parameter_by_name,
                &mut parsed.references,
            );
        }
    }
}

fn create_parsed_expr(source: &str) -> Result<ParsedExpression, ExpressionError> {
    let ast_root = parse_expression(source)?;

    Ok(ParsedExpression {
        ast_root,
        references: vec![],
    })
}

fn resolve_references(
    node: &AstNode,
    parameters: &HashMap<String, ParameterId>,
    out: &mut Vec<ParameterReference>,
) {
    match node {
        AstNode::Atom(Atom::Param { name, span }) => {
            out.push(ParameterReference {
                span: *span,
                name: name.clone(),
                target: parameters.get(name).copied(),
            });
        }

        AstNode::Atom(_) => {}

        AstNode::BinOp { left, right, .. } => {
            resolve_references(left, parameters, out);
            resolve_references(right, parameters, out);
        }

        AstNode::UnaryOp { node, .. } => {
            resolve_references(node, parameters, out);
        }

        AstNode::Function { arguments, .. } => {
            for argument in arguments {
                resolve_references(argument, parameters, out);
            }
        }

        AstNode::Lookup(lookup) => resolve_references(&lookup.argument, parameters, out),
    }
}

fn variable(vars: &Variables, kind: &VarKind) -> Real {
    match kind {
        VarKind::T => vars.t,
        VarKind::X => vars.x,
        VarKind::Y => vars.y,
        VarKind::Z => vars.z,
        VarKind::U => vars.u,
        kind => vars.copy.get(*kind).expect("a copy index") as Real,
    }
}

fn depends_on_variable(node: &AstNode, kind: &VarKind) -> bool {
    match node {
        AstNode::Atom(Atom::Var(node_kind)) => node_kind == kind,
        AstNode::Atom(_) => false,
        AstNode::UnaryOp { node, .. } => depends_on_variable(node, kind),
        AstNode::Function { arguments, .. } => arguments
            .iter()
            .any(|argument| depends_on_variable(argument, kind)),
        AstNode::BinOp { left, right, .. } => {
            depends_on_variable(left, kind) || depends_on_variable(right, kind)
        }
        AstNode::Lookup(lookup) => depends_on_variable(&lookup.argument, kind),
    }
}
