use crate::{
    data::field::ExprInfo,
    expressions::{Real, TableId},
};
use serde::{Deserialize, Deserializer, Serialize};

/// A table to create: a named grid of constant expressions, which
/// `interp(x, t.key, t.value)` and `spline(x, t.key, t.value)` read by
/// column.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Column names, identifiers unique in the table: 1 to 16.
    pub columns: Vec<String>,
    /// 2 to 10 000 rows of one expression per column. A cell may name
    /// parameters, never a variable; a plain number may be sent as one.
    #[serde(deserialize_with = "cells")]
    pub rows: Vec<Vec<String>>,
}

/// Fields to change on a table; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TablePatch {
    pub name: Option<String>,
    pub description: Option<String>,
    /// New column names. As many as before and no `rows` renames columns
    /// in place, in the expressions that read them too; another count
    /// needs `rows`.
    pub columns: Option<Vec<String>>,
    #[serde(default, deserialize_with = "optional_cells")]
    pub rows: Option<Vec<Vec<String>>>,
}

/// A table as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableInfo {
    pub id: TableId,
    pub name: String,
    pub description: String,
    pub columns: Vec<String>,
    /// Each row's cells, with their values.
    pub rows: Vec<Vec<ExprInfo>>,
    /// Per column, whether it can be a key: every cell a constant value,
    /// strictly rising or strictly falling.
    pub keys: Vec<bool>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Cell {
    Source(String),
    Number(Real),
}

impl From<Cell> for String {
    fn from(cell: Cell) -> Self {
        match cell {
            Cell::Source(source) => source,
            Cell::Number(value) => value.to_string(),
        }
    }
}

fn cells<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Vec<String>>, D::Error> {
    let rows = Vec::<Vec<Cell>>::deserialize(deserializer)?;
    Ok(rows
        .into_iter()
        .map(|row| row.into_iter().map(String::from).collect())
        .collect())
}

fn optional_cells<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<Vec<String>>>, D::Error> {
    let rows = Option::<Vec<Vec<Cell>>>::deserialize(deserializer)?;
    Ok(rows.map(|rows| {
        rows.into_iter()
            .map(|row| row.into_iter().map(String::from).collect())
            .collect()
    }))
}
