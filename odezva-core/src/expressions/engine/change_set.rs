use super::{ChangeSet, Engine, table::lookup_columns};
use crate::expressions::{ExpressionId, ParameterId};
use std::collections::{HashMap, HashSet, VecDeque};

impl ChangeSet {
    pub fn created_expressions(&self) -> &[ExpressionId] {
        &self.created_expressions
    }

    pub fn created_parameters(&self) -> &[ParameterId] {
        &self.created_parameters
    }

    pub fn updated_expressions(&self) -> &[ExpressionId] {
        &self.updated_expressions
    }

    pub fn updated_parameters(&self) -> &[ParameterId] {
        &self.updated_parameters
    }

    pub fn invalidated_expressions(&self) -> &[ExpressionId] {
        &self.invalidated_expressions
    }

    pub fn invalidated_parameters(&self) -> &[ParameterId] {
        &self.invalidated_parameters
    }

    pub fn deleted_expressions(&self) -> &[ExpressionId] {
        &self.deleted_expressions
    }

    pub fn deleted_parameters(&self) -> &[ParameterId] {
        &self.deleted_parameters
    }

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

    /// Adds a later change set to this one, so a series of edits can be
    /// reported together. An entity created and then deleted within the merged
    /// span is reported as neither; one deleted and then created again, its
    /// id reused, as created.
    pub fn merge(&mut self, later: ChangeSet) {
        fn follow<T: Copy + Eq + std::hash::Hash>(
            created: &mut Vec<T>,
            deleted: &mut Vec<T>,
            later_created: Vec<T>,
            later_deleted: Vec<T>,
        ) -> HashSet<T> {
            let mut gone = HashSet::new();
            for id in later_deleted {
                if let Some(at) = created.iter().position(|c| *c == id) {
                    created.swap_remove(at);
                } else {
                    deleted.push(id);
                }
                gone.insert(id);
            }
            for id in later_created {
                deleted.retain(|d| *d != id);
                created.push(id);
                gone.remove(&id);
            }
            gone
        }
        let deleted_expressions = follow(
            &mut self.created_expressions,
            &mut self.deleted_expressions,
            later.created_expressions,
            later.deleted_expressions,
        );
        let deleted_parameters = follow(
            &mut self.created_parameters,
            &mut self.deleted_parameters,
            later.created_parameters,
            later.deleted_parameters,
        );
        self.updated_expressions.extend(later.updated_expressions);
        self.updated_parameters.extend(later.updated_parameters);
        self.invalidated_expressions
            .extend(later.invalidated_expressions);
        self.invalidated_parameters
            .extend(later.invalidated_parameters);

        // Nothing gone at the end is updated or stale.
        let deleted_expressions: HashSet<_> = deleted_expressions
            .into_iter()
            .chain(self.deleted_expressions.iter().copied())
            .collect();
        let deleted_parameters: HashSet<_> = deleted_parameters
            .into_iter()
            .chain(self.deleted_parameters.iter().copied())
            .collect();
        for ids in [
            &mut self.updated_expressions,
            &mut self.invalidated_expressions,
        ] {
            ids.retain(|id| !deleted_expressions.contains(id));
        }
        for ids in [
            &mut self.updated_parameters,
            &mut self.invalidated_parameters,
        ] {
            ids.retain(|id| !deleted_parameters.contains(id));
        }

        self.sort_and_deduplicate();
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
        let mut readers: HashMap<&str, Vec<ExpressionId>> = HashMap::new();
        for (&expression_id, expression) in &self.expressions {
            if deleted_expression_set.contains(&expression_id) {
                continue;
            }

            let Ok(parsed) = &expression.parsed else {
                continue;
            };

            let mut columns = Vec::new();
            lookup_columns(&parsed.ast_root, &mut columns);
            for column in columns {
                readers
                    .entry(column.table.as_str())
                    .or_default()
                    .push(expression_id);
            }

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
        let mut visited_tables = HashSet::new();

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
                // A cell's table: everything that reads it.
                if let Some(table) = self
                    .expressions
                    .get(&expression_id)
                    .and_then(|expression| expression.table)
                    .and_then(|id| self.tables.get(&id))
                    && visited_tables.insert(table.name.as_str())
                {
                    for &reader in readers.get(table.name.as_str()).into_iter().flatten() {
                        if invalidated_expressions.insert(reader) {
                            expression_queue.push_back(reader);
                        }
                    }
                }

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

    /// Completes a mutation's change set: expands the invalidation to all
    /// transitive dependants, drops their cached evaluations and queues them
    /// for [`Engine::evaluate_pending`].
    pub(super) fn finish_changes(
        &mut self,
        mut changes: ChangeSet,
        invalidated_expression_ids: impl IntoIterator<Item = ExpressionId>,
        invalidated_parameter_ids: impl IntoIterator<Item = ParameterId>,
    ) -> ChangeSet {
        (
            changes.invalidated_expressions,
            changes.invalidated_parameters,
        ) = self.expand_invalidation(
            invalidated_expression_ids,
            invalidated_parameter_ids,
            &changes.deleted_expressions,
            &changes.deleted_parameters,
        );
        changes.sort_and_deduplicate();

        for id in &changes.deleted_expressions {
            self.pending.remove(id);
        }

        for &id in &changes.invalidated_expressions {
            let Some(expression) = self.expressions.get_mut(&id) else {
                continue;
            };
            let previous = expression.evaluation.take();
            expression.variables = None;
            // Keep the evaluation from before the first invalidation, so the
            // next report compares against what was last published.
            self.pending.entry(id).or_insert(previous);
        }

        changes
    }
}

fn sort_and_deduplicate<T: Ord>(values: &mut Vec<T>) {
    values.sort();
    values.dedup();
}
