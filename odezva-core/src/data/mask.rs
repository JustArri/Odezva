//! Masks: grids of cell states that masked arrays read, one state per copy
//! (`book/src/design/grid-masks.md`). Sweeps and optimizations vary them as
//! they vary parameters.

use super::{
    collection::{Collection, Entity, entity_id},
    project::ProjectError,
};
use serde::{Deserialize, Serialize};

entity_id!(MaskId);

/// The most cells a mask holds, as many as an array's copies.
pub const MAX_CELLS: usize = crate::data::copies::MAX_COPIES;

/// The most states a cell may take: one character each, `0`–`9`, `a`–`z`.
pub const MAX_LEVELS: u32 = 36;

/// A grid of cell states.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mask {
    /// Its name, as sweeps and arrays use it; no parameter may have it.
    pub name: String,
    /// Cells per direction: one to three, as the arrays that read it step.
    pub size: Vec<usize>,
    /// States a cell takes, from 0 to `levels - 1`: 2 for on and off.
    #[serde(default = "two")]
    pub levels: u32,
    #[serde(default, skip_serializing_if = "Symmetry::is_none")]
    pub symmetry: Symmetry,
    /// The free cells' states, one character each, in [`Mask::free_cells`]'
    /// order. Empty when creating: every cell in the top state.
    #[serde(default)]
    pub value: String,
}

fn two() -> u32 {
    2
}

/// Cells tied together, so that only one of each set is stored and varied.
/// They act on the first two directions, `i` across and `j` along, and on
/// each layer of a third alike.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Symmetry {
    #[default]
    None,
    /// Cell (i, j) is cell (nᵢ − 1 − i, j).
    MirrorX,
    /// Cell (i, j) is cell (i, nⱼ − 1 − j).
    MirrorY,
    /// Both mirrors.
    MirrorXy,
    /// Cell (i, j) is cell (j, i); a square grid.
    Diagonal,
    /// Quarter turns; a square grid.
    C4,
    /// Quarter turns and mirrors, the square's whole group; a square grid.
    C4v,
}

impl Symmetry {
    fn is_none(&self) -> bool {
        *self == Self::None
    }

    /// Whether it needs a square grid in its first two directions.
    fn square(self) -> bool {
        matches!(self, Self::Diagonal | Self::C4 | Self::C4v)
    }

    /// The cells (i, j) is tied to, itself included, in an `n` × `m` grid.
    fn images(self, (i, j): (usize, usize), (n, m): (usize, usize)) -> Vec<(usize, usize)> {
        let flip_i = |(i, j): (usize, usize)| (n - 1 - i, j);
        let flip_j = |(i, j): (usize, usize)| (i, m - 1 - j);
        let swap = |(i, j): (usize, usize)| (j, i);
        let cell = (i, j);
        match self {
            Self::None => vec![cell],
            Self::MirrorX => vec![cell, flip_i(cell)],
            Self::MirrorY => vec![cell, flip_j(cell)],
            Self::MirrorXy => vec![cell, flip_i(cell), flip_j(cell), flip_i(flip_j(cell))],
            Self::Diagonal => vec![cell, swap(cell)],
            Self::C4 | Self::C4v => {
                // A quarter turn takes (i, j) to (j, n − 1 − i).
                let turn = |(i, j): (usize, usize)| (j, n - 1 - i);
                let mut images = vec![cell];
                for _ in 0..3 {
                    images.push(turn(*images.last().expect("one at least")));
                }
                if self == Self::C4v {
                    let mirrored: Vec<_> = images.iter().map(|&c| flip_i(c)).collect();
                    images.extend(mirrored);
                }
                images
            }
        }
    }
}

/// A cell's character for state `state`.
pub fn state_char(state: u32) -> char {
    char::from_digit(state, MAX_LEVELS).expect("a state below MAX_LEVELS")
}

impl Entity for Mask {
    const KIND: &'static str = "mask";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Mask {
    /// A mask of `size` with every cell in the top state: every copy there.
    pub fn full(
        name: impl Into<String>,
        size: Vec<usize>,
        levels: u32,
        symmetry: Symmetry,
    ) -> Self {
        let mut mask = Self {
            name: name.into(),
            size,
            levels,
            symmetry,
            value: String::new(),
        };
        let free = mask.free_cells().map_or(0, |cells| cells.len());
        mask.value = std::iter::repeat_n(state_char(levels.saturating_sub(1)), free).collect();
        mask
    }

    /// The number of cells.
    pub fn cells(&self) -> usize {
        self.size.iter().product()
    }

    /// A cell's place in the grid's list: `i` fastest, then `j`, then `k`.
    pub fn linear(&self, index: &[usize]) -> usize {
        let mut linear = 0;
        for (axis, &count) in self.size.iter().enumerate().rev() {
            linear = linear * count + index.get(axis).copied().unwrap_or(0);
        }
        linear
    }

    fn index_of(&self, mut linear: usize) -> Vec<usize> {
        self.size
            .iter()
            .map(|&count| {
                let index = linear % count;
                linear /= count;
                index
            })
            .collect()
    }

    /// The free cells in order, each the first of the cells tied to it, as
    /// their places in the grid's list; and, for every cell, the free
    /// cell it takes its state from.
    fn orbits(&self) -> Result<(Vec<usize>, Vec<usize>), String> {
        self.check_shape()?;
        let cells = self.cells();
        let (n, m) = (self.size[0], self.size.get(1).copied().unwrap_or(1));
        let mut owner = vec![usize::MAX; cells];
        let mut free = Vec::new();
        for linear in 0..cells {
            if owner[linear] != usize::MAX {
                continue;
            }
            let index = self.index_of(linear);
            let rest = &index[2.min(index.len())..];
            let j = index.get(1).copied().unwrap_or(0);
            let slot = free.len();
            for (i, j) in self.symmetry.images((index[0], j), (n, m)) {
                let mut image = vec![i];
                if self.size.len() > 1 {
                    image.push(j);
                }
                image.extend_from_slice(rest);
                owner[self.linear(&image)] = slot;
            }
            free.push(linear);
        }
        Ok((free, owner))
    }

    /// The free cells, as their places in the grid's list.
    pub fn free_cells(&self) -> Result<Vec<usize>, String> {
        Ok(self.orbits()?.0)
    }

    fn check_shape(&self) -> Result<(), String> {
        if self.size.is_empty() || self.size.len() > 3 {
            return Err("a mask has one to three directions".into());
        }
        if self.size.contains(&0) {
            return Err("a mask's size must be at least 1 in each direction".into());
        }
        if self
            .size
            .iter()
            .try_fold(1usize, |cells, &count| cells.checked_mul(count))
            .is_none_or(|cells| cells > MAX_CELLS)
        {
            return Err(format!("a mask holds at most {MAX_CELLS} cells"));
        }
        if !(2..=MAX_LEVELS).contains(&self.levels) {
            return Err(format!("`levels` must be from 2 to {MAX_LEVELS}"));
        }
        let mirrors_j = matches!(self.symmetry, Symmetry::MirrorY | Symmetry::MirrorXy);
        if (self.symmetry.square() || mirrors_j) && self.size.len() < 2 {
            return Err(format!(
                "symmetry `{}` needs a mask of two directions",
                self.symmetry.label()
            ));
        }
        if self.symmetry.square() && self.size[0] != self.size[1] {
            return Err(format!(
                "symmetry `{}` needs as many cells in both directions",
                self.symmetry.label()
            ));
        }
        Ok(())
    }

    /// Every cell's state, in the grid's list's order.
    pub fn states(&self) -> Result<Vec<u32>, String> {
        let (free, owner) = self.orbits()?;
        let free_states = self.parse_value(&self.value, free.len())?;
        Ok(owner.into_iter().map(|slot| free_states[slot]).collect())
    }

    /// `value`'s states, which must be one per free cell.
    fn parse_value(&self, value: &str, free: usize) -> Result<Vec<u32>, String> {
        let states: Vec<u32> = value
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| {
                c.to_digit(MAX_LEVELS)
                    .filter(|&state| state < self.levels)
                    .ok_or_else(|| {
                        format!(
                            "`{c}` is no state of a mask with {} levels (0 to {})",
                            self.levels,
                            state_char(self.levels - 1)
                        )
                    })
            })
            .collect::<Result<_, _>>()?;
        if states.len() != free {
            return Err(format!(
                "the value has {} cells; the mask has {free} free cells",
                states.len()
            ));
        }
        Ok(states)
    }

    /// Checks the mask: its shape, levels, symmetry and value.
    pub fn check(&self) -> Result<(), String> {
        self.states().map(|_| ())
    }

    /// The value with whitespace taken out and letters made lower case.
    fn normalized(&mut self) {
        self.value = self
            .value
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| c.to_ascii_lowercase())
            .collect();
    }

    /// This mask with its free cells' states from `states`, every cell's
    /// state: a cell tied to others takes the first one's.
    pub fn with_cell_states(&self, states: &[u32]) -> Result<Mask, String> {
        let free = self.free_cells()?;
        if states.len() != self.cells() {
            return Err("one state per cell".into());
        }
        Ok(Mask {
            value: free
                .iter()
                .map(|&cell| state_char(states[cell].min(self.levels - 1)))
                .collect(),
            ..self.clone()
        })
    }
}

impl Symmetry {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::MirrorX => "mirror-x",
            Self::MirrorY => "mirror-y",
            Self::MirrorXy => "mirror-xy",
            Self::Diagonal => "diagonal",
            Self::C4 => "c4",
            Self::C4v => "c4v",
        }
    }
}

/// A mask as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaskInfo {
    pub id: MaskId,
    #[serde(flatten)]
    pub mask: Mask,
    /// How many cells are free, as many characters as `value` has.
    pub free: usize,
    /// Every cell's state, `i` fastest, then `j`, then `k`.
    pub states: Vec<u32>,
    /// For every cell, the free cell it follows, by its place in `value`.
    pub free_cell: Vec<usize>,
}

/// Fields to change on a mask; absent fields are kept. A new size, levels
/// or symmetry keeps what states it can: the cells of the old grid that
/// stay, each tied set taking its first cell's state, and states above
/// the new levels at the top one. Cells the old grid lacks are on.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaskPatch {
    pub name: Option<String>,
    pub size: Option<Vec<usize>>,
    pub levels: Option<u32>,
    pub symmetry: Option<Symmetry>,
    pub value: Option<String>,
}

/// The project's masks.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Masks {
    pub(crate) items: Collection<MaskId, Mask>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Masks, Mask);

impl Masks {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn get(&self, id: MaskId) -> Option<&Mask> {
        self.items.get(id)
    }

    /// Every mask, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (MaskId, &Mask)> {
        self.items.iter()
    }

    pub fn by_name(&self, name: &str) -> Option<(MaskId, &Mask)> {
        self.iter().find(|(_, mask)| mask.name == name)
    }

    pub fn info(&self, id: MaskId) -> Option<MaskInfo> {
        let mask = self.get(id)?;
        let (free, owner) = mask.orbits().ok()?;
        Some(MaskInfo {
            id,
            mask: mask.clone(),
            free: free.len(),
            states: mask.states().ok()?,
            free_cell: owner,
        })
    }

    pub fn infos(&self) -> Vec<MaskInfo> {
        self.items
            .ids()
            .into_iter()
            .filter_map(|id| self.info(id))
            .collect()
    }

    pub(crate) fn create(&mut self, mut mask: Mask) -> Result<MaskId, ProjectError> {
        mask.name = self.items.check_name(&mask.name, None)?;
        mask.normalized();
        if mask.value.is_empty() && mask.check_shape().is_ok() {
            mask.value =
                Mask::full(&mask.name, mask.size.clone(), mask.levels, mask.symmetry).value;
        }
        mask.check().map_err(ProjectError::InvalidMask)?;
        Ok(self.items.push(mask))
    }

    /// The mask `patch` makes of mask `id`, checked, without storing it.
    pub(crate) fn patched(&self, id: MaskId, patch: &MaskPatch) -> Result<Mask, ProjectError> {
        let old = self.items.get(id).ok_or(ProjectError::MaskNotFound(id))?;
        let mut mask = old.clone();
        if let Some(name) = &patch.name {
            mask.name = self.items.check_name(name, Some(id))?;
        }
        let reshaped = patch.size.as_ref().is_some_and(|size| *size != old.size)
            || patch.levels.is_some_and(|levels| levels != old.levels)
            || patch
                .symmetry
                .is_some_and(|symmetry| symmetry != old.symmetry);
        if reshaped {
            if let Some(size) = &patch.size {
                mask.size = size.clone();
            }
            if let Some(levels) = patch.levels {
                mask.levels = levels;
            }
            if let Some(symmetry) = patch.symmetry {
                mask.symmetry = symmetry;
            }
            let fresh = Mask::full(&mask.name, mask.size.clone(), mask.levels, mask.symmetry);
            mask.value = fresh.value.clone();
            if patch.value.is_none() {
                let old_states = old.states().map_err(ProjectError::InvalidMask)?;
                let top = mask.levels.saturating_sub(1);
                let states: Vec<u32> = (0..mask.cells())
                    .map(|linear| {
                        let index = mask.index_of(linear);
                        let inside = index.len() == old.size.len()
                            && index.iter().zip(&old.size).all(|(i, n)| i < n);
                        if inside {
                            old_states[old.linear(&index)].min(top)
                        } else {
                            top
                        }
                    })
                    .collect();
                if mask.check_shape().is_ok() {
                    mask = mask
                        .with_cell_states(&states)
                        .map_err(ProjectError::InvalidMask)?;
                }
            }
        }
        if let Some(value) = &patch.value {
            mask.value = value.clone();
        }
        mask.normalized();
        mask.check().map_err(ProjectError::InvalidMask)?;
        Ok(mask)
    }

    pub(crate) fn replace(&mut self, id: MaskId, mask: Mask) {
        *self.items.get_mut(id).expect("checked by `patched`") = mask;
    }

    pub(crate) fn delete(&mut self, id: MaskId) -> Result<Mask, ProjectError> {
        self.items.remove(id).ok_or(ProjectError::MaskNotFound(id))
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, mask) in self.iter() {
            mask.check()
                .map_err(|error| format!("mask '{}': {error}", mask.name))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(size: Vec<usize>, symmetry: Symmetry, value: &str) -> Mask {
        Mask {
            name: "m".into(),
            size,
            levels: 2,
            symmetry,
            value: value.into(),
        }
    }

    #[test]
    fn symmetry_ties_cells_and_leaves_the_free_ones() {
        let free = |size: Vec<usize>, symmetry| {
            Mask::full("m", size, 2, symmetry)
                .free_cells()
                .unwrap()
                .len()
        };
        assert_eq!(free(vec![8, 8], Symmetry::None), 64);
        assert_eq!(free(vec![8, 8], Symmetry::MirrorX), 32);
        assert_eq!(free(vec![8, 8], Symmetry::MirrorXy), 16);
        assert_eq!(free(vec![8, 8], Symmetry::Diagonal), 36);
        assert_eq!(free(vec![8, 8], Symmetry::C4), 16);
        assert_eq!(free(vec![8, 8], Symmetry::C4v), 10);
        assert_eq!(free(vec![5, 5], Symmetry::C4v), 6);
        assert_eq!(free(vec![4, 4, 3], Symmetry::C4v), 9);
        assert!(
            Mask::full("m", vec![4, 5], 2, Symmetry::C4)
                .check()
                .is_err()
        );
        assert!(
            Mask::full("m", vec![4], 2, Symmetry::MirrorY)
                .check()
                .is_err()
        );
    }

    #[test]
    fn states_follow_their_free_cells() {
        // A 3 × 3 C4v mask: corners, edges and the center.
        let m = mask(vec![3, 3], Symmetry::C4v, "101");
        assert_eq!(m.states().unwrap(), [1, 0, 1, 0, 1, 0, 1, 0, 1]);
        let row = mask(vec![4], Symmetry::MirrorX, "10");
        assert_eq!(row.states().unwrap(), [1, 0, 0, 1]);
        assert!(mask(vec![3, 3], Symmetry::C4v, "1012").check().is_err());
        assert!(mask(vec![3, 3], Symmetry::C4v, "12").check().is_err());
        let back = m.with_cell_states(&m.states().unwrap()).unwrap();
        assert_eq!(back.value, "101");
    }

    #[test]
    fn a_new_shape_keeps_the_states_it_can() {
        let mut masks = Masks::default();
        let id = masks
            .create(mask(vec![2, 2], Symmetry::None, "1001"))
            .unwrap();
        let grown = masks
            .patched(
                id,
                &MaskPatch {
                    size: Some(vec![3, 2]),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(grown.value, "101011");
        let tied = masks
            .patched(
                id,
                &MaskPatch {
                    symmetry: Some(Symmetry::MirrorX),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(tied.value, "10");
    }
}
