//! Editable expression and parameter graph for interactive application workflows.
//!
//! Mutations return a [`Transaction`] describing their observable effects. An
//! invalidating transaction should be passed once, by value, to
//! [`Engine::reevaluate`] before another invalidating mutation. The Engine
//! rejects foreign, stale, and out-of-order transactions instead of attributing
//! results to the wrong edit. [`Engine::eval_all`] can be used at any time to
//! establish the current graph as a fresh evaluation baseline, intentionally
//! abandoning comparisons held by outstanding transactions.

use crate::{
    ExpressionId, ParameterId, ParameterReference, Real, Span, Variables,
    ast::{AstNode, Atom, BuiltinConst, VarKind},
    lexer::{TokenKind, lex},
    parser::parse_expression,
};
pub use crate::{numeric::NumericalError, parser::ExpressionError};
use std::{collections::HashMap, sync::Arc};

mod dependency;
mod evaluation;
#[cfg(test)]
mod tests;
mod transaction;

/// An editable source expression together with its parsed form and cached result.
#[derive(Debug)]
pub struct Expression {
    source: String,
    parsed: Result<ParsedExpression, ExpressionError>,
    parameter: Option<ParameterId>,
    evaluation: Option<Result<Real, EvaluationError>>,
}

/// The current editing or evaluation state of an expression.
#[derive(Debug)]
pub enum ExpressionStatus<'a> {
    /// The source text could not be parsed.
    SyntaxError(&'a ExpressionError),
    /// One or more referenced parameter names are unresolved.
    UnresolvedParameters(Vec<&'a str>),
    /// The expression has no cached evaluation yet.
    Unevaluated,
    /// The expression evaluated successfully to this finite value.
    Value(Real),
    /// Parameter evaluation encountered the reported dependency cycle.
    CircularDependency(&'a [ParameterId]),
    /// Evaluation produced the reported invalid numerical operation.
    NumericalError(&'a NumericalError),
    /// A referenced expression is invalid.
    InvalidEvaluation,
}

/// Read-only UI representation of one Engine expression.
#[derive(Debug)]
pub struct ExpressionView<'a> {
    /// Stable Engine expression ID.
    pub id: ExpressionId,
    /// Original expression source preserved for editing.
    pub source: &'a str,
    /// Owning parameter, when this is a parameter definition.
    pub parameter_id: Option<ParameterId>,
    /// Current syntax, binding, or cached evaluation state.
    pub status: ExpressionStatus<'a>,
}

/// Read-only UI representation of one Engine parameter and its definition.
#[derive(Debug)]
pub struct ParameterView<'a> {
    /// Stable Engine parameter ID.
    pub id: ParameterId,
    /// Parameter name used by expression references.
    pub name: &'a str,
    /// User-facing parameter description.
    pub description: &'a str,
    /// ID of the expression defining this parameter.
    pub expression_id: ExpressionId,
    /// Original source of the defining expression.
    pub expression_source: &'a str,
    /// Current syntax, binding, or cached evaluation state of the definition.
    pub status: ExpressionStatus<'a>,
}

/// Error returned when a requested expression view does not exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("expression {expression_id} does not exist")]
pub struct ExpressionLookupError {
    /// Missing Engine expression ID.
    pub expression_id: ExpressionId,
}

impl Expression {
    /// Returns the source text preserved for editing.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Returns the parsed expression or its syntax error.
    pub fn parsed(&self) -> Result<&ParsedExpression, &ExpressionError> {
        self.parsed.as_ref()
    }

    /// Returns the owning parameter ID, if this is a parameter expression.
    pub fn parameter_id(&self) -> Option<ParameterId> {
        self.parameter
    }

    /// Returns the cached value or evaluation error, if evaluated.
    pub fn evaluation(&self) -> Option<Result<Real, &EvaluationError>> {
        self.evaluation
            .as_ref()
            .map(|result| result.as_ref().map(|value| *value))
    }

    /// Returns a unified view of the expression's editing and evaluation state.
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
            Some(Ok(value)) => ExpressionStatus::Value(*value),
            Some(Err(EvaluationError::UnresolvedParameters(names))) => {
                ExpressionStatus::UnresolvedParameters(names.iter().map(String::as_str).collect())
            }
            Some(Err(EvaluationError::CircularDependency(cycle))) => {
                ExpressionStatus::CircularDependency(cycle)
            }
            Some(Err(EvaluationError::Numerical(error))) => ExpressionStatus::NumericalError(error),
            Some(Err(
                EvaluationError::ParameterDepthExceeded { .. }
                | EvaluationError::ComposedDepthExceeded { .. },
            )) => unreachable!("context-dependent depth errors are never cached"),
            Some(Err(EvaluationError::InvalidExpression)) => ExpressionStatus::InvalidEvaluation,
        }
    }
}

/// A valid expression AST and its resolved or unresolved parameter references.
#[derive(Debug, Clone)]
pub struct ParsedExpression {
    ast_root: AstNode,
    references: Vec<ParameterReference>,
}

impl ParsedExpression {
    /// Returns the root of the parsed AST.
    pub fn ast_root(&self) -> &AstNode {
        &self.ast_root
    }

    /// Returns parameter references in source traversal order.
    pub fn references(&self) -> &[ParameterReference] {
        &self.references
    }
}

/// Records which independent simulation variables an expression depends on.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct VariableDependencies {
    /// Whether the expression transitively depends on `$t`.
    pub time: bool,
    /// Whether the expression transitively depends on `$x`.
    pub x: bool,
    /// Whether the expression transitively depends on `$y`.
    pub y: bool,
    /// Whether the expression transitively depends on `$z`.
    pub z: bool,
}

impl VariableDependencies {
    /// Returns whether the expression is independent of all variables.
    pub fn is_constant(self) -> bool {
        !self.time && !self.x && !self.y && !self.z
    }

    /// Collapses the individual variable flags into a runtime dependency class.
    pub fn class(self) -> DependencyClass {
        match (self.time, self.x || self.y || self.z) {
            (false, false) => DependencyClass::Constant,
            (true, false) => DependencyClass::Time,
            (false, true) => DependencyClass::Space,
            (true, true) => DependencyClass::SpaceTime,
        }
    }

    fn insert(&mut self, kind: VarKind) {
        match kind {
            VarKind::T => self.time = true,
            VarKind::X => self.x = true,
            VarKind::Y => self.y = true,
            VarKind::Z => self.z = true,
        }
    }
}

/// Classifies when an expression must be reevaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DependencyClass {
    /// Independent of time and coordinates.
    Constant,
    /// Dependent on time only.
    Time,
    /// Dependent on one or more spatial coordinates only.
    Space,
    /// Dependent on both time and spatial coordinates.
    SpaceTime,
}

/// The transitive variable and parameter dependencies of one expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpressionDependencies {
    /// Independent variables used directly or through parameters.
    pub variables: VariableDependencies,
    /// Referenced parameter IDs, including transitive references, sorted by ID.
    pub parameters: Vec<ParameterId>,
}

impl ExpressionDependencies {
    /// Returns the runtime dependency class derived from the variable flags.
    pub fn class(&self) -> DependencyClass {
        self.variables.class()
    }
}

/// An error found while analyzing an expression's dependency graph.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DependencyError {
    /// The expression or a transitive parameter expression is syntactically invalid.
    #[error("invalid expression")]
    InvalidExpression,

    /// The expression contains parameter names that are not defined.
    #[error("unresolved parameters: {0:?}")]
    UnresolvedParameters(Vec<String>),

    /// The expression's parameters contain the reported dependency cycle.
    #[error("circular dependency: {0:?}")]
    CircularDependency(Vec<ParameterId>),

    /// Transitive parameter traversal exceeded the supported depth.
    #[error("parameter dependency depth exceeds the limit of {limit}")]
    ParameterDepthExceeded {
        /// Maximum supported number of simultaneously active parameters.
        limit: usize,
    },

    /// Expanded parameter substitution exceeded the supported AST budget.
    #[error("expanded expression exceeds the complexity limit of {limit} AST nodes")]
    ComplexityLimitExceeded {
        /// Maximum AST allocation budget for one expanded expression.
        limit: usize,
    },

    /// Nested AST and parameter expansion exceeded the shared call-depth limit.
    #[error("composed expression depth exceeds the limit of {limit}")]
    ComposedDepthExceeded {
        /// Maximum supported combined traversal depth.
        limit: usize,
    },
}

/// An error returned by an [`Engine`] operation.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// The requested expression ID is not present in the engine.
    #[error("invalid expression id")]
    InvalidExpressionId,

    /// A parameter-owned expression must be deleted through its parameter.
    #[error("cannot delete an expression owned by a parameter")]
    ExpressionOwnedByParameter,

    /// The requested parameter ID is not present in the engine.
    #[error("invalid parameter id")]
    InvalidParameterId,

    /// Another parameter already uses the requested name.
    #[error("name already exists")]
    NameAlreadyExists,

    /// Parameter names cannot be empty.
    #[error("empty name")]
    EmptyName,

    /// The requested parameter name is not a valid identifier.
    #[error("invalid name")]
    InvalidName,

    /// The requested parameter name is reserved by the expression language.
    #[error("name is reserved")]
    ReservedName,

    /// A simulation variable was assigned a non-finite value.
    #[error("variable `${0}` must have a finite value")]
    NonFiniteVariable(VarKind),

    /// Interactive expression evaluation failed.
    #[error(transparent)]
    Evaluation(#[from] EvaluationError),

    /// Dependency analysis failed.
    #[error(transparent)]
    Dependency(#[from] DependencyError),

    /// Simplification encountered an invalid numerical operation.
    #[error(transparent)]
    Numerical(#[from] NumericalError),
}

/// An error produced while interactively evaluating an expression.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EvaluationError {
    /// The expression contains parameter names that are not defined.
    #[error("unresolved parameters: {0:?}")]
    UnresolvedParameters(Vec<String>),

    /// Parameter evaluation encountered the reported dependency cycle.
    #[error("circular dependency: {0:?}")]
    CircularDependency(Vec<ParameterId>),

    /// Transitive parameter evaluation exceeded the supported depth.
    #[error("parameter evaluation depth exceeds the limit of {limit}")]
    ParameterDepthExceeded {
        /// Maximum supported number of simultaneously active parameters.
        limit: usize,
    },

    /// Nested AST and parameter evaluation exceeded the shared call-depth limit.
    #[error("composed evaluation depth exceeds the limit of {limit}")]
    ComposedDepthExceeded {
        /// Maximum supported combined traversal depth.
        limit: usize,
    },

    /// The expression or a referenced parameter expression is invalid.
    #[error("invalid expression")]
    InvalidExpression,

    /// Evaluation encountered an invalid numerical operation.
    #[error(transparent)]
    Numerical(#[from] NumericalError),
}

/// A named parameter backed by an editable expression.
#[derive(Debug)]
pub struct Parameter {
    name: String,
    description: String,
    expression_id: ExpressionId,
}

impl Parameter {
    /// Returns the parameter name used by expression references.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the user-facing parameter description.
    pub fn description(&self) -> &str {
        &self.description
    }

    /// Returns the expression that defines this parameter.
    pub fn expression_id(&self) -> ExpressionId {
        self.expression_id
    }
}

/// Describes the observable effects of one engine mutation.
///
/// `updated_*` contains objects edited directly by the operation. `invalidated_*`
/// contains objects that now require evaluation, including newly created objects
/// and transitive dependants whose cached results were cleared. A created ID can
/// therefore appear in both a `created_*` and an `invalidated_*` list.
///
/// A transaction with invalidated expressions is bound to its originating
/// [`Engine`] and evaluation revision. Pass it once, by value, to
/// [`Engine::reevaluate`] before another invalidating mutation. Transactions
/// without invalidated expressions may also be passed to `reevaluate`; they are
/// harmless and produce an empty report.
#[derive(Debug, Default)]
pub struct Transaction {
    created_expressions: Vec<ExpressionId>,
    created_parameters: Vec<ParameterId>,
    updated_expressions: Vec<ExpressionId>,
    updated_parameters: Vec<ParameterId>,
    invalidated_expressions: Vec<ExpressionId>,
    invalidated_parameters: Vec<ParameterId>,
    deleted_expressions: Vec<ExpressionId>,
    deleted_parameters: Vec<ParameterId>,
    previous_evaluations: Vec<(ExpressionId, Result<Real, EvaluationError>)>,
    engine_identity: Option<Arc<()>>,
    evaluation_revision: u64,
}

/// A structured result from evaluating one Engine expression.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionEvaluation {
    /// Expression that was evaluated.
    pub expression_id: ExpressionId,
    /// Finite value or evaluation diagnostic produced for the expression.
    pub result: Result<Real, EvaluationError>,
}

/// A cached expression result that changed after reevaluation.
#[derive(Debug, Clone, PartialEq)]
pub struct EvaluationChange {
    /// The expression whose result changed.
    pub expression_id: ExpressionId,
    /// The cached result before the mutation.
    pub previous: Result<Real, EvaluationError>,
    /// The result after reevaluation.
    pub current: Result<Real, EvaluationError>,
}

/// The results of reevaluating expressions invalidated by a transaction.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct EvaluationReport {
    /// Results for existing invalidated expressions, sorted by expression ID.
    ///
    /// This includes expressions without a previous cached result and contextual
    /// depth failures which deliberately are not cached.
    pub evaluations: Vec<ExpressionEvaluation>,
    /// Expressions whose new result differs from their previous cached result.
    pub changes: Vec<EvaluationChange>,
}

/// Failure to associate an evaluation transaction with the current Engine state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ReevaluationError {
    /// The transaction was produced by another Engine instance.
    #[error("the transaction belongs to another expression engine")]
    ForeignTransaction,

    /// A newer invalidating mutation has already changed the Engine.
    #[error(
        "stale evaluation transaction revision {transaction_revision}; current revision is {current_revision}"
    )]
    StaleTransaction {
        /// Revision recorded by the stale transaction.
        transaction_revision: u64,
        /// Latest invalidating revision in the Engine.
        current_revision: u64,
    },

    /// This revision has already been established as the current baseline.
    #[error("evaluation transaction revision {revision} was already evaluated")]
    AlreadyEvaluated {
        /// Revision previously evaluated or established as a baseline.
        revision: u64,
    },

    /// One or more earlier invalidating transactions were not reevaluated.
    ///
    /// Before returning this error, the Engine evaluates all currently
    /// unevaluated expressions and establishes the received revision as a fresh
    /// baseline, so later mutations can be processed normally.
    #[error(
        "evaluation transaction revision {transaction_revision} skipped the expected revision {expected_revision}; the current graph was evaluated as a new baseline"
    )]
    SkippedTransactions {
        /// Next revision which should have been reevaluated.
        expected_revision: u64,
        /// Latest transaction revision received instead.
        transaction_revision: u64,
    },
}

/// The editable expression and parameter graph used for interactive workflows.
#[derive(Debug, Default)]
pub struct Engine {
    next_expr_id: usize,
    next_param_id: usize,
    expressions: HashMap<ExpressionId, Expression>,
    parameters: HashMap<ParameterId, Parameter>,
    parameter_by_name: HashMap<String, ParameterId>,
    variables: Variables,
    evaluation_identity: Arc<()>,
    evaluation_revision: u64,
    settled_evaluation_revision: u64,
}

impl Engine {
    /// Maximum number of simultaneously active parameters during dependency
    /// analysis and interactive evaluation.
    pub const MAX_PARAMETER_DEPTH: usize = crate::parser::MAX_AST_DEPTH;

    /// Maximum combined AST and parameter-call depth during Engine expansion
    /// and interactive evaluation.
    pub const MAX_COMPOSED_DEPTH: usize = crate::parser::MAX_AST_DEPTH;

    /// Maximum AST allocation budget used while expanding one simplified
    /// expression, including memoized dynamic parameter subtrees.
    pub const MAX_SIMPLIFIED_AST_NODES: usize = 65_536;

    /// Returns an expression by ID.
    pub fn expression(&self, id: ExpressionId) -> Option<&Expression> {
        self.expressions.get(&id)
    }

    /// Returns a read-only expression view by ID.
    pub fn expression_view(&self, id: ExpressionId) -> Option<ExpressionView<'_>> {
        let expression = self.expressions.get(&id)?;

        Some(ExpressionView {
            id,
            source: expression.source(),
            parameter_id: expression.parameter_id(),
            status: expression.status(),
        })
    }

    /// Returns expression views in the requested ID order, preserving duplicates.
    ///
    /// # Errors
    ///
    /// Returns [`ExpressionLookupError`] for the first ID not owned by this Engine.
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

    /// Iterates over all expressions in unspecified order.
    pub fn expressions(&self) -> impl Iterator<Item = (ExpressionId, &Expression)> {
        self.expressions
            .iter()
            .map(|(&id, expression)| (id, expression))
    }

    /// Returns a parameter by ID.
    pub fn parameter(&self, id: ParameterId) -> Option<&Parameter> {
        self.parameters.get(&id)
    }

    /// Returns a read-only parameter view together with its defining expression.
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

    /// Returns all parameter views sorted by parameter ID.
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

    /// Iterates over all parameters in unspecified order.
    pub fn parameters(&self) -> impl Iterator<Item = (ParameterId, &Parameter)> {
        self.parameters
            .iter()
            .map(|(&id, parameter)| (id, parameter))
    }

    /// Looks up a parameter ID by its exact name.
    pub fn parameter_id(&self, name: &str) -> Option<ParameterId> {
        self.parameter_by_name.get(name).copied()
    }

    /// Returns the variables used for interactive evaluation.
    pub fn variables(&self) -> &Variables {
        &self.variables
    }

    /// Sets one interactive variable and invalidates its transitive dependants.
    pub fn set_variable(&mut self, kind: VarKind, value: Real) -> Result<Transaction, EngineError> {
        if !value.is_finite() {
            return Err(EngineError::NonFiniteVariable(kind));
        }

        let old_value = variable(&self.variables, &kind);

        if old_value.to_bits() == value.to_bits() {
            return Ok(Transaction::default());
        }

        match kind {
            VarKind::T => self.variables.t = value,
            VarKind::X => self.variables.x = value,
            VarKind::Y => self.variables.y = value,
            VarKind::Z => self.variables.z = value,
        }

        let affected_expressions: Vec<ExpressionId> = self
            .expressions
            .iter()
            .filter_map(|(&id, expression)| {
                let parsed = expression.parsed.as_ref().ok()?;

                depends_on_variable(&parsed.ast_root, &kind).then_some(id)
            })
            .collect();

        Ok(self.finish_transaction(
            Transaction::default(),
            affected_expressions,
            std::iter::empty(),
        ))
    }

    /// Creates a named parameter and its owned defining expression.
    pub fn create_parameter(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        expression: impl Into<String>,
    ) -> Result<(ParameterId, Transaction), EngineError> {
        let name = name.into();
        self.check_parameter_name(&name)?;

        let id = ParameterId(self.next_param_id);
        self.next_param_id += 1;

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

        let transaction = Transaction {
            created_expressions: vec![expression_id],
            created_parameters: vec![id],
            ..Transaction::default()
        };
        let transaction = self.finish_transaction(transaction, [expression_id], [id]);

        Ok((id, transaction))
    }

    /// Deletes a parameter and its owned expression.
    pub fn delete_parameter(&mut self, id: ParameterId) -> Result<Transaction, EngineError> {
        let parameter = self
            .parameters
            .remove(&id)
            .ok_or(EngineError::InvalidParameterId)?;

        self.parameter_by_name.remove(&parameter.name);

        self.expressions
            .remove(&parameter.expression_id)
            .expect("parameter expression disappeared");

        let transaction = Transaction {
            deleted_expressions: vec![parameter.expression_id],
            deleted_parameters: vec![id],
            ..Transaction::default()
        };
        let transaction = self.finish_transaction(transaction, [], [id]);
        self.resolve_all();

        Ok(transaction)
    }

    /// Renames a parameter and rewrites references currently resolved to it.
    pub fn set_parameter_name(
        &mut self,
        id: ParameterId,
        new_name: impl Into<String>,
    ) -> Result<Transaction, EngineError> {
        let new_name = new_name.into();
        let old_name = self
            .parameters
            .get(&id)
            .ok_or(EngineError::InvalidParameterId)?
            .name
            .clone();

        if old_name == new_name {
            return Ok(Transaction::default());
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

                create_parsed_expr(&expression.source)
            };

            self.expressions
                .get_mut(expression_id)
                .expect("expression disappeared during parameter rename")
                .parsed = parsed;
        }

        self.resolve_all();

        let transaction = Transaction {
            updated_expressions: rewrites
                .iter()
                .map(|(expression_id, _)| *expression_id)
                .collect(),
            updated_parameters: vec![id],
            ..Transaction::default()
        };

        Ok(self.finish_transaction(transaction, [], [id]))
    }

    /// Replaces the source of a parameter's defining expression.
    pub fn set_parameter_expression(
        &mut self,
        id: ParameterId,
        source: impl Into<String>,
    ) -> Result<Transaction, EngineError> {
        let expression_id = self
            .parameters
            .get(&id)
            .ok_or(EngineError::InvalidParameterId)?
            .expression_id;

        self.set_expression(expression_id, source)
    }

    /// Replaces a parameter's user-facing description.
    pub fn set_parameter_description(
        &mut self,
        id: ParameterId,
        description: impl Into<String>,
    ) -> Result<Transaction, EngineError> {
        let description = description.into();
        let param = self
            .parameters
            .get_mut(&id)
            .ok_or(EngineError::InvalidParameterId)?;

        if param.description == description {
            return Ok(Transaction::default());
        }

        param.description = description;
        Ok(Transaction {
            updated_parameters: vec![id],
            ..Transaction::default()
        })
    }

    /// Replaces an expression's source while preserving invalid text for editing.
    pub fn set_expression(
        &mut self,
        id: ExpressionId,
        source: impl Into<String>,
    ) -> Result<Transaction, EngineError> {
        let source = source.into();
        {
            let expression = self
                .expressions
                .get(&id)
                .ok_or(EngineError::InvalidExpressionId)?;

            if expression.source == source {
                return Ok(Transaction::default());
            }
        }

        let mut parsed = create_parsed_expr(&source);

        if let Ok(parsed) = &mut parsed {
            resolve_references(
                &parsed.ast_root,
                &self.parameter_by_name,
                &mut parsed.references,
            );
        }

        let expression = self
            .expressions
            .get_mut(&id)
            .expect("expression disappeared");

        expression.source = source;
        expression.parsed = parsed;

        let transaction = Transaction {
            updated_expressions: vec![id],
            ..Transaction::default()
        };

        Ok(self.finish_transaction(transaction, [id], []))
    }

    /// Creates a standalone editable expression.
    pub fn create_expression(&mut self, source: impl Into<String>) -> (ExpressionId, Transaction) {
        let id = self.create_expression_internal(source.into(), None);
        let transaction = Transaction {
            created_expressions: vec![id],
            ..Transaction::default()
        };
        let transaction = self.finish_transaction(transaction, [id], []);

        (id, transaction)
    }

    fn create_expression_internal(
        &mut self,
        source: String,
        parameter: Option<ParameterId>,
    ) -> ExpressionId {
        let id = ExpressionId(self.next_expr_id);
        self.next_expr_id += 1;

        let mut parsed = create_parsed_expr(&source);

        if let Ok(parsed) = &mut parsed {
            resolve_references(
                &parsed.ast_root,
                &self.parameter_by_name,
                &mut parsed.references,
            );
        }

        self.expressions.insert(
            id,
            Expression {
                source,
                parsed,
                parameter,
                evaluation: None,
            },
        );

        id
    }

    /// Deletes a standalone expression.
    pub fn delete_expression(&mut self, id: ExpressionId) -> Result<Transaction, EngineError> {
        let expression = self
            .expressions
            .get(&id)
            .ok_or(EngineError::InvalidExpressionId)?;

        if expression.parameter.is_some() {
            return Err(EngineError::ExpressionOwnedByParameter);
        }

        self.expressions
            .remove(&id)
            .expect("expression disappeared");

        Ok(Transaction {
            deleted_expressions: vec![id],
            ..Transaction::default()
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

        if self.parameter_by_name.contains_key(name) {
            return Err(EngineError::NameAlreadyExists);
        }

        Ok(())
    }

    fn resolve_all(&mut self) {
        for expression in self.expressions.values_mut() {
            let Ok(parsed) = &mut expression.parsed else {
                continue;
            };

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
    }
}

fn variable(vars: &Variables, kind: &VarKind) -> Real {
    match kind {
        VarKind::T => vars.t,
        VarKind::X => vars.x,
        VarKind::Y => vars.y,
        VarKind::Z => vars.z,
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
    }
}
