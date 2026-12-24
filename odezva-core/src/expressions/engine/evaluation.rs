use super::{
    Engine, EngineError, EvaluationChange, EvaluationError, EvaluationReport, ExpressionEvaluation,
    VariableDependencies, dependency::collect_variable_dependencies, variable,
};
use crate::expressions::{
    CopyIndex, ExpressionId, ParameterId, ParameterReference, Real, TableId,
    ast::{AstNode, Atom, VarKind},
    engine::{ExpressionErrorKind, ExpressionValue},
    numeric::{
        check_key_column, checked_binary, checked_function, checked_lookup, checked_unary,
        checked_value,
    },
};

impl Engine {
    /// Whether any edit since the last [`Engine::evaluate_pending`] left values
    /// stale.
    pub fn has_pending_evaluations(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Evaluates every expression invalidated since the last call, in id order.
    ///
    /// `evaluations` lists each of them with its current result. `changes`
    /// lists those whose result differs from the one before their first
    /// invalidation; new expressions are only in `evaluations`.
    pub fn evaluate_pending(&mut self) -> EvaluationReport {
        let pending = std::mem::take(&mut self.pending);
        let mut report = EvaluationReport::default();

        for (expression_id, previous) in pending {
            if !self.expressions.contains_key(&expression_id) {
                continue;
            }

            let current = self.eval_for_report(expression_id);
            report.evaluations.push(ExpressionEvaluation {
                expression_id,
                result: current.clone(),
            });

            if let Some(previous) = previous
                && !evaluations_equal(&previous, &current)
            {
                report.changes.push(EvaluationChange {
                    expression_id,
                    previous,
                    current,
                });
            }
        }

        report
    }

    pub fn eval(&mut self, id: ExpressionId) -> Result<Real, EngineError> {
        let parameter = self
            .expressions
            .get(&id)
            .ok_or(EngineError::InvalidExpressionId)?
            .parameter;

        let mut state = EvaluationState::default();

        if let Some(parameter) = parameter {
            state.parameter_stack.push(parameter);
        }

        Ok(self.eval_expression_internal(id, &mut state, 1)?)
    }

    pub fn eval_parameter(&mut self, id: ParameterId) -> Result<Real, EngineError> {
        if !self.parameters.contains_key(&id) {
            return Err(EngineError::InvalidParameterId);
        }

        Ok(self.eval_parameter_internal(id, &mut EvaluationState::default(), 0)?)
    }

    fn eval_for_report(&mut self, id: ExpressionId) -> Result<Real, EvaluationError> {
        match self.eval(id) {
            Ok(value) => Ok(value),
            Err(EngineError::Evaluation(error)) => Err(error),
            Err(EngineError::InvalidExpressionId) => {
                unreachable!("an expression selected from the Engine disappeared")
            }
            Err(error) => unreachable!("unexpected evaluation error: {error}"),
        }
    }

    pub(super) fn eval_expression_internal(
        &mut self,
        id: ExpressionId,
        state: &mut EvaluationState,
        call_depth: usize,
    ) -> Result<Real, EvaluationError> {
        check_evaluation_depth(call_depth)?;

        if let Ok(parsed) = &self
            .expressions
            .get(&id)
            .expect("expression disappeared during evaluation")
            .parsed
        {
            check_evaluation_subtree_depth(call_depth, ast_depth(&parsed.ast_root))?;
        }

        if let Some(evaluation) = self
            .expressions
            .get(&id)
            .expect("expression disappeared during evaluation")
            .evaluation
            .clone()
        {
            return evaluation;
        }

        let parsed = self
            .expressions
            .get(&id)
            .expect("expression disappeared during evaluation")
            .parsed
            .as_ref()
            .ok()
            .cloned();

        let Some(parsed) = parsed else {
            let result = Err(EvaluationError::InvalidExpression);

            self.expressions
                .get_mut(&id)
                .expect("expression disappeared during evaluation")
                .evaluation = Some(result.clone());

            return result;
        };

        let mut unresolved = Vec::new();

        for reference in &parsed.references {
            if reference.target.is_none() && !unresolved.contains(&reference.name) {
                unresolved.push(reference.name.clone());
            }
        }

        if !unresolved.is_empty() {
            let result = Err(EvaluationError::UnresolvedParameters(unresolved));

            self.expressions
                .get_mut(&id)
                .expect("expression disappeared during evaluation")
                .evaluation = Some(result.clone());

            return result;
        }

        let result = self.eval_node(&parsed.ast_root, &parsed.references, state, call_depth);

        if !matches!(
            result,
            Err(EvaluationError::ParameterDepthExceeded { .. }
                | EvaluationError::ComposedDepthExceeded { .. })
        ) {
            let variables = result
                .is_ok()
                .then(|| self.evaluated_variables(&parsed.ast_root, &parsed.references));
            let expression = self
                .expressions
                .get_mut(&id)
                .expect("expression disappeared during evaluation");
            expression.evaluation = Some(result.clone());
            expression.variables = variables;
        }

        result
    }

    fn eval_node(
        &mut self,
        node: &AstNode,
        references: &[ParameterReference],
        state: &mut EvaluationState,
        call_depth: usize,
    ) -> Result<Real, EvaluationError> {
        check_evaluation_depth(call_depth)?;

        match node {
            AstNode::Atom(Atom::Const(value)) => Ok(checked_value(*value)?),
            AstNode::Atom(Atom::BuiltinConst(constant)) => Ok(checked_value(constant.value())?),
            AstNode::Atom(Atom::Var(kind)) => Ok(checked_value(variable(&self.variables, kind))?),
            AstNode::Atom(Atom::Param { span, .. }) => {
                let parameter_id = references
                    .iter()
                    .find(|reference| reference.span == *span)
                    .and_then(|reference| reference.target)
                    .ok_or(EvaluationError::InvalidExpression)?;

                self.eval_parameter_internal(parameter_id, state, call_depth)
            }
            AstNode::UnaryOp { kind, node } => {
                let value = self.eval_node(node, references, state, call_depth + 1)?;
                Ok(checked_unary(*kind, value)?)
            }
            AstNode::Function { kind, arguments } => {
                let result = match arguments.as_slice() {
                    [argument] => {
                        let value = self.eval_node(argument, references, state, call_depth + 1)?;
                        checked_function(*kind, &[value])
                    }
                    [left, right] => {
                        let left = self.eval_node(left, references, state, call_depth + 1)?;
                        let right = self.eval_node(right, references, state, call_depth + 1)?;
                        checked_function(*kind, &[left, right])
                    }
                    arguments => {
                        let values = arguments
                            .iter()
                            .map(|argument| {
                                self.eval_node(argument, references, state, call_depth + 1)
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        checked_function(*kind, &values)
                    }
                };

                Ok(result?)
            }
            AstNode::BinOp { kind, left, right } => {
                let left = self.eval_node(left, references, state, call_depth + 1)?;
                let right = self.eval_node(right, references, state, call_depth + 1)?;
                Ok(checked_binary(*kind, left, right)?)
            }
            AstNode::Lookup(lookup) => {
                let x = self.eval_node(&lookup.argument, references, state, call_depth + 1)?;
                let keys = self.column_values(&lookup.key, state, call_depth)?;
                let values = self.column_values(&lookup.value, state, call_depth)?;
                check_key_column(&keys)?;
                Ok(checked_lookup(lookup.kind, x, &keys, &values)?)
            }
        }
    }

    fn eval_parameter_internal(
        &mut self,
        id: ParameterId,
        state: &mut EvaluationState,
        call_depth: usize,
    ) -> Result<Real, EvaluationError> {
        if let Some(index) = state
            .parameter_stack
            .iter()
            .position(|parameter_id| *parameter_id == id)
        {
            let mut cycle = state.parameter_stack[index..].to_vec();
            cycle.push(id);

            return Err(EvaluationError::CircularDependency(cycle));
        }

        if state.parameter_stack.len() >= Self::MAX_PARAMETER_DEPTH {
            return Err(EvaluationError::ParameterDepthExceeded {
                limit: Self::MAX_PARAMETER_DEPTH,
            });
        }

        let expression_call_depth =
            call_depth
                .checked_add(1)
                .ok_or(EvaluationError::ComposedDepthExceeded {
                    limit: Self::MAX_COMPOSED_DEPTH,
                })?;
        check_evaluation_depth(expression_call_depth)?;

        let expression_id = self
            .parameters
            .get(&id)
            .ok_or(EvaluationError::InvalidExpression)?
            .expression_id;

        state.parameter_stack.push(id);
        let result = self.eval_expression_internal(expression_id, state, expression_call_depth);
        state.parameter_stack.pop();

        result
    }
}

impl Engine {
    /// Variable dependencies of a successfully evaluated expression: its own
    /// variables plus those of the parameters it references, which a successful
    /// evaluation has already cached.
    fn evaluated_variables(
        &self,
        root: &AstNode,
        references: &[ParameterReference],
    ) -> VariableDependencies {
        let mut variables = VariableDependencies::default();
        collect_variable_dependencies(root, &mut variables);

        for parameter_id in references.iter().filter_map(|reference| reference.target) {
            let cached = self
                .parameters
                .get(&parameter_id)
                .and_then(|parameter| self.expressions.get(&parameter.expression_id))
                .and_then(|expression| expression.variables)
                .expect("a successfully evaluated parameter has cached variables");
            variables.merge(cached);
        }

        variables
    }
}

#[derive(Default)]
pub(super) struct EvaluationState {
    parameter_stack: Vec<ParameterId>,
    /// The tables whose cells are being evaluated.
    pub(super) table_stack: Vec<TableId>,
}

fn check_evaluation_depth(depth: usize) -> Result<(), EvaluationError> {
    if depth > Engine::MAX_COMPOSED_DEPTH {
        return Err(EvaluationError::ComposedDepthExceeded {
            limit: Engine::MAX_COMPOSED_DEPTH,
        });
    }

    Ok(())
}

fn check_evaluation_subtree_depth(
    call_depth: usize,
    subtree_depth: usize,
) -> Result<(), EvaluationError> {
    let depth = call_depth
        .checked_add(subtree_depth.saturating_sub(1))
        .ok_or(EvaluationError::ComposedDepthExceeded {
            limit: Engine::MAX_COMPOSED_DEPTH,
        })?;
    check_evaluation_depth(depth)
}

fn ast_depth(root: &AstNode) -> usize {
    let mut depth = 0;
    let mut nodes = vec![(root, 1)];

    while let Some((node, node_depth)) = nodes.pop() {
        depth = depth.max(node_depth);

        match node {
            AstNode::Atom(_) => {}
            AstNode::UnaryOp { node, .. } => nodes.push((node, node_depth + 1)),
            AstNode::BinOp { left, right, .. } => {
                nodes.push((left, node_depth + 1));
                nodes.push((right, node_depth + 1));
            }
            AstNode::Function { arguments, .. } => {
                nodes.extend(arguments.iter().map(|argument| (argument, node_depth + 1)));
            }
            AstNode::Lookup(lookup) => nodes.push((&lookup.argument, node_depth + 1)),
        }
    }

    depth
}

fn evaluations_equal(
    left: &Result<Real, EvaluationError>,
    right: &Result<Real, EvaluationError>,
) -> bool {
    match (left, right) {
        (Ok(left), Ok(right)) => left.to_bits() == right.to_bits(),
        (Err(left), Err(right)) => left == right,
        _ => false,
    }
}

impl Engine {
    /// The value of expression `id` for one copy: as its value, with the
    /// copy indices set to `copy`'s. Expressions and parameters that use
    /// none are taken as already evaluated.
    pub fn value_at(&self, id: ExpressionId, copy: CopyIndex) -> Option<ExpressionValue> {
        let expression = self.expressions.get(&id)?;
        let Some(variables) = expression.variables.filter(|used| used.copies()) else {
            return self.expression_value(id);
        };
        Some(match self.eval_at(id, copy, None, 0) {
            Ok(value) => {
                let left = variables.without_copies();
                if left.is_constant() {
                    ExpressionValue::Value { value }
                } else {
                    ExpressionValue::Varying {
                        preview: value,
                        variables: left,
                    }
                }
            }
            Err(error) => ExpressionValue::Error {
                error: ExpressionErrorKind::Numerical,
                message: error.to_string(),
            },
        })
    }

    /// Its value for one copy at a stretch's `$u`: no copy index or `$u`
    /// left in it.
    pub fn value_at_u(
        &self,
        id: ExpressionId,
        copy: CopyIndex,
        u: Real,
    ) -> Option<ExpressionValue> {
        let expression = self.expressions.get(&id)?;
        let Some(variables) = expression.variables.filter(|used| used.copies() || used.u) else {
            return self.expression_value(id);
        };
        Some(match self.eval_at(id, copy, Some(u), 0) {
            Ok(value) => {
                let left = VariableDependencies {
                    u: false,
                    ..variables.without_copies()
                };
                if left.is_constant() {
                    ExpressionValue::Value { value }
                } else {
                    ExpressionValue::Varying {
                        preview: value,
                        variables: left,
                    }
                }
            }
            Err(error) => ExpressionValue::Error {
                error: ExpressionErrorKind::Numerical,
                message: error.to_string(),
            },
        })
    }

    fn eval_at(
        &self,
        id: ExpressionId,
        copy: CopyIndex,
        u: Option<Real>,
        depth: usize,
    ) -> Result<Real, EvaluationError> {
        check_evaluation_depth(depth)?;
        let expression = self
            .expressions
            .get(&id)
            .ok_or(EvaluationError::InvalidExpression)?;
        if !expression
            .variables
            .is_some_and(|used| used.copies() || (u.is_some() && used.u))
        {
            return expression
                .evaluation
                .clone()
                .unwrap_or(Err(EvaluationError::InvalidExpression));
        }
        let parsed = expression
            .parsed
            .as_ref()
            .map_err(|_| EvaluationError::InvalidExpression)?;
        self.eval_node_at(&parsed.ast_root, &parsed.references, copy, u, depth)
    }

    fn eval_node_at(
        &self,
        node: &AstNode,
        references: &[ParameterReference],
        copy: CopyIndex,
        u: Option<Real>,
        depth: usize,
    ) -> Result<Real, EvaluationError> {
        check_evaluation_depth(depth)?;
        let eval = |node| self.eval_node_at(node, references, copy, u, depth + 1);
        match node {
            AstNode::Atom(Atom::Const(value)) => Ok(checked_value(*value)?),
            AstNode::Atom(Atom::BuiltinConst(constant)) => Ok(checked_value(constant.value())?),
            AstNode::Atom(Atom::Var(kind)) => Ok(checked_value(match (copy.get(*kind), kind) {
                (Some(index), _) => index as Real,
                (None, VarKind::U) if u.is_some() => u.expect("given"),
                (None, _) => variable(&self.variables, kind),
            })?),
            AstNode::Atom(Atom::Param { span, .. }) => {
                let parameter = references
                    .iter()
                    .find(|reference| reference.span == *span)
                    .and_then(|reference| reference.target)
                    .and_then(|id| self.parameters.get(&id))
                    .ok_or(EvaluationError::InvalidExpression)?;
                self.eval_at(parameter.expression_id, copy, u, depth + 1)
            }
            AstNode::UnaryOp { kind, node } => Ok(checked_unary(*kind, eval(node)?)?),
            AstNode::Function { kind, arguments } => {
                let values = arguments.iter().map(eval).collect::<Result<Vec<_>, _>>()?;
                Ok(checked_function(*kind, &values)?)
            }
            AstNode::BinOp { kind, left, right } => {
                Ok(checked_binary(*kind, eval(left)?, eval(right)?)?)
            }
            AstNode::Lookup(lookup) => {
                let x = eval(&lookup.argument)?;
                let keys = self.cached_column(&lookup.key)?;
                let values = self.cached_column(&lookup.value)?;
                check_key_column(&keys)?;
                Ok(checked_lookup(lookup.kind, x, &keys, &values)?)
            }
        }
    }
}
