// The 2D FDTD's update on a GPU. The engine fills in the constants in
// braces before compiling: the grid, the systems it steps and the sizes
// of its lists.
//
// Every component lives in `f` at its index times SIZE plus its point's
// index p + SX·q; ψ alike in `psi`, and each point's place in the table of
// coefficients alike in `coef`.

const NX: u32 = {NX}u;
const NZ: u32 = {NZ}u;
const SX: u32 = {SX}u;
const SIZE: u32 = {SIZE}u;
const TE: bool = {TE};
const TM: bool = {TM};
const WALLS: u32 = {WALLS}u;
const JH: u32 = {JH}u;
const JE: u32 = {JE}u;
const BATCH: u32 = {BATCH}u;
const EW: u32 = {EW}u;

const EX: u32 = 0u;
const EY: u32 = 1u;
const EZ: u32 = 2u;
const HX: u32 = 3u;
const HY: u32 = 4u;
const HZ: u32 = 5u;

// ψ: the field and the axis of its derivative.
const PSI_EYX: u32 = 0u;
const PSI_EYZ: u32 = 1u;
const PSI_HXZ: u32 = 2u;
const PSI_HZX: u32 = 3u;
const PSI_EXZ: u32 = 4u;
const PSI_EZX: u32 = 5u;
const PSI_HYX: u32 = 6u;
const PSI_HYZ: u32 = 7u;

// An axis point's flags: inside the PML on its node, on its cell.
const NODE: u32 = 1u;
const CELL: u32 = 2u;

struct Step {
    k: u32,
    gather_offset: u32,
    gather_count: u32,
    energy_slot: u32,
}

// Per point along x, then along z: 1 / dual length at the node, 1 / size
// of the cell, and the CPML's b and a at each.
struct Axis {
    inv_node: f32,
    inv_cell: f32,
    node_b: f32,
    node_a: f32,
    cell_b: f32,
    cell_a: f32,
    flags: u32,
    pad: u32,
}

@group(0) @binding(0) var<storage, read_write> f: array<f32>;
@group(0) @binding(1) var<storage, read_write> psi: array<f32>;
// Per point, its update's coefficients' place in `table`: a and b.
@group(0) @binding(2) var<storage, read> coef: array<u32>;
@group(0) @binding(12) var<storage, read> table: array<vec2<f32>>;
@group(0) @binding(3) var<storage, read> axes: array<Axis>;
// Per wall: target, first term, terms, factor; then per term: source, weight.
@group(0) @binding(4) var<storage, read> walls: array<u32>;
// H's correction targets, then E's.
@group(0) @binding(5) var<storage, read> targets: array<u32>;
// BATCH steps of H's values, then BATCH of E's.
@group(0) @binding(6) var<storage, read> deltas: array<f32>;
@group(0) @binding(7) var<storage, read> gather_index: array<u32>;
@group(0) @binding(8) var<storage, read_write> gathered: array<f32>;
@group(0) @binding(9) var<storage, read> energy_weight: array<f32>;
@group(0) @binding(10) var<storage, read_write> partials: array<f32>;
@group(0) @binding(11) var<uniform> step: Step;

fn at(c: u32, i: u32) -> u32 {
    return c * SIZE + i;
}

fn coefficients(c: u32, i: u32) -> vec2<f32> {
    return table[coef[c * SIZE + i]];
}

@compute @workgroup_size(16, 16)
fn update_h(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = id.x;
    let q = id.y;
    if p < 1u || p > NX || q < 1u || q > NZ {
        return;
    }
    let i = p + SX * q;
    let ax = axes[p];
    let az = axes[SX + q];
    if TE {
        // Hₓ sits on z cells, H_z on x cells.
        if q < NZ {
            let d = (f[at(EY, i + SX)] - f[at(EY, i)]) * az.inv_cell;
            let k = at(HX, i);
            let ab = coefficients(HX, i);
            let b = ab.y;
            var h = ab.x * f[k] + b * d;
            if (az.flags & CELL) != 0u {
                let s = az.cell_b * psi[at(PSI_HXZ, i)] + az.cell_a * d;
                psi[at(PSI_HXZ, i)] = s;
                h += b * s;
            }
            f[k] = h;
        }
        if p < NX {
            let d = (f[at(EY, i + 1u)] - f[at(EY, i)]) * ax.inv_cell;
            let k = at(HZ, i);
            let ab = coefficients(HZ, i);
            let b = ab.y;
            var h = ab.x * f[k] - b * d;
            if (ax.flags & CELL) != 0u {
                let s = ax.cell_b * psi[at(PSI_HZX, i)] + ax.cell_a * d;
                psi[at(PSI_HZX, i)] = s;
                h -= b * s;
            }
            f[k] = h;
        }
    }
    if TM && p < NX && q < NZ {
        let dz = (f[at(EX, i + SX)] - f[at(EX, i)]) * az.inv_cell;
        let dx = (f[at(EZ, i + 1u)] - f[at(EZ, i)]) * ax.inv_cell;
        let k = at(HY, i);
        let ab = coefficients(HY, i);
            let b = ab.y;
        var h = ab.x * f[k] + b * (dx - dz);
        if (ax.flags & CELL) != 0u {
            let s = ax.cell_b * psi[at(PSI_HYX, i)] + ax.cell_a * dx;
            psi[at(PSI_HYX, i)] = s;
            h += b * s;
        }
        if (az.flags & CELL) != 0u {
            let s = az.cell_b * psi[at(PSI_HYZ, i)] + az.cell_a * dz;
            psi[at(PSI_HYZ, i)] = s;
            h -= b * s;
        }
        f[k] = h;
    }
}

@compute @workgroup_size(16, 16)
fn update_e(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = id.x;
    let q = id.y;
    if p < 1u || p > NX || q < 1u || q > NZ {
        return;
    }
    let i = p + SX * q;
    let ax = axes[p];
    let az = axes[SX + q];
    if TE {
        let dz = (f[at(HX, i)] - f[at(HX, i - SX)]) * az.inv_node;
        let dx = (f[at(HZ, i)] - f[at(HZ, i - 1u)]) * ax.inv_node;
        let k = at(EY, i);
        let ab = coefficients(EY, i);
            let b = ab.y;
        var e = ab.x * f[k] + b * (dz - dx);
        if (ax.flags & NODE) != 0u {
            let s = ax.node_b * psi[at(PSI_EYX, i)] + ax.node_a * dx;
            psi[at(PSI_EYX, i)] = s;
            e -= b * s;
        }
        if (az.flags & NODE) != 0u {
            let s = az.node_b * psi[at(PSI_EYZ, i)] + az.node_a * dz;
            psi[at(PSI_EYZ, i)] = s;
            e += b * s;
        }
        f[k] = e;
    }
    if TM {
        // Eₓ sits on x cells, E_z on z cells.
        if p < NX {
            let dz = (f[at(HY, i)] - f[at(HY, i - SX)]) * az.inv_node;
            let k = at(EX, i);
            let ab = coefficients(EX, i);
            let b = ab.y;
            var e = ab.x * f[k] - b * dz;
            if (az.flags & NODE) != 0u {
                let s = az.node_b * psi[at(PSI_EXZ, i)] + az.node_a * dz;
                psi[at(PSI_EXZ, i)] = s;
                e -= b * s;
            }
            f[k] = e;
        }
        if q < NZ {
            let dx = (f[at(HY, i)] - f[at(HY, i - 1u)]) * ax.inv_node;
            let k = at(EZ, i);
            let ab = coefficients(EZ, i);
            let b = ab.y;
            var e = ab.x * f[k] + b * dx;
            if (ax.flags & NODE) != 0u {
                let s = ax.node_b * psi[at(PSI_EZX, i)] + ax.node_a * dx;
                psi[at(PSI_EZX, i)] = s;
                e += b * s;
            }
            f[k] = e;
        }
    }
}

// Conductors' walls: H takes the rest of its update from the open part.
@compute @workgroup_size(64)
fn walls_h(@builtin(global_invocation_id) id: vec3<u32>) {
    let w = id.x;
    if w >= WALLS {
        return;
    }
    let dest = walls[4u * w];
    let first = walls[4u * w + 1u];
    let count = walls[4u * w + 2u];
    let factor = bitcast<f32>(walls[4u * w + 3u]);
    var curl = 0.0;
    for (var t = 0u; t < count; t++) {
        let o = 4u * WALLS + 2u * (first + t);
        curl += bitcast<f32>(walls[o + 1u]) * f[walls[o]];
    }
    f[dest] += factor * curl;
}

@compute @workgroup_size(64)
fn correct_h(@builtin(global_invocation_id) id: vec3<u32>) {
    let j = id.x;
    if j >= JH {
        return;
    }
    f[targets[j]] += deltas[step.k * JH + j];
}

@compute @workgroup_size(64)
fn correct_e(@builtin(global_invocation_id) id: vec3<u32>) {
    let j = id.x;
    if j >= JE {
        return;
    }
    f[targets[JH + j]] += deltas[BATCH * JH + step.k * JE + j];
}

// Periodic axes: H's ghost cells before E steps, and E's last node after.
@compute @workgroup_size(64)
fn wrap_h_x(@builtin(global_invocation_id) id: vec3<u32>) {
    let q = id.x;
    if q > NZ {
        return;
    }
    for (var n = 0u; n < 2u; n++) {
        let c = select(HY, HZ, n == 0u);
        f[at(c, SX * q)] = f[at(c, NX - 1u + SX * q)];
        f[at(c, NX + SX * q)] = f[at(c, 1u + SX * q)];
    }
}

@compute @workgroup_size(64)
fn wrap_h_z(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = id.x;
    if p > NX {
        return;
    }
    for (var n = 0u; n < 2u; n++) {
        let c = select(HY, HX, n == 0u);
        f[at(c, p)] = f[at(c, p + SX * (NZ - 1u))];
        f[at(c, p + SX * NZ)] = f[at(c, p + SX)];
    }
}

@compute @workgroup_size(64)
fn wrap_e_x(@builtin(global_invocation_id) id: vec3<u32>) {
    let q = id.x;
    if q > NZ {
        return;
    }
    f[at(EY, NX + SX * q)] = f[at(EY, 1u + SX * q)];
    f[at(EZ, NX + SX * q)] = f[at(EZ, 1u + SX * q)];
}

@compute @workgroup_size(64)
fn wrap_e_z(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = id.x;
    if p > NX {
        return;
    }
    f[at(EY, p + SX * NZ)] = f[at(EY, p + SX)];
    f[at(EX, p + SX * NZ)] = f[at(EX, p + SX)];
}

@compute @workgroup_size(256)
fn gather(@builtin(global_invocation_id) id: vec3<u32>) {
    let j = id.x;
    if j >= step.gather_count {
        return;
    }
    let o = step.gather_offset + j;
    gathered[o] = f[gather_index[o]];
}

var<workgroup> sums: array<f32, 256>;

// Σ weight · value² over every component, one partial sum per workgroup.
@compute @workgroup_size(256)
fn energy(
    @builtin(local_invocation_id) local: vec3<u32>,
    @builtin(workgroup_id) group: vec3<u32>,
) {
    var sum = 0.0;
    var i = group.x * 256u + local.x;
    while i < 6u * SIZE {
        let v = f[i];
        sum += energy_weight[i] * v * v;
        i += EW * 256u;
    }
    sums[local.x] = sum;
    workgroupBarrier();
    for (var width = 128u; width > 0u; width >>= 1u) {
        if local.x < width {
            sums[local.x] += sums[local.x + width];
        }
        workgroupBarrier();
    }
    if local.x == 0u {
        partials[step.energy_slot * EW + group.x] = sums[0];
    }
}
