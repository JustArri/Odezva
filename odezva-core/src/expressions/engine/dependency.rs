use super::{
    DependencyError, Engine, EngineError, ExpressionDependencies, VariableDependencies,
    table::lookup_columns,
};
use crate::expressions::{
    ExpressionId, ParameterId, ParameterReference, TableId,
    ast::{AstNode, Atom, Column, Lookup},
    simplifier::simplify,
};
use std::collections::{HashMap, HashSet};

impl Engine {
    pub fn dependencies(
        &self,
        expression_id: ExpressionId,
    ) -> Result<ExpressionDependencies, EngineError> {
        let expression = self
            .expressions
            .get(&expression_id)
            .ok_or(EngineError::InvalidExpressionId)?;
        let mut state = DependencyState::default();

        if let Some(parameter_id) = expression.parameter {
            state.parameter_stack.push(parameter_id);
        }

        self.collect_expression_dependencies(expression_id, &mut state)?;
        self.composed_expression_depth(expression_id, &mut ComposedDepthState::default(), 1)?;

        let mut parameters: Vec<_> = state.parameters.into_iter().collect();
        parameters.sort();

        Ok(ExpressionDependencies {
            variables: state.variables,
            parameters,
        })
    }

    pub fn simplified_expression(
        &self,
        expression_id: ExpressionId,
    ) -> Result<AstNode, EngineError> {
        self.dependencies(expression_id)?;

        let expanded =
            self.expand_expression_ast(expression_id, &mut ExpansionState::default(), 1)?;
        Ok(simplify(expanded.ast)?)
    }

    fn collect_expression_dependencies(
        &self,
        expression_id: ExpressionId,
        state: &mut DependencyState,
    ) -> Result<(), DependencyError> {
        let expression = self
            .expressions
            .get(&expression_id)
            .ok_or(DependencyError::InvalidExpression)?;
        let parsed = expression
            .parsed
            .as_ref()
            .map_err(|_| DependencyError::InvalidExpression)?;

        collect_variable_dependencies(&parsed.ast_root, &mut state.variables);

        let mut unresolved = Vec::new();
        for reference in &parsed.references {
            if reference.target.is_none() && !unresolved.contains(&reference.name) {
                unresolved.push(reference.name.clone());
            }
        }

        if !unresolved.is_empty() {
            return Err(DependencyError::UnresolvedParameters(unresolved));
        }

        for parameter_id in parsed
            .references
            .iter()
            .filter_map(|reference| reference.target)
        {
            self.collect_parameter_dependencies(parameter_id, state)?;
        }

        // The parameters a table's cells name. Cells are constant, so they
        // add no variables a solver sees.
        let mut columns = Vec::new();
        lookup_columns(&parsed.ast_root, &mut columns);
        for column in columns {
            let Some(id) = self.table_id(&column.table) else {
                return Err(DependencyError::InvalidExpression);
            };
            if !state.tables.insert(id) {
                continue;
            }
            let cells: Vec<_> = self.tables[&id].rows.iter().flatten().copied().collect();
            let variables = state.variables;
            for cell in cells {
                self.collect_expression_dependencies(cell, state)?;
            }
            state.variables = variables;
        }

        Ok(())
    }

    fn composed_expression_depth(
        &self,
        expression_id: ExpressionId,
        state: &mut ComposedDepthState,
        call_depth: usize,
    ) -> Result<usize, DependencyError> {
        state.check_call_depth(call_depth)?;

        let expression = self
            .expressions
            .get(&expression_id)
            .ok_or(DependencyError::InvalidExpression)?;
        let parsed = expression
            .parsed
            .as_ref()
            .map_err(|_| DependencyError::InvalidExpression)?;

        self.composed_node_depth(&parsed.ast_root, &parsed.references, state, call_depth)
    }

    fn composed_node_depth(
        &self,
        node: &AstNode,
        references: &[ParameterReference],
        state: &mut ComposedDepthState,
        call_depth: usize,
    ) -> Result<usize, DependencyError> {
        state.check_call_depth(call_depth)?;

        match node {
            AstNode::Atom(Atom::Param { span, .. }) => {
                let parameter_id = references
                    .iter()
                    .find(|reference| reference.span == *span)
                    .and_then(|reference| reference.target)
                    .ok_or(DependencyError::InvalidExpression)?;

                if let Some(&depth) = state.parameter_depths.get(&parameter_id) {
                    state.check_parameter_subtree_depth(call_depth, depth)?;
                    return Ok(depth + 1);
                }

                let expression_id = self
                    .parameters
                    .get(&parameter_id)
                    .ok_or(DependencyError::InvalidExpression)?
                    .expression_id;
                let depth = self.composed_expression_depth(expression_id, state, call_depth + 1)?;
                state.parameter_depths.insert(parameter_id, depth);

                Ok(depth + 1)
            }
            AstNode::Atom(_) => Ok(1),
            AstNode::UnaryOp { node, .. } => {
                Ok(self.composed_node_depth(node, references, state, call_depth + 1)? + 1)
            }
            AstNode::BinOp { left, right, .. } => {
                let left = self.composed_node_depth(left, references, state, call_depth + 1)?;
                let right = self.composed_node_depth(right, references, state, call_depth + 1)?;
                Ok(left.max(right) + 1)
            }
            AstNode::Function { arguments, .. } => {
                let mut depth = 1;
                for argument in arguments {
                    depth = depth.max(
                        self.composed_node_depth(argument, references, state, call_depth + 1)? + 1,
                    );
                }
                Ok(depth)
            }
            AstNode::Lookup(lookup) => {
                Ok(
                    self.composed_node_depth(&lookup.argument, references, state, call_depth + 1)?
                        + 1,
                )
            }
        }
    }

    fn expand_expression_ast(
        &self,
        expression_id: ExpressionId,
        state: &mut ExpansionState,
        call_depth: usize,
    ) -> Result<ExpandedAst, EngineError> {
        state.check_call_depth(call_depth)?;

        let expression = self
            .expressions
            .get(&expression_id)
            .ok_or(DependencyError::InvalidExpression)?;
        let parsed = expression
            .parsed
            .as_ref()
            .map_err(|_| DependencyError::InvalidExpression)?;

        self.expand_node(&parsed.ast_root, &parsed.references, state, call_depth)
    }

    fn expand_node(
        &self,
        node: &AstNode,
        references: &[ParameterReference],
        state: &mut ExpansionState,
        call_depth: usize,
    ) -> Result<ExpandedAst, EngineError> {
        state.check_call_depth(call_depth)?;

        match node {
            AstNode::Atom(Atom::Param { span, .. }) => {
                let parameter_id = references
                    .iter()
                    .find(|reference| reference.span == *span)
                    .and_then(|reference| reference.target)
                    .ok_or(DependencyError::InvalidExpression)?;

                self.expand_parameter_ast(parameter_id, state, call_depth)
            }
            AstNode::Atom(_) => {
                state.reserve_nodes(1)?;
                Ok(ExpandedAst {
                    ast: node.clone(),
                    node_count: 1,
                    depth: 1,
                })
            }
            AstNode::UnaryOp { kind, node } => {
                let node = self.expand_node(node, references, state, call_depth + 1)?;
                state.reserve_nodes(1)?;

                Ok(ExpandedAst {
                    node_count: node.node_count + 1,
                    depth: node.depth + 1,
                    ast: AstNode::UnaryOp {
                        kind: *kind,
                        node: Box::new(node.ast),
                    },
                })
            }
            AstNode::BinOp { kind, left, right } => {
                let left = self.expand_node(left, references, state, call_depth + 1)?;
                let right = self.expand_node(right, references, state, call_depth + 1)?;
                state.reserve_nodes(1)?;

                Ok(ExpandedAst {
                    node_count: left.node_count + right.node_count + 1,
                    depth: left.depth.max(right.depth) + 1,
                    ast: AstNode::BinOp {
                        kind: *kind,
                        left: Box::new(left.ast),
                        right: Box::new(right.ast),
                    },
                })
            }
            AstNode::Function { kind, arguments } => {
                let mut expanded_arguments = Vec::with_capacity(arguments.len());
                let mut node_count = 1;
                let mut depth = 1;

                for argument in arguments {
                    let argument = self.expand_node(argument, references, state, call_depth + 1)?;
                    node_count += argument.node_count;
                    depth = depth.max(argument.depth + 1);
                    expanded_arguments.push(argument.ast);
                }

                state.reserve_nodes(1)?;
                Ok(ExpandedAst {
                    ast: AstNode::Function {
                        kind: *kind,
                        arguments: expanded_arguments,
                    },
                    node_count,
                    depth,
                })
            }
            AstNode::Lookup(lookup) => {
                let argument =
                    self.expand_node(&lookup.argument, references, state, call_depth + 1)?;
                state.reserve_nodes(1)?;
                let with_data = |column: &Column| -> Result<Column, EngineError> {
                    Ok(Column {
                        data: Some(self.cached_column(column)?),
                        ..column.clone()
                    })
                };
                Ok(ExpandedAst {
                    node_count: argument.node_count + 1,
                    depth: argument.depth + 1,
                    ast: AstNode::Lookup(Box::new(Lookup {
                        kind: lookup.kind,
                        key: with_data(&lookup.key)?,
                        value: with_data(&lookup.value)?,
                        argument: argument.ast,
                    })),
                })
            }
        }
    }

    fn expand_parameter_ast(
        &self,
        parameter_id: ParameterId,
        state: &mut ExpansionState,
        call_depth: usize,
    ) -> Result<ExpandedAst, EngineError> {
        if let Some(cached) = state.parameter_asts.get(&parameter_id) {
            let node_count = cached.node_count;
            let depth = cached.depth;
            state.check_parameter_subtree_depth(call_depth, depth)?;
            state.reserve_nodes(node_count)?;
            let ast = state
                .parameter_asts
                .get(&parameter_id)
                .expect("cached parameter AST disappeared")
                .ast
                .clone();

            return Ok(ExpandedAst {
                ast,
                node_count,
                depth,
            });
        }

        let expression_id = self
            .parameters
            .get(&parameter_id)
            .ok_or(DependencyError::InvalidExpression)?
            .expression_id;
        let expanded = self.expand_expression_ast(expression_id, state, call_depth + 1)?;
        let ast = simplify(expanded.ast)?;
        let (node_count, depth) = ast_metrics(&ast);
        state.check_parameter_subtree_depth(call_depth, depth)?;

        // The returned AST was already covered while it was expanded. Account
        // separately for the clone retained by the memoization cache.
        state.reserve_nodes(node_count)?;
        state.parameter_asts.insert(
            parameter_id,
            CachedParameterAst {
                ast: ast.clone(),
                node_count,
                depth,
            },
        );

        Ok(ExpandedAst {
            ast,
            node_count,
            depth,
        })
    }

    fn collect_parameter_dependencies(
        &self,
        parameter_id: ParameterId,
        state: &mut DependencyState,
    ) -> Result<(), DependencyError> {
        if let Some(index) = state
            .parameter_stack
            .iter()
            .position(|id| *id == parameter_id)
        {
            let mut cycle = state.parameter_stack[index..].to_vec();
            cycle.push(parameter_id);
            return Err(DependencyError::CircularDependency(cycle));
        }

        state.parameters.insert(parameter_id);

        if state.completed_parameters.contains(&parameter_id) {
            return Ok(());
        }

        if state.parameter_stack.len() >= Self::MAX_PARAMETER_DEPTH {
            return Err(DependencyError::ParameterDepthExceeded {
                limit: Self::MAX_PARAMETER_DEPTH,
            });
        }

        let expression_id = self
            .parameters
            .get(&parameter_id)
            .ok_or(DependencyError::InvalidExpression)?
            .expression_id;

        state.parameter_stack.push(parameter_id);
        let result = self.collect_expression_dependencies(expression_id, state);
        state.parameter_stack.pop();
        result?;
        state.completed_parameters.insert(parameter_id);

        Ok(())
    }
}

#[derive(Default)]
struct DependencyState {
    variables: VariableDependencies,
    parameters: HashSet<ParameterId>,
    completed_parameters: HashSet<ParameterId>,
    parameter_stack: Vec<ParameterId>,
    tables: HashSet<TableId>,
}

#[derive(Default)]
struct ComposedDepthState {
    parameter_depths: HashMap<ParameterId, usize>,
}

impl ComposedDepthState {
    fn check_call_depth(&self, depth: usize) -> Result<(), DependencyError> {
        check_composed_depth(depth)
    }

    fn check_parameter_subtree_depth(
        &self,
        parameter_depth: usize,
        expression_depth: usize,
    ) -> Result<(), DependencyError> {
        let depth = parameter_depth.checked_add(expression_depth).ok_or(
            DependencyError::ComposedDepthExceeded {
                limit: Engine::MAX_COMPOSED_DEPTH,
            },
        )?;
        check_composed_depth(depth)
    }
}

#[derive(Default)]
struct ExpansionState {
    parameter_asts: HashMap<ParameterId, CachedParameterAst>,
    allocated_nodes: usize,
}

impl ExpansionState {
    fn check_call_depth(&self, depth: usize) -> Result<(), DependencyError> {
        check_composed_depth(depth)
    }

    fn check_parameter_subtree_depth(
        &self,
        parameter_depth: usize,
        expression_depth: usize,
    ) -> Result<(), DependencyError> {
        let depth = parameter_depth.checked_add(expression_depth).ok_or(
            DependencyError::ComposedDepthExceeded {
                limit: Engine::MAX_COMPOSED_DEPTH,
            },
        )?;
        check_composed_depth(depth)
    }

    fn reserve_nodes(&mut self, count: usize) -> Result<(), DependencyError> {
        let Some(allocated_nodes) = self.allocated_nodes.checked_add(count) else {
            return Err(DependencyError::ComplexityLimitExceeded {
                limit: Engine::MAX_SIMPLIFIED_AST_NODES,
            });
        };

        if allocated_nodes > Engine::MAX_SIMPLIFIED_AST_NODES {
            return Err(DependencyError::ComplexityLimitExceeded {
                limit: Engine::MAX_SIMPLIFIED_AST_NODES,
            });
        }

        self.allocated_nodes = allocated_nodes;
        Ok(())
    }
}

struct CachedParameterAst {
    ast: AstNode,
    node_count: usize,
    depth: usize,
}

struct ExpandedAst {
    ast: AstNode,
    node_count: usize,
    depth: usize,
}

fn check_composed_depth(depth: usize) -> Result<(), DependencyError> {
    if depth > Engine::MAX_COMPOSED_DEPTH {
        return Err(DependencyError::ComposedDepthExceeded {
            limit: Engine::MAX_COMPOSED_DEPTH,
        });
    }

    Ok(())
}

fn ast_metrics(root: &AstNode) -> (usize, usize) {
    let mut count = 0;
    let mut depth = 0;
    let mut nodes = vec![(root, 1)];

    while let Some((node, node_depth)) = nodes.pop() {
        count += 1;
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

    (count, depth)
}

pub(super) fn collect_variable_dependencies(
    node: &AstNode,
    dependencies: &mut VariableDependencies,
) {
    match node {
        AstNode::Atom(Atom::Var(kind)) => dependencies.insert(*kind),
        AstNode::Atom(_) => {}
        AstNode::UnaryOp { node, .. } => collect_variable_dependencies(node, dependencies),
        AstNode::BinOp { left, right, .. } => {
            collect_variable_dependencies(left, dependencies);
            collect_variable_dependencies(right, dependencies);
        }
        AstNode::Function { arguments, .. } => {
            for argument in arguments {
                collect_variable_dependencies(argument, dependencies);
            }
        }
        AstNode::Lookup(lookup) => collect_variable_dependencies(&lookup.argument, dependencies),
    }
}
