//! Lumped elements on the 1D grid: each a sheet on one node, the shared
//! [`odezva_fdtd::elements`] stepping it with the node's E.

use super::grid::Grid;
use crate::data::material::{MaterialId, lossy_metal};
use odezva_fdtd::elements::Lumped;
pub(super) use odezva_fdtd::elements::{Elements, Owner, Run};

/// The lowest frequency a lossy metal's surface admittance is fitted
/// from, as a fraction of the highest.
const SURFACE_BAND: f64 = 1e-4;

/// Where the elements are, m, for the mesh.
pub(super) fn positions(elements: &Elements) -> Vec<f64> {
    elements
        .list
        .iter()
        .map(|element| element.position[2])
        .collect()
}

/// Each sheet's value of a per-node array: E, or the update's coefficient.
pub(super) fn gather(run: &Run, values: &[f64]) -> Vec<f64> {
    run.elements()
        .list
        .iter()
        .map(|element| values[element.node])
        .collect()
}

/// Writes each sheet's E back to its node.
pub(super) fn scatter(run: &Run, sheets: &[f64], e: &mut [f64]) {
    for (element, &value) in run.elements().list.iter().zip(sheets) {
        e[element.node] = value;
    }
}

/// Adds a surface sheet on every node where a lossy metal meets another
/// material, fitted up to `max_frequency` (Hz). `metal` gives a material
/// index's id, name, σ (S/m) and μ_r when it is a lossy metal. Call before
/// [`attach`], which checks their nodes with the rest.
pub(super) fn add_surfaces(
    elements: &mut Elements,
    grid: &Grid,
    metal: impl Fn(usize) -> Option<(MaterialId, String, f64, f64)>,
    max_frequency: f64,
) {
    for i in grid.first..=grid.last {
        if grid.node_pec[i] {
            continue;
        }
        let sides = [i.checked_sub(1), (i < grid.h.len()).then_some(i)];
        let Some((id, name, sigma, mu_r)) = sides
            .into_iter()
            .flatten()
            .find_map(|j| metal(grid.cells[j].material))
        else {
            continue;
        };
        elements.list.push(Lumped::surface(
            id,
            name,
            [0.0, 0.0, grid.x[i]],
            i,
            lossy_metal::fit(sigma, mu_r, max_frequency * SURFACE_BAND, max_frequency),
        ));
    }
}

/// Puts each element on the node nearest its position, which the mesh
/// made a breakpoint, and checks the node can take it: not a perfect
/// conductor, and of a constant, non-dispersive material.
pub(super) fn attach(
    elements: &mut Elements,
    grid: &Grid,
    general: impl Fn(usize) -> bool,
) -> Result<(), String> {
    let mut used: Vec<usize> = Vec::new();
    for element in &mut elements.list {
        if let Owner::Surface(_) = element.owner {
            if general(element.node) {
                return Err(format!(
                    "{} meets a time-varying, space-varying or dispersive material, \
                         which its 1D FDTD surface cannot share a node with; put a constant \
                         material between them",
                    element.what()
                ));
            }
            if used.contains(&element.node) {
                return Err(format!(
                    "{} has an element or port on its face; move it off the metal",
                    element.what()
                ));
            }
            used.push(element.node);
            continue;
        }
        let node = (grid.first..=grid.last)
            .min_by(|&a, &b| {
                (grid.x[a] - element.position[2])
                    .abs()
                    .total_cmp(&(grid.x[b] - element.position[2]).abs())
            })
            .ok_or("the grid has no nodes")?;
        if node == grid.first || node == grid.last {
            return Err(format!(
                "{} lands on the domain's face; move it inside",
                element.what()
            ));
        }
        if grid.node_pec[node] {
            return Err(format!("{} sits on a perfect conductor", element.what()));
        }
        if general(node) {
            return Err(format!(
                "{} sits on a node of a time-varying, space-varying or dispersive \
                     material, which 1D FDTD sheets cannot share; move it to a constant \
                     material",
                element.what()
            ));
        }
        if used.contains(&node) {
            return Err(format!(
                "{} lands on the same node as another element or port; move them apart",
                element.what()
            ));
        }
        used.push(node);
        element.node = node;
    }
    Ok(())
}
