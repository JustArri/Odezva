//! Where the solver's fine box goes, and what it may hold.

use super::super::{
    edges::Edges,
    medium::Materials,
    space::{Space, SpaceSettings},
    subgrid::coupling::Outer,
};
use crate::{
    data::{
        domain::Boundary,
        excitation::ExcitationKind,
        geometry::{Point, Region},
        model::Model,
        output::OutputKind,
    },
    expressions::engine::ExpressionValue,
    jobs::solver::SolverInput,
};
use odezva_fdtd::grid::{End, Line, LineSettings, Target, mesh_lines};

/// The fine box's lines and the coarse grid's, and where the box lies in
/// the coarse lines: its first node and its cells per axis.
pub(in super::super) struct Boxed {
    pub fine: [Line; 3],
    pub coarse: [Line; 3],
    pub origin: [usize; 3],
    pub extent: [usize; 3],
}

/// Refuses what the coarse grid would have to carry: it holds the
/// background, dielectrics, the PML and the boundaries only. A plane
/// wave's and a far field's boxes lie inside the fine box.
pub(in super::super) fn refuse(model: &Model, materials: &Materials) -> Result<(), String> {
    let not = |what: &str| Err(format!("subgridding does not take {what} yet"));
    for excitation in &model.excitations {
        if let ExcitationKind::WaveguidePort { .. } = excitation.kind {
            return not("waveguide ports");
        }
    }
    for output in &model.outputs {
        match &output.kind {
            OutputKind::EnergyBalance {} => return not("energy balances"),
            OutputKind::FieldMonitor { region: None, .. } => {
                return not("monitors of the whole domain: give the monitor a region");
            }
            _ => {}
        }
    }
    let b = &model.domain.boundaries;
    if [b.x_min, b.x_max, b.y_min, b.y_max]
        .into_iter()
        .flatten()
        .chain([b.z_min, b.z_max])
        .any(|boundary| boundary == Boundary::Periodic)
    {
        return not("periodic boundaries");
    }
    let background = &materials.media[materials.background];
    let axis = &materials.axes[0].list[materials.background];
    if background.pec
        || background.sigma > 0.0
        || background.sigma_m > 0.0
        || axis.eps_r.is_varying()
        || axis.mu_r.is_varying()
    {
        return not("a background that conducts or varies");
    }
    Ok(())
}

/// Per axis, the span the fine box must hold: the model's conductors,
/// its sheets, wires, elements and ports, and the outputs' points and
/// regions. Dielectrics may cross the box's surface, since the coarse grid
/// holds them too, but where a plane wave or a far field asks for the
/// background around the model.
pub(in super::super) fn reach(
    model: &Model,
    materials: &Materials,
    edges: &Edges,
    path_ends: &[Point<f64>],
) -> [(f64, f64); 3] {
    let mut reach = [(f64::INFINITY, f64::NEG_INFINITY); 3];
    let mut take = |a: usize, value: f64| {
        reach[a].0 = reach[a].0.min(value);
        reach[a].1 = reach[a].1.max(value);
    };
    let constant = |value: &Option<ExpressionValue>| value.as_ref().and_then(|v| v.constant());
    let point = |p: &Point<ExpressionValue>, take: &mut dyn FnMut(usize, f64)| {
        for (a, value) in [&p.x, &p.y, &p.z].into_iter().enumerate() {
            if let Some(value) = constant(value) {
                take(a, value);
            }
        }
    };
    for output in &model.outputs {
        let region = |r: &Region<ExpressionValue>| [r.min.clone(), r.max.clone()];
        let points: Vec<Point<ExpressionValue>> = match &output.kind {
            OutputKind::FieldProbe { position, .. } => vec![position.clone()],
            OutputKind::FieldMonitor {
                region: Some(r), ..
            } => region(r).to_vec(),
            OutputKind::Current { region: r, .. } => region(r).to_vec(),
            _ => Vec::new(),
        };
        for p in &points {
            point(p, &mut take);
        }
    }
    for p in path_ends {
        for (a, value) in [p.x, p.y, p.z].into_iter().enumerate() {
            if let Some(value) = value {
                take(a, value);
            }
        }
    }
    let surrounded = surrounded(model);
    let boxes = materials
        .objects
        .iter()
        .filter(|(_, _, material)| {
            *material != materials.background && (surrounded || materials.media[*material].pec)
        })
        .map(|(_, bounds, _)| *bounds)
        .chain(materials.resistive.iter().map(|sheet| sheet.bounds));
    for bounds in boxes {
        for a in 0..3 {
            take(a, bounds[a]);
            take(a, bounds[a + 3]);
        }
    }
    for wire in &materials.wires {
        for point in &wire.points {
            for a in 0..3 {
                take(a, point[a]);
            }
        }
    }
    for a in 0..3 {
        for value in edges.breakpoints(a) {
            take(a, value);
        }
    }
    reach
}

/// Whether the model has a plane wave or a far field, whose boxes lie in
/// the background inside the fine box's faces.
pub(in super::super) fn surrounded(model: &Model) -> bool {
    model
        .excitations
        .iter()
        .any(|excitation| matches!(excitation.kind, ExcitationKind::PlaneWave { .. }))
        || model
            .outputs
            .iter()
            .any(|output| matches!(output.kind, OutputKind::FarField { .. }))
}

/// The fine box over `reach` widened by `margin`, and by `cells` of its
/// own cells at least, on the lines of `lines` (the fully fine grid's, PML
/// included). Inside it the coarse grid
/// groups up to `ratio` fine cells, no larger than `near`; outside, it
/// grades up from the box's cells as `settings` allow, to `near` beside
/// the model's reach and `far` beyond.
pub(in super::super) fn boxed(
    lines: &[Line; 3],
    reach: [(f64, f64); 3],
    margin: f64,
    cells: usize,
    (near, far): (f64, f64),
    ratio: usize,
    settings: &LineSettings,
) -> Result<Boxed, String> {
    let names = ["x", "y", "z"];
    let mut fine = Vec::new();
    let mut coarse = Vec::new();
    let mut origin = [0; 3];
    let mut extent = [0; 3];
    for a in 0..3 {
        let line = &lines[a];
        let (low, high) = reach[a];
        if low.partial_cmp(&high).is_none_or(|order| order.is_gt()) {
            return Err("the model has no extent".into());
        }
        let nodes = &line.nodes[line.first..=line.last];
        let tolerance = 1e-9 * (nodes[nodes.len() - 1] - nodes[0]);
        let reaches = || {
            format!(
                "the model with its margin reaches the domain's faces along {}",
                names[a]
            )
        };
        let below = nodes
            .iter()
            .rposition(|&x| x <= low + tolerance)
            .ok_or_else(reaches)?;
        let above = nodes
            .iter()
            .position(|&x| x >= high - tolerance)
            .ok_or_else(reaches)?;
        let Some(first) = nodes.iter().rposition(|&x| x <= low - margin + tolerance) else {
            return Err(reaches());
        };
        let first = first.min(below.checked_sub(cells).ok_or_else(reaches)?);
        let Some(last) = nodes.iter().position(|&x| x >= high + margin - tolerance) else {
            return Err(reaches());
        };
        let last = last.max(above + cells);
        // Two cells of the extent outside, the coarse surface's and one more.
        if first < 2 || last + 2 >= nodes.len() {
            return Err(format!(
                "the model with its margin reaches the domain's faces along {}",
                names[a]
            ));
        }
        let inside = &nodes[first..=last];
        let mut grouped = vec![inside[0]];
        let mut j = 0;
        while j + 1 < inside.len() {
            let mut k = j + 1;
            while k + 1 < inside.len()
                && k - j < ratio
                && inside[k + 1] - inside[j] <= near * (1.0 + 1e-9)
            {
                k += 1;
            }
            grouped.push(inside[k]);
            j = k;
        }
        let (start, end) = (nodes[0], nodes[nodes.len() - 1]);
        let (box_low, box_high) = (grouped[0], grouped[grouped.len() - 1]);
        let mut targets = vec![
            Target {
                start,
                end,
                size: far,
            },
            Target {
                start: low,
                end: high,
                size: near,
            },
        ];
        let first_cell = grouped[1] - grouped[0];
        let last_cell = grouped[grouped.len() - 1] - grouped[grouped.len() - 2];
        targets.push(Target {
            start: box_low,
            end: box_low,
            size: first_cell,
        });
        targets.push(Target {
            start: box_high,
            end: box_high,
            size: last_cell,
        });
        let below = mesh_lines((start, box_low), &[], &[], &targets, settings)?;
        let above = mesh_lines((box_high, end), &[], &[], &targets, settings)?;
        let mut outer: Vec<f64> = below[..below.len() - 1].to_vec();
        origin[a] = line.first + outer.len();
        extent[a] = grouped.len() - 1;
        outer.extend(&grouped);
        outer.extend(&above[1..]);
        if origin[a] < line.first + 2 || above.len() < 3 {
            return Err(format!(
                "the model with its margin reaches the domain's faces along {}",
                names[a]
            ));
        }
        let pml = line.first.max(line.len() - 1 - line.last);
        coarse.push(Line::new(&outer, line.ends, pml));
        fine.push(Line::new(inside, [End::Electric; 2], 0));
    }
    let coarse: [Line; 3] = coarse.try_into().expect("three axes");
    if (0..3).any(|a| coarse[a].first != lines[a].first) {
        return Err("the coarse grid's PML differs from the fine grid's".into());
    }
    Ok(Boxed {
        fine: fine.try_into().expect("three axes"),
        coarse,
        origin,
        extent,
    })
}

/// The coarse grid on `lines` around `fine`, stepping at its time step,
/// or with `local` at its own (`courant` of its limit), as many of the
/// fine box's steps at once as fit, `local` at most: the model's
/// conductors, sheets and wires set aside while it is built, since the
/// box holds them; its dielectrics kept. Returns a note on the local time steps, or why there are none.
pub(in super::super) fn outer(
    input: &SolverInput,
    fine: &Space,
    lines: [Line; 3],
    (origin, extent): ([usize; 3], [usize; 3]),
    materials: &mut Materials,
    settings: &SpaceSettings,
    (local, courant_limit): (Option<usize>, f64),
) -> Result<(Outer, Option<String>), String> {
    let fastest = materials
        .media
        .iter()
        .filter(|medium| !medium.pec)
        .map(|medium| 1.0 / (medium.eps * medium.mu).sqrt())
        .fold(0.0, f64::max);
    let smallest = |line: &Line| line.h.iter().copied().fold(f64::INFINITY, f64::min);
    let sum: f64 = lines.iter().map(|line| smallest(line).powi(-2)).sum();
    let shared = fine.dt * fastest * sum.sqrt();
    let steps = local.map_or(1, |most| ((courant_limit / shared) as usize).clamp(1, most));
    let courant = shared * steps as f64;
    let objects = materials.objects.clone();
    let media = &materials.media;
    materials
        .objects
        .retain(|(_, _, material)| !media[*material].pec);
    let resistive = std::mem::take(&mut materials.resistive);
    let wires = std::mem::take(&mut materials.wires);
    let coarse = Space::new(input, lines, materials, settings, courant);
    materials.objects = objects;
    materials.resistive = resistive;
    materials.wires = wires;
    let coarse = coarse?;
    if (coarse.dt / (steps as f64 * fine.dt) - 1.0).abs() > 1e-9 {
        return Err("the coarse grid steps at another time step than the fine box".into());
    }
    let mut outer = Outer::new(
        coarse,
        fine,
        origin,
        extent,
        (&materials.values, materials.background),
    )?;
    let note = match local {
        None => None,
        Some(_) if steps == 1 => Some(
            "no local time steps: the coarse grid's cells are no larger than the fine box's"
                .to_owned(),
        ),
        Some(_) => Some(outer.localize(fine, steps)?),
    };
    Ok((outer, note))
}
