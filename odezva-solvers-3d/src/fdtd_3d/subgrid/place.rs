//! Where the solver's fine box goes, and what it may hold.

use super::super::{
    edges::Edges,
    medium::Materials,
    space::{Space, SpaceSettings, time_step},
    subgrid::{
        boxes::Child,
        cluster::{Planned, Tree},
        coupling::Outer,
    },
};
use crate::{
    data::{
        domain::Boundary,
        excitation::{ExcitationKind, PortRegion},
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
    /// Whether the box reaches a face of the domain.
    pub reaches: bool,
}

/// Refuses what the coarse grid would have to carry: it holds the
/// background, dielectrics, the PML and the boundaries only. A plane
/// wave's and a far field's boxes lie inside the fine box.
pub(in super::super) fn refuse(model: &Model, materials: &Materials) -> Result<(), String> {
    let not = |what: &str| Err(format!("subgridding does not take {what} yet"));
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
    let reached = faces(model);
    for (a, sides) in reached.iter().enumerate() {
        for (side, &reaches) in sides.iter().enumerate() {
            let face = [
                b.x_min,
                b.x_max,
                b.y_min,
                b.y_max,
                Some(b.z_min),
                Some(b.z_max),
            ][2 * a + side];
            if reaches && face == Some(Boundary::Magnetic) {
                return not("a waveguide port that takes the fine box to a magnetic face");
            }
        }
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

/// Per axis and end, whether the fine box reaches the domain's face: a
/// waveguide port's face, PML and all, and across a port without a region
/// its face's tangents too, since the port takes the whole face.
pub(in super::super) fn faces(model: &Model) -> [[bool; 2]; 3] {
    let mut faces = [[false; 2]; 3];
    for excitation in &model.excitations {
        if let ExcitationKind::WaveguidePort { face, region, .. } = &excitation.kind {
            let side = if face.is_min() { 0 } else { 1 };
            faces[face.axis().index()][side] = true;
            if region.is_none() {
                for axis in face.tangents() {
                    faces[axis.index()] = [true; 2];
                }
            }
        }
    }
    faces
}

/// Per axis, the span the fine box must hold: the model's conductors,
/// its sheets, wires, elements and ports, the ports' regions, and the
/// outputs' points and regions. Dielectrics may cross the box's surface, since the coarse grid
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
    for excitation in &model.excitations {
        if let ExcitationKind::WaveguidePort {
            region: Some(PortRegion::Rectangle(r)),
            ..
        } = &excitation.kind
        {
            point(&r.min, &mut take);
            point(&r.max, &mut take);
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

/// The outputs' points: probes, and the corners and middles of monitors'
/// and current loops' regions, which no box may hold.
pub(in super::super) fn output_points(model: &Model) -> Vec<[f64; 3]> {
    let constant = |value: &Option<ExpressionValue>| value.as_ref().and_then(|v| v.constant());
    let point =
        |p: &Point<ExpressionValue>| Some([constant(&p.x)?, constant(&p.y)?, constant(&p.z)?]);
    let mut points = Vec::new();
    for output in &model.outputs {
        match &output.kind {
            OutputKind::FieldProbe { position, .. } => points.extend(point(position)),
            OutputKind::FieldMonitor {
                region: Some(r), ..
            }
            | OutputKind::Current { region: r, .. } => {
                if let (Some(low), Some(high)) = (point(&r.min), point(&r.max)) {
                    for k in 0..27 {
                        let pick = |a: usize, j: usize| match j {
                            0 => low[a],
                            1 => (low[a] + high[a]) / 2.0,
                            _ => high[a],
                        };
                        points.push([pick(0, k % 3), pick(1, k / 3 % 3), pick(2, k / 9)]);
                    }
                }
            }
            _ => {}
        }
    }
    points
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
/// the model's reach and `far` beyond. Where `faces` says so, the box runs
/// on to the domain's face, its PML and all: the coarse grid takes the
/// same first cell there, so both grids' PML cells are the same. It runs
/// on to an electric face of `walls` too where it would come closer to it
/// than its two cells, as a board on its ground does, and to an open face
/// of `open` that the model reaches, as a ground plane that runs out
/// through the PML does.
#[allow(clippy::too_many_arguments)]
pub(in super::super) fn boxed(
    lines: &[Line; 3],
    reach: [(f64, f64); 3],
    faces: [[bool; 2]; 3],
    walls: [[bool; 2]; 3],
    open: [[bool; 2]; 3],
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
    let mut faces = faces;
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
        let low_side = || -> Result<usize, String> {
            let below = nodes
                .iter()
                .rposition(|&x| x <= low + tolerance)
                .ok_or_else(reaches)?;
            let Some(first) = nodes.iter().rposition(|&x| x <= low - margin + tolerance) else {
                return Err(reaches());
            };
            let first = first.min(below.checked_sub(cells).ok_or_else(reaches)?);
            // Two cells of the extent outside, the coarse surface's and one more.
            if first < 2 {
                return Err(reaches());
            }
            Ok(first)
        };
        let high_side = || -> Result<usize, String> {
            let above = nodes
                .iter()
                .position(|&x| x >= high - tolerance)
                .ok_or_else(reaches)?;
            let Some(last) = nodes.iter().position(|&x| x >= high + margin - tolerance) else {
                return Err(reaches());
            };
            let last = last.max(above + cells);
            if last + 2 >= nodes.len() {
                return Err(reaches());
            }
            Ok(last)
        };
        let first = match faces[a][0] {
            true => 0,
            false => match low_side() {
                Err(_) if walls[a][0] || (open[a][0] && low <= nodes[0] + tolerance) => {
                    faces[a][0] = true;
                    0
                }
                side => side?,
            },
        };
        let last = match faces[a][1] {
            true => nodes.len() - 1,
            false => match high_side() {
                Err(_)
                    if walls[a][1]
                        || (open[a][1] && high >= nodes[nodes.len() - 1] - tolerance) =>
                {
                    faces[a][1] = true;
                    nodes.len() - 1
                }
                side => side?,
            },
        };
        let [to_low, to_high] = faces[a];
        if first >= last {
            return Err(reaches());
        }
        let inside = &nodes[first..=last];
        // A face the box reaches keeps its first fine cell as a coarse one,
        // so the PML that `Line` grows from it is the same on both grids.
        let mut grouped = vec![inside[0]];
        let mut j = 0;
        if to_low && inside.len() > 1 {
            grouped.push(inside[1]);
            j = 1;
        }
        let stop = if to_high && inside.len() - 1 > j {
            inside.len() - 2
        } else {
            inside.len() - 1
        };
        while j < stop {
            let mut k = j + 1;
            while k < stop && k - j < ratio && inside[k + 1] - inside[j] <= near * (1.0 + 1e-9) {
                k += 1;
            }
            grouped.push(inside[k]);
            j = k;
        }
        if stop < inside.len() - 1 {
            grouped.push(inside[inside.len() - 1]);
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
        let pml = line.first.max(line.len() - 1 - line.last);
        let open = |side: usize| line.ends[side] == End::Open;
        let below = match to_low {
            true => vec![box_low],
            false => mesh_lines((start, box_low), &[], &[], &targets, settings)?,
        };
        let above = match to_high {
            true => vec![box_high],
            false => mesh_lines((box_high, end), &[], &[], &targets, settings)?,
        };
        let mut outer: Vec<f64> = below[..below.len() - 1].to_vec();
        origin[a] = match to_low {
            true => 0,
            false => line.first + outer.len(),
        };
        extent[a] = grouped.len() - 1
            + if to_low && open(0) { pml } else { 0 }
            + if to_high && open(1) { pml } else { 0 };
        outer.extend(&grouped);
        outer.extend(&above[1..]);
        if (!to_low && origin[a] < line.first + 2) || (!to_high && above.len() < 3) {
            return Err(reaches());
        }
        coarse.push(Line::new(&outer, line.ends, pml));
        let ends = [0, 1].map(|side| match faces[a][side] {
            true => line.ends[side],
            false => End::Electric,
        });
        fine.push(Line::new(inside, ends, pml));
    }
    if faces.iter().flatten().all(|&reaches| reaches) {
        return Err("the fine box would fill the domain".into());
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
        reaches: faces.iter().flatten().any(|&reaches| reaches),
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

/// Removes the items of `list` that `keep` refuses, with their places.
fn set_aside<T>(list: &mut Vec<T>, keep: impl Fn(usize) -> bool) -> Vec<(usize, T)> {
    let mut aside = Vec::new();
    let mut kept = Vec::new();
    for (k, item) in std::mem::take(list).into_iter().enumerate() {
        if keep(k) {
            kept.push(item);
        } else {
            aside.push((k, item));
        }
    }
    *list = kept;
    aside
}

/// Puts back what `set_aside` removed, in its places.
fn put_back<T>(list: &mut Vec<T>, aside: Vec<(usize, T)>) {
    for (k, item) in aside {
        list.insert(k, item);
    }
}

/// Why grids could not be built, and the box that could not, if one.
pub(in super::super) struct Refusal {
    pub why: String,
    pub planned: Option<Box<Planned>>,
}

impl From<String> for Refusal {
    fn from(why: String) -> Self {
        Self { why, planned: None }
    }
}

/// The solver's grid on `lines` and its boxes, each on its lines, each
/// holding none of its boxes' features; a box holds its own wires and the
/// sheets that reach it. Every grid steps at the finest one's time step
/// (`courant` of its limit), or with `local` each at its own: the grid at
/// its limit, a box at as many steps per parent step as its limit asks.
pub(in super::super) fn grids(
    input: &SolverInput,
    lines: [Line; 3],
    trees: Vec<Tree>,
    materials: &mut Materials,
    settings: &SpaceSettings,
    (courant, local): (f64, bool),
) -> Result<(Space, Vec<Child>), Refusal> {
    let own = time_step(&lines, materials, courant);
    let dt = match local {
        true => own,
        false => trees
            .iter()
            .flat_map(Tree::all)
            .map(|tree| time_step(&tree.lines, materials, courant))
            .fold(own, f64::min),
    };
    let planned: Vec<&Planned> = trees.iter().map(|tree| &tree.planned).collect();
    let grid = build(
        input,
        lines,
        &planned,
        None,
        materials,
        settings,
        (courant, dt),
    )?;
    let children = trees
        .into_iter()
        .map(|tree| child(input, tree, &grid, materials, settings, (courant, local)))
        .collect::<Result<_, _>>()?;
    Ok((grid, children))
}

/// A grid on `lines` at time step `dt`, without the features of
/// `children`; a box's (`own`) with its own wires and the sheets that reach
/// it.
fn build(
    input: &SolverInput,
    lines: [Line; 3],
    children: &[&Planned],
    own: Option<&Planned>,
    materials: &mut Materials,
    settings: &SpaceSettings,
    (courant, dt): (f64, f64),
) -> Result<Space, String> {
    let boxed = |list: fn(&Planned) -> &Vec<usize>, k: usize| {
        children.iter().any(|planned| list(planned).contains(&k))
    };
    let reaches = |b: &[f64; 6]| {
        own.is_none_or(|own| (0..3).all(|a| b[a] <= own.span[a].1 && own.span[a].0 <= b[a + 3]))
    };
    let bounds: Vec<[f64; 6]> = materials.resistive.iter().map(|s| s.bounds).collect();
    let objects_aside = set_aside(&mut materials.objects, |k| !boxed(|p| &p.objects, k));
    let nodes_aside = set_aside(&mut materials.object_nodes, |k| !boxed(|p| &p.objects, k));
    let sheets_aside = set_aside(&mut materials.resistive, |k| {
        !boxed(|p| &p.sheets, k) && reaches(&bounds[k])
    });
    let wires_aside = set_aside(&mut materials.wires, |k| {
        !boxed(|p| &p.wires, k) && own.is_none_or(|own| own.wires.contains(&k))
    });
    let courant = courant * dt / time_step(&lines, materials, courant);
    let space = Space::new(input, lines, materials, settings, courant);
    put_back(&mut materials.objects, objects_aside);
    put_back(&mut materials.object_nodes, nodes_aside);
    put_back(&mut materials.resistive, sheets_aside);
    put_back(&mut materials.wires, wires_aside);
    let space = space?;
    if (space.dt / dt - 1.0).abs() > 1e-9 {
        return Err("a box steps at another time step than its parent".into());
    }
    Ok(space)
}

/// Box `tree` inside `parent`, with its boxes: at its parent's time step,
/// or with `local` at as many steps per parent step as its limit asks.
fn child(
    input: &SolverInput,
    tree: Tree,
    parent: &Space,
    materials: &mut Materials,
    settings: &SpaceSettings,
    (courant, local): (f64, bool),
) -> Result<Child, Refusal> {
    let own = tree.planned.clone();
    let refuse = |why: String| {
        let mm = |(low, high): (f64, f64)| format!("{:.1}–{:.1}", low * 1e3, high * 1e3);
        Refusal {
            why: format!(
                "the box over x {}, y {}, z {} mm: {why}",
                mm(own.span[0]),
                mm(own.span[1]),
                mm(own.span[2])
            ),
            planned: Some(Box::new(own.clone())),
        }
    };
    let steps = match local {
        true => (parent.dt / time_step(&tree.lines, materials, courant) - 1e-9)
            .ceil()
            .max(1.0) as usize,
        false => 1,
    };
    let dt = parent.dt / steps as f64;
    let planned: Vec<&Planned> = tree.children.iter().map(|tree| &tree.planned).collect();
    let space = build(
        input,
        tree.lines,
        &planned,
        Some(&tree.planned),
        materials,
        settings,
        (courant, dt),
    )
    .map_err(refuse)?;
    let children = tree
        .children
        .into_iter()
        .map(|tree| child(input, tree, &space, materials, settings, (courant, local)))
        .collect::<Result<_, _>>()?;
    let mut origin = [0; 3];
    let mut extent = [0; 3];
    for a in 0..3 {
        let line = &parent.lines[a];
        let tolerance = 1e-9 * (line.nodes[line.last] - line.nodes[line.first]);
        let at = |x: f64| {
            line.nodes
                .iter()
                .position(|&node| (node - x).abs() <= tolerance)
                .ok_or_else(|| "a box's face lies off its parent's lines".to_owned())
        };
        let nodes = &space.lines[a].nodes;
        let (first, last) = (
            at(nodes[0]).map_err(refuse)?,
            at(nodes[nodes.len() - 1]).map_err(refuse)?,
        );
        origin[a] = first;
        extent[a] = last - first;
    }
    Child::new(
        space,
        parent,
        (origin, extent),
        (&materials.values, materials.background),
        steps,
        children,
    )
    .map_err(refuse)
}
