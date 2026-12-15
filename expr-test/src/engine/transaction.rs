use super::{Engine, Transaction};
use crate::{ExpressionId, ParameterId};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::Arc,
};

impl Transaction {
    /// Returns expressions created directly by the mutation, sorted by ID.
    pub fn created_expressions(&self) -> &[ExpressionId] {
        &self.created_expressions
    }

    /// Returns parameters created directly by the mutation, sorted by ID.
    pub fn created_parameters(&self) -> &[ParameterId] {
        &self.created_parameters
    }

    /// Returns existing expressions edited directly by the mutation, sorted by ID.
    pub fn updated_expressions(&self) -> &[ExpressionId] {
        &self.updated_expressions
    }

    /// Returns existing parameters edited directly by the mutation, sorted by ID.
    pub fn updated_parameters(&self) -> &[ParameterId] {
        &self.updated_parameters
    }

    /// Returns expressions requiring evaluation after the mutation, sorted by ID.
    pub fn invalidated_expressions(&self) -> &[ExpressionId] {
        &self.invalidated_expressions
    }

    /// Returns parameters requiring evaluation directly or through transitive
    /// dependencies, sorted by ID.
    pub fn invalidated_parameters(&self) -> &[ParameterId] {
        &self.invalidated_parameters
    }

    /// Returns expressions removed by the mutation, sorted by ID.
    pub fn deleted_expressions(&self) -> &[ExpressionId] {
        &self.deleted_expressions
    }

    /// Returns parameters removed by the mutation, sorted by ID.
    pub fn deleted_parameters(&self) -> &[ParameterId] {
        &self.deleted_parameters
    }

    /// Returns whether the mutation had no observable effects.
    pub fn is_empty(&self) -> bool {
        self.created_expressions.is_empty()
            && self.created_parameters.is_empty()
            && self.updated_expressions.is_empty()
            && self.updated_parameters.is_empty()
            && self.invalidated_expressions.is_empty()
            && self.invalidated_parameters.is_empty()
            && self.deleted_expressions.is_empty()
            && self.deleted_parameters.is_empty()
    }

    fn sort_and_deduplicate(&mut self) {
        sort_and_deduplicate(&mut self.created_expressions);
        sort_and_deduplicate(&mut self.created_parameters);
        sort_and_deduplicate(&mut self.updated_expressions);
        sort_and_deduplicate(&mut self.updated_parameters);
        sort_and_deduplicate(&mut self.invalidated_expressions);
        sort_and_deduplicate(&mut self.invalidated_parameters);
        sort_and_deduplicate(&mut self.deleted_expressions);
        sort_and_deduplicate(&mut self.deleted_parameters);
    }
}

impl Engine {
    fn expand_invalidation(
        &self,
        expression_ids: impl IntoIterator<Item = ExpressionId>,
        parameter_ids: impl IntoIterator<Item = ParameterId>,
        deleted_expressions: &[ExpressionId],
        deleted_parameters: &[ParameterId],
    ) -> (Vec<ExpressionId>, Vec<ParameterId>) {
        let deleted_expression_set: HashSet<_> = deleted_expressions.iter().copied().collect();
        let deleted_parameter_set: HashSet<_> = deleted_parameters.iter().copied().collect();

        let mut invalidated_expressions: HashSet<ExpressionId> = expression_ids
            .into_iter()
            .filter(|id| !deleted_expression_set.contains(id))
            .collect();
        let mut invalidated_parameters: HashSet<ParameterId> = parameter_ids
            .into_iter()
            .filter(|id| !deleted_parameter_set.contains(id))
            .collect();

        let mut dependants: HashMap<ParameterId, Vec<ExpressionId>> = HashMap::new();
        for (&expression_id, expression) in &self.expressions {
            if deleted_expression_set.contains(&expression_id) {
                continue;
            }

            let Ok(parsed) = &expression.parsed else {
                continue;
            };

            for parameter_id in parsed
                .references
                .iter()
                .filter_map(|reference| reference.target)
            {
                dependants
                    .entry(parameter_id)
                    .or_default()
                    .push(expression_id);
            }
        }

        let mut expression_queue: VecDeque<_> = invalidated_expressions.iter().copied().collect();
        let mut parameter_queue = VecDeque::new();
        let mut visited_parameters = HashSet::new();

        for parameter_id in invalidated_parameters
            .iter()
            .copied()
            .chain(deleted_parameter_set.iter().copied())
        {
            if visited_parameters.insert(parameter_id) {
                parameter_queue.push_back(parameter_id);
            }
        }

        while !expression_queue.is_empty() || !parameter_queue.is_empty() {
            while let Some(expression_id) = expression_queue.pop_front() {
                let Some(parameter_id) = self
                    .expressions
                    .get(&expression_id)
                    .and_then(|expression| expression.parameter)
                else {
                    continue;
                };

                if deleted_parameter_set.contains(&parameter_id) {
                    continue;
                }

                invalidated_parameters.insert(parameter_id);
                if visited_parameters.insert(parameter_id) {
                    parameter_queue.push_back(parameter_id);
                }
            }

            while let Some(parameter_id) = parameter_queue.pop_front() {
                let Some(expressions) = dependants.get(&parameter_id) else {
                    continue;
                };

                for &expression_id in expressions {
                    if invalidated_expressions.insert(expression_id) {
                        expression_queue.push_back(expression_id);
                    }
                }
            }
        }

        (
            invalidated_expressions.into_iter().collect(),
            invalidated_parameters.into_iter().collect(),
        )
    }

    pub(super) fn finish_transaction(
        &mut self,
        mut transaction: Transaction,
        invalidated_expression_ids: impl IntoIterator<Item = ExpressionId>,
        invalidated_parameter_ids: impl IntoIterator<Item = ParameterId>,
    ) -> Transaction {
        (
            transaction.invalidated_expressions,
            transaction.invalidated_parameters,
        ) = self.expand_invalidation(
            invalidated_expression_ids,
            invalidated_parameter_ids,
            &transaction.deleted_expressions,
            &transaction.deleted_parameters,
        );
        transaction.sort_and_deduplicate();

        if !transaction.invalidated_expressions.is_empty()
            && self.expressions.iter().all(|(expression_id, expression)| {
                transaction.created_expressions.contains(expression_id)
                    || expression.evaluation.is_some()
            })
        {
            // Direct evaluation may have completed an outstanding revision
            // without consuming its transaction. Preserve that current graph as
            // the baseline before the next invalidating mutation clears caches.
            self.settled_evaluation_revision = self.evaluation_revision;
        }

        transaction.previous_evaluations = transaction
            .invalidated_expressions
            .iter()
            .filter_map(|id| {
                self.expressions
                    .get_mut(id)?
                    .evaluation
                    .take()
                    .map(|evaluation| (*id, evaluation))
            })
            .collect();

        if !transaction.invalidated_expressions.is_empty() {
            transaction.engine_identity = Some(Arc::clone(&self.evaluation_identity));
            transaction.evaluation_revision = self.advance_evaluation_revision();
        }

        transaction
    }

    pub(super) fn advance_evaluation_revision(&mut self) -> u64 {
        if self.evaluation_revision == u64::MAX {
            self.evaluation_revision = 1;
            self.settled_evaluation_revision = 0;
        } else {
            self.evaluation_revision += 1;
        }

        self.evaluation_revision
    }
}

pub(super) fn next_evaluation_revision(revision: u64) -> u64 {
    if revision == u64::MAX {
        1
    } else {
        revision + 1
    }
}

fn sort_and_deduplicate<T: Ord>(values: &mut Vec<T>) {
    values.sort();
    values.dedup();
}
