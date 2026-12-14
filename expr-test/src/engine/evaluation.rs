use super::{
    Engine, EngineError, EvaluationChange, EvaluationError, EvaluationReport, ExpressionEvaluation,
    ReevaluationError, Transaction, transaction::next_evaluation_revision, variable,
};
use crate::{
    ExpressionId, ParameterId, ParameterReference, Real,
    ast::{AstNode, Atom},
    numeric::{checked_binary, checked_function, checked_unary, checked_value},
};
use std::sync::Arc;

impl Engine {
    /// Evaluates every expression that currently has no cached result.
    ///
    /// Results are sorted by expression ID and include contextual depth errors,
    /// which deliberately are not cached. Completing this method establishes the
    /// current graph as the evaluation baseline; outstanding invalidating
    /// transactions must no longer be passed to [`Self::reevaluate`].
    pub fn eval_all(&mut self) -> Vec<ExpressionEvaluation> {
        let mut expression_ids: Vec<ExpressionId> = self
            .expressions
            .iter()
            .filter_map(|(&id, expression)| expression.evaluation.is_none().then_some(id))
            .collect();
        expression_ids.sort_unstable();

        let evaluations = expression_ids
            .into_iter()
            .map(|expression_id| ExpressionEvaluation {
                expression_id,
                result: self.eval_for_report(expression_id),
            })
            .collect();
        self.settled_evaluation_revision = self.evaluation_revision;

        evaluations
    }

    /// Evaluates the expressions invalidated by a mutation and compares their
    /// results with values or diagnostics cached before that mutation.
    ///
    /// Invalidating transactions are single-use and must be passed in mutation
    /// order before another invalidating edit. Transactions without invalidated
    /// expressions are harmless and return an empty report. A skipped latest
    /// transaction establishes the current graph as a new baseline before
    /// returning [`ReevaluationError::SkippedTransactions`].
    ///
    /// # Errors
    ///
    /// Returns [`ReevaluationError`] when the transaction belongs to another
    /// Engine, is stale or already evaluated, or skipped an earlier invalidating
    /// transaction.
    pub fn reevaluate(
        &mut self,
        transaction: Transaction,
    ) -> Result<EvaluationReport, ReevaluationError> {
        if transaction.evaluation_revision == 0 {
            return Ok(EvaluationReport::default());
        }

        let transaction_identity = transaction
            .engine_identity
            .as_ref()
            .expect("an invalidating transaction has no Engine identity");
        if !Arc::ptr_eq(transaction_identity, &self.evaluation_identity) {
            return Err(ReevaluationError::ForeignTransaction);
        }

        let transaction_revision = transaction.evaluation_revision;
        if transaction_revision != self.evaluation_revision {
            return Err(ReevaluationError::StaleTransaction {
                transaction_revision,
                current_revision: self.evaluation_revision,
            });
        }

        if transaction_revision == self.settled_evaluation_revision {
            return Err(ReevaluationError::AlreadyEvaluated {
                revision: transaction_revision,
            });
        }

        let expected_revision = next_evaluation_revision(self.settled_evaluation_revision);
        if transaction_revision != expected_revision {
            let _ = self.eval_all();
            return Err(ReevaluationError::SkippedTransactions {
                expected_revision,
                transaction_revision,
            });
        }

        let mut report = EvaluationReport::default();
        let mut previous_index = 0;

        for expression_id in transaction.invalidated_expressions {
            if !self.expressions.contains_key(&expression_id) {
                continue;
            }

            let current = self.eval_for_report(expression_id);
            report.evaluations.push(ExpressionEvaluation {
                expression_id,
                result: current.clone(),
            });

            while previous_index < transaction.previous_evaluations.len()
                && transaction.previous_evaluations[previous_index].0 < expression_id
            {
                previous_index += 1;
            }

            let Some((previous_id, previous)) =
                transaction.previous_evaluations.get(previous_index)
            else {
                continue;
            };
            if *previous_id != expression_id {
                continue;
            }

            if !evaluations_equal(previous, &current) {
                report.changes.push(EvaluationChange {
                    expression_id,
                    previous: previous.clone(),
                    current,
                });
            }
        }

        self.settled_evaluation_revision = transaction_revision;
        Ok(report)
    }

    /// Evaluates an expression, reusing cached expression and parameter results.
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

    /// Evaluates a parameter's defining expression.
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

    fn eval_expression_internal(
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
            self.expressions
                .get_mut(&id)
                .expect("expression disappeared during evaluation")
                .evaluation = Some(result.clone());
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
                    _ => unreachable!("parser produced an invalid function argument count"),
                };

                Ok(result?)
            }
            AstNode::BinOp { kind, left, right } => {
                let left = self.eval_node(left, references, state, call_depth + 1)?;
                let right = self.eval_node(right, references, state, call_depth + 1)?;
                Ok(checked_binary(*kind, left, right)?)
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

#[derive(Default)]
struct EvaluationState {
    parameter_stack: Vec<ParameterId>,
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
