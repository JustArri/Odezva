// The 3D FDTD's update on a GPU. The engine fills in the constants in
// braces before compiling, and each component's update: the grid, the
// sizes of its lists and where ψ of each component and axis lies.
//
// Every component lives in `f` at its index times SIZE plus its point's
// index px + SX·(py + SY·pz); each point's place in the table of
// coefficients alike in `coef`. ψ lives only in the PML slabs, per
// component and axis of differentiation, as the CPU solver keeps it.

const NX: u32 = {NX}u;
const NY: u32 = {NY}u;
const NZ: u32 = {NZ}u;
const SX: u32 = {SX}u;
const SY: u32 = {SY}u;
const SIZE: u32 = {SIZE}u;
const JH: u32 = {JH}u;
const JE: u32 = {JE}u;
const AE: u32 = {AE}u;
const AH: u32 = {AH}u;
const WAVES: u32 = {WAVES}u;
const EW: u32 = {EW}u;

const NONE: u32 = 0xffffffffu;
const HELD: u32 = 0xfffffffeu;
const NEGATE: u32 = 0x80000000u;

struct Step {
    k: u32,
    gather_offset: u32,
    gather_count: u32,
    energy_slot: u32,
}

// Per point along x, then y, then z: 1 / length, the CPML's b and c and
// the point's place among the axis' PML points (NONE outside), and the
// length; at nodes (dual lengths) and at cells.
struct Axis {
    inv_node: f32,
    inv_cell: f32,
    b_node: f32,
    c_node: f32,
    b_cell: f32,
    c_cell: f32,
    slab_node: u32,
    slab_cell: u32,
    len_node: f32,
    len_cell: f32,
}

// A correction's term: `factor` times the 1D grid's value interpolated at
// `index` and the next with `weight`.
struct Term {
    index: u32,
    weight: f32,
    factor: f32,
}

// A 1D grid point's update: x ← a·x − b·(aux[index + 1] − aux[index]);
// or, at a source, its drive; or held.
struct Record {
    a: f32,
    b: f32,
    index: u32,
    drive: u32,
}

@group(0) @binding(0) var<storage, read_write> f: array<f32>;
@group(0) @binding(1) var<storage, read_write> psi: array<f32>;
@group(0) @binding(2) var<storage, read> coef: array<u32>;
// a, b, ε (or μ).
@group(0) @binding(3) var<storage, read> table: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> axes: array<Axis>;
// Per place, H's then E's: its index in `f`, its first term and terms.
@group(0) @binding(5) var<storage, read> targets: array<vec4<u32>>;
@group(0) @binding(6) var<storage, read> terms: array<Term>;
// Ghosts and periodic copies: place (NEGATE set to negate), source.
@group(0) @binding(7) var<storage, read> copies: array<vec2<u32>>;
// The plane waves' 1D grids: every E, then every H.
@group(0) @binding(8) var<storage, read_write> aux: array<f32>;
@group(0) @binding(9) var<storage, read> records: array<Record>;
// Per step of the batch, each wave's source.
@group(0) @binding(10) var<storage, read> drives: array<f32>;
@group(0) @binding(11) var<storage, read> gather_index: array<u32>;
@group(0) @binding(12) var<storage, read_write> gathered: array<f32>;
@group(0) @binding(13) var<storage, read_write> partials: array<f32>;
@group(0) @binding(14) var<uniform> step: Step;

fn inside(p: vec3<u32>) -> bool {
    return p.x >= 1u && p.y >= 1u && p.z >= 1u && p.x <= NX && p.y <= NY && p.z <= NZ;
}

@compute @workgroup_size({WG})
fn update_h(@builtin(global_invocation_id) p: vec3<u32>) {
    if !inside(p) {
        return;
    }
    let i = p.x + SX * (p.y + SY * p.z);
    let rx = axes[p.x];
    let ry = axes[SX + p.y];
    let rz = axes[SX + SY + p.z];
{UPDATE_H}
}

@compute @workgroup_size({WG})
fn update_e(@builtin(global_invocation_id) p: vec3<u32>) {
    if !inside(p) {
        return;
    }
    let i = p.x + SX * (p.y + SY * p.z);
    let rx = axes[p.x];
    let ry = axes[SX + p.y];
    let rz = axes[SX + SY + p.z];
{UPDATE_E}
}

fn incident(place: vec4<u32>) -> f32 {
    var sum = 0.0;
    for (var t = place.y; t < place.y + place.z; t++) {
        let term = terms[t];
        sum += term.factor * ((1.0 - term.weight) * aux[term.index] + term.weight * aux[term.index + 1u]);
    }
    return sum;
}

@compute @workgroup_size(64)
fn correct_h(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= JH {
        return;
    }
    let place = targets[id.x];
    f[place.x] += incident(place);
}

@compute @workgroup_size(64)
fn correct_e(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= JE {
        return;
    }
    let place = targets[JH + id.x];
    f[place.x] += incident(place);
}

fn copy(o: u32) {
    let pair = copies[o];
    var value = f[pair.y];
    if (pair.x & NEGATE) != 0u {
        value = -value;
    }
    f[pair.x & ~NEGATE] = value;
}

{COPIES}

@compute @workgroup_size(64)
fn aux_h(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= AH {
        return;
    }
    let r = records[AE + id.x];
    let k = AE + id.x;
    aux[k] = r.a * aux[k] - r.b * (aux[r.index + 1u] - aux[r.index]);
}

@compute @workgroup_size(64)
fn aux_e(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= AE {
        return;
    }
    let r = records[id.x];
    if r.drive == HELD {
        return;
    }
    if r.drive != NONE {
        aux[id.x] = drives[step.k * WAVES + r.drive];
        return;
    }
    aux[id.x] = r.a * aux[id.x] - r.b * (aux[r.index + 1u] - aux[r.index]);
}

@compute @workgroup_size(256)
fn gather(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= step.gather_count {
        return;
    }
    let o = step.gather_offset + id.x;
    gathered[o] = f[gather_index[o]];
}

var<workgroup> sums: array<f32, 256>;

// ½ ε E² + ½ μ H² over every point's dual cell, one partial sum per
// workgroup; ghosts have no length and add nothing.
@compute @workgroup_size(256)
fn energy(
    @builtin(local_invocation_id) local: vec3<u32>,
    @builtin(workgroup_id) group: vec3<u32>,
) {
    var sum = 0.0;
    var i = group.x * 256u + local.x;
    while i < SIZE {
        let px = i % SX;
        let py = (i / SX) % SY;
        let pz = i / (SX * SY);
        let rx = axes[px];
        let ry = axes[SX + py];
        let rz = axes[SX + SY + pz];
        // E along an axis lies on its cells and on the others' nodes; H the
        // other way round.
        let ex = rx.len_cell * ry.len_node * rz.len_node;
        let ey = rx.len_node * ry.len_cell * rz.len_node;
        let ez = rx.len_node * ry.len_node * rz.len_cell;
        let hx = rx.len_node * ry.len_cell * rz.len_cell;
        let hy = rx.len_cell * ry.len_node * rz.len_cell;
        let hz = rx.len_cell * ry.len_cell * rz.len_node;
        let volumes = array<f32, 6>(ex, ey, ez, hx, hy, hz);
        for (var c = 0u; c < 6u; c++) {
            let v = f[c * SIZE + i];
            if v != 0.0 {
                sum += 0.5 * table[coef[c * SIZE + i]].z * v * v * volumes[c];
            }
        }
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
