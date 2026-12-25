use super::{ChangeSet, Engine, EngineError, EvaluationError, evaluation::EvaluationState};
use crate::expressions::{
    ExpressionId, Real, Span, TableId,
    ast::{AstNode, Column},
    lexer::{TokenKind, lex},
    parser::parse_expression,
};
use std::sync::Arc;

/// A named grid of constant expressions, which `interp` and `spline` read
/// by column: `rows[r][c]` is the cell of row `r` in column `c`.
#[derive(Debug, Clone)]
pub struct Table {
    pub(super) name: String,
    pub(super) description: String,
    pub(super) columns: Vec<String>,
    pub(super) rows: Vec<Vec<ExpressionId>>,
}

impl Table {
    pub const MAX_COLUMNS: usize = 16;

    pub const MIN_ROWS: usize = 2;

    pub const MAX_ROWS: usize = 10_000;

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn rows(&self) -> &[Vec<ExpressionId>] {
        &self.rows
    }

    fn cells(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.rows.iter().flatten().copied()
    }
}

/// What a table edit changes; `None` keeps it.
#[derive(Debug, Default, Clone)]
pub struct TableEdit {
    pub name: Option<String>,
    pub description: Option<String>,
    /// New column names. With as many as before and no `rows`, a changed name
    /// renames the column in the expressions that read it.
    pub columns: Option<Vec<String>>,
    pub rows: Option<Vec<Vec<String>>>,
}

impl Engine {
    pub fn tables(&self) -> impl Iterator<Item = (TableId, &Table)> {
        self.tables.iter().map(|(&id, table)| (id, table))
    }

    pub fn table(&self, id: TableId) -> Option<&Table> {
        self.tables.get(&id)
    }

    pub fn table_id(&self, name: &str) -> Option<TableId> {
        self.table_by_name.get(name).copied()
    }

    /// The expressions that read table `id`, by name: other tables' cells
    /// and parameters included, its own cells too.
    pub fn references_to_table(&self, id: TableId) -> Vec<ExpressionId> {
        let Some(table) = self.tables.get(&id) else {
            return Vec::new();
        };
        let mut users: Vec<_> = self
            .expressions_naming_table(&table.name)
            .into_iter()
            .collect();
        users.sort_unstable();
        users
    }

    pub fn create_table(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    ) -> Result<(TableId, ChangeSet), EngineError> {
        let name = name.into();
        self.check_parameter_name(&name)?;
        check_shape(&columns, &rows)?;

        let id = TableId(self.next_table_id);
        self.next_table_id += 1;
        let mut created = Vec::new();
        let rows = rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|source| {
                        let cell = self.create_cell(source, id);
                        created.push(cell);
                        cell
                    })
                    .collect()
            })
            .collect();
        self.tables.insert(
            id,
            Table {
                name: name.clone(),
                description: description.into(),
                columns,
                rows,
            },
        );
        self.table_by_name.insert(name.clone(), id);

        let users = self.expressions_naming_table(&name);
        let changes = ChangeSet {
            created_expressions: created.clone(),
            ..ChangeSet::default()
        };
        Ok((
            id,
            self.finish_changes(changes, created.into_iter().chain(users), []),
        ))
    }

    pub fn update_table(&mut self, id: TableId, edit: TableEdit) -> Result<ChangeSet, EngineError> {
        let table = self.tables.get(&id).ok_or(EngineError::InvalidTableId)?;
        let old_name = table.name.clone();
        let old_columns = table.columns.clone();
        let name = edit.name.clone().unwrap_or_else(|| old_name.clone());
        if name != old_name {
            self.check_parameter_name(&name)?;
        }
        let columns = edit.columns.clone().unwrap_or_else(|| old_columns.clone());
        let sources = match &edit.rows {
            Some(rows) => rows.clone(),
            None if columns.len() != old_columns.len() => {
                return Err(EngineError::TableShape(
                    "a table given a different number of columns needs its rows too".into(),
                ));
            }
            None => table
                .rows
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|cell| self.expressions[cell].source.clone())
                        .collect()
                })
                .collect(),
        };
        check_shape(&columns, &sources)?;

        // Column renames in place, then the table's own name.
        let mut renames: Vec<(String, String, String)> = Vec::new();
        if edit.rows.is_none() && columns.len() == old_columns.len() {
            for (old, new) in old_columns.iter().zip(&columns) {
                if old != new {
                    renames.push((old_name.clone(), old.clone(), new.clone()));
                }
            }
        }
        let mut changes = ChangeSet::default();
        let mut invalidated = Vec::new();
        let rewritten = self.rewrite_columns(&old_name, &name, &renames);
        changes.updated_expressions.extend(&rewritten);
        invalidated.extend(rewritten);

        // Cells: kept where the shape allows, sources set, the rest
        // created or deleted.
        let old_rows = std::mem::take(&mut self.tables.get_mut(&id).expect("exists").rows);
        let mut rows = Vec::with_capacity(sources.len());
        for (r, row) in sources.into_iter().enumerate() {
            let mut cells = Vec::with_capacity(row.len());
            for (c, source) in row.into_iter().enumerate() {
                match old_rows.get(r).and_then(|old| old.get(c)) {
                    Some(&cell) => {
                        if self.expressions[&cell].source != source {
                            let parsed = self.parse_resolved(&source);
                            let expression = self.expressions.get_mut(&cell).expect("a cell");
                            expression.source = source;
                            expression.parsed = parsed;
                            changes.updated_expressions.push(cell);
                            invalidated.push(cell);
                        }
                        cells.push(cell);
                    }
                    None => {
                        let cell = self.create_cell(source, id);
                        changes.created_expressions.push(cell);
                        invalidated.push(cell);
                        cells.push(cell);
                    }
                }
            }
            rows.push(cells);
        }
        for (r, row) in old_rows.iter().enumerate() {
            for (c, &cell) in row.iter().enumerate() {
                if rows.get(r).and_then(|row| row.get(c)).is_none() {
                    self.expressions.remove(&cell);
                    self.low_expr_id = self.low_expr_id.min(cell.0);
                    changes.deleted_expressions.push(cell);
                }
            }
        }

        let table = self.tables.get_mut(&id).expect("exists");
        table.rows = rows;
        table.columns = columns;
        if let Some(description) = edit.description {
            table.description = description;
        }
        if name != old_name {
            table.name = name.clone();
            self.table_by_name.remove(&old_name);
            self.table_by_name.insert(name.clone(), id);
        }
        // Every reader sees new numbers, or a name that now resolves.
        invalidated.extend(self.expressions_naming_table(&name));
        invalidated.extend(self.expressions_naming_table(&old_name));
        Ok(self.finish_changes(changes, invalidated, []))
    }

    pub fn delete_table(&mut self, id: TableId) -> Result<ChangeSet, EngineError> {
        let table = self.tables.remove(&id).ok_or(EngineError::InvalidTableId)?;
        self.table_by_name.remove(&table.name);
        let deleted: Vec<_> = table.cells().collect();
        for cell in &deleted {
            self.expressions.remove(cell);
            self.low_expr_id = self.low_expr_id.min(cell.0);
        }
        let users = self.expressions_naming_table(&table.name);
        let changes = ChangeSet {
            deleted_expressions: deleted,
            ..ChangeSet::default()
        };
        Ok(self.finish_changes(changes, users, []))
    }

    fn create_cell(&mut self, source: String, table: TableId) -> ExpressionId {
        let id = self.create_expression_internal(source, None);
        self.expressions.get_mut(&id).expect("created").table = Some(table);
        id
    }

    /// The expressions whose source reads table `name`.
    pub(super) fn expressions_naming_table(&self, name: &str) -> Vec<ExpressionId> {
        self.expressions
            .iter()
            .filter(|(_, expression)| {
                expression.parsed.as_ref().is_ok_and(|parsed| {
                    let mut columns = Vec::new();
                    lookup_columns(&parsed.ast_root, &mut columns);
                    columns.iter().any(|column| column.table == name)
                })
            })
            .map(|(&id, _)| id)
            .collect()
    }

    /// Rewrites `old_table.column` to `new_table.column`, with each
    /// `(table, old, new)` of `renames` renaming a column. Returns the
    /// expressions rewritten.
    fn rewrite_columns(
        &mut self,
        old_table: &str,
        new_table: &str,
        renames: &[(String, String, String)],
    ) -> Vec<ExpressionId> {
        if old_table == new_table && renames.is_empty() {
            return Vec::new();
        }
        let mut rewritten = Vec::new();
        for id in self.expressions_naming_table(old_table) {
            let expression = self.expressions.get_mut(&id).expect("listed");
            let Ok(parsed) = &expression.parsed else {
                continue;
            };
            let mut columns = Vec::new();
            lookup_columns(&parsed.ast_root, &mut columns);
            let mut edits: Vec<(Span, String)> = columns
                .into_iter()
                .filter(|column| column.table == old_table)
                .filter_map(|column| {
                    let name = renames
                        .iter()
                        .find(|(_, old, _)| *old == column.column)
                        .map_or(column.column.as_str(), |(_, _, new)| new.as_str());
                    let text = format!("{new_table}.{name}");
                    (text != column.text()).then(|| {
                        let end = column.span.end + 1 + column.column.len();
                        (
                            Span {
                                start: column.span.start,
                                end,
                            },
                            text,
                        )
                    })
                })
                .collect();
            if edits.is_empty() {
                continue;
            }
            edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
            for (span, text) in edits {
                expression.source.replace_range(span.start..span.end, &text);
            }
            rewritten.push(id);
        }
        for id in &rewritten {
            let parsed = self.parse_resolved(&self.expressions[id].source.clone());
            self.expressions.get_mut(id).expect("listed").parsed = parsed;
        }
        rewritten
    }

    /// A column's values, its cells evaluated: each must have a constant
    /// value, and the table must not read itself.
    pub(super) fn column_values(
        &mut self,
        column: &Column,
        state: &mut EvaluationState,
        call_depth: usize,
    ) -> Result<Arc<[Real]>, EvaluationError> {
        let (id, index) = self.find_column(column)?;
        if state.table_stack.contains(&id) {
            return Err(EvaluationError::Table(format!(
                "table `{}` reads itself",
                column.table
            )));
        }
        let cells: Vec<_> = self.tables[&id].rows.iter().map(|row| row[index]).collect();
        state.table_stack.push(id);
        let mut values = Vec::with_capacity(cells.len());
        let mut result = Ok(());
        for (row, cell) in cells.into_iter().enumerate() {
            match self.eval_expression_internal(cell, state, call_depth + 1) {
                Ok(_) => match self.cell_value(column, row, cell) {
                    Ok(value) => values.push(value),
                    Err(error) => {
                        result = Err(error);
                        break;
                    }
                },
                Err(error) => {
                    result = Err(EvaluationError::Table(format!(
                        "{} row {}: {error}",
                        column.text(),
                        row + 1
                    )));
                    break;
                }
            }
        }
        state.table_stack.pop();
        result.map(|()| values.into())
    }

    /// A column's values, from its cells' evaluations.
    pub fn column_data(&self, column: &Column) -> Result<Arc<[Real]>, EngineError> {
        Ok(self.cached_column(column)?)
    }

    /// A column's values from the cells' evaluations, which must be done.
    pub(super) fn cached_column(&self, column: &Column) -> Result<Arc<[Real]>, EvaluationError> {
        let (id, index) = self.find_column(column)?;
        self.tables[&id]
            .rows
            .iter()
            .enumerate()
            .map(|(row, cells)| self.cell_value(column, row, cells[index]))
            .collect()
    }

    fn find_column(&self, column: &Column) -> Result<(TableId, usize), EvaluationError> {
        let id = self
            .table_by_name
            .get(&column.table)
            .copied()
            .ok_or_else(|| {
                EvaluationError::Table(format!("there is no table `{}`", column.table))
            })?;
        let index = self.tables[&id]
            .columns
            .iter()
            .position(|name| *name == column.column)
            .ok_or_else(|| {
                EvaluationError::Table(format!(
                    "table `{}` has no column `{}`",
                    column.table, column.column
                ))
            })?;
        Ok((id, index))
    }

    fn cell_value(
        &self,
        column: &Column,
        row: usize,
        cell: ExpressionId,
    ) -> Result<Real, EvaluationError> {
        let expression = &self.expressions[&cell];
        let at = || format!("{} row {}", column.text(), row + 1);
        match &expression.evaluation {
            Some(Ok(value)) if expression.variables.is_none_or(|used| used.is_constant()) => {
                Ok(*value)
            }
            Some(Ok(_)) => Err(EvaluationError::Table(format!(
                "{} varies; a table's cells must be constant",
                at()
            ))),
            Some(Err(error)) => Err(EvaluationError::Table(format!("{}: {error}", at()))),
            None => Err(EvaluationError::Table(format!("{} is not evaluated", at()))),
        }
    }
}

/// The columns that `interp` and `spline` read in `node`.
pub(crate) fn lookup_columns<'a>(node: &'a AstNode, out: &mut Vec<&'a Column>) {
    match node {
        AstNode::Atom(_) => {}
        AstNode::UnaryOp { node, .. } => lookup_columns(node, out),
        AstNode::BinOp { left, right, .. } => {
            lookup_columns(left, out);
            lookup_columns(right, out);
        }
        AstNode::Function { arguments, .. } => {
            for argument in arguments {
                lookup_columns(argument, out);
            }
        }
        AstNode::Lookup(lookup) => {
            lookup_columns(&lookup.argument, out);
            out.push(&lookup.key);
            out.push(&lookup.value);
        }
    }
}

/// The table names an expression source reads; empty when it does not
/// parse.
pub fn tables_read(source: &str) -> Vec<String> {
    let Ok(ast) = parse_expression(source) else {
        return Vec::new();
    };
    let mut columns = Vec::new();
    lookup_columns(&ast, &mut columns);
    let mut names: Vec<_> = columns.into_iter().map(|c| c.table.clone()).collect();
    names.sort();
    names.dedup();
    names
}

pub(super) fn check_shape(columns: &[String], rows: &[Vec<String>]) -> Result<(), EngineError> {
    let shape = |message: String| Err(EngineError::TableShape(message));
    if columns.is_empty() || columns.len() > Table::MAX_COLUMNS {
        return shape(format!(
            "a table has 1 to {} columns, not {}",
            Table::MAX_COLUMNS,
            columns.len()
        ));
    }
    for (i, name) in columns.iter().enumerate() {
        let identifier = matches!(
            lex(name).as_deref(),
            Ok([token]) if token.kind == TokenKind::Ident
        );
        if !identifier {
            return shape(format!(
                "column name `{name}` is no identifier (letters, digits and `_`, not starting with a digit)"
            ));
        }
        if columns[..i].contains(name) {
            return shape(format!("two columns are named `{name}`"));
        }
    }
    if rows.len() < Table::MIN_ROWS || rows.len() > Table::MAX_ROWS {
        return shape(format!(
            "a table has {} to {} rows, not {}",
            Table::MIN_ROWS,
            Table::MAX_ROWS,
            rows.len()
        ));
    }
    if let Some((r, row)) = rows
        .iter()
        .enumerate()
        .find(|(_, row)| row.len() != columns.len())
    {
        return shape(format!(
            "row {} has {} cells, not one per column ({})",
            r + 1,
            row.len(),
            columns.len()
        ));
    }
    Ok(())
}
