// The 3D FDTD's update on a GPU. The engine fills in the constants in
// braces before compiling, and each component's update: the grid, the
// sizes of its lists and where ψ of each component and axis lies.
//
// Every component lives in `f` at its index times SIZE plus its point's
// index px + SX·(py + SY·pz); each point's place in the table of
// coefficients alike in `coef`, two to a word when NARROW. ψ lives only in the PML slabs, per
// component and axis of differentiation, as the CPU solver keeps it.

const NX: u32 = {NX}u;
const NY: u32 = {NY}u;
const NZ: u32 = {NZ}u;
const SX: u32 = {SX}u;
// The update's workgroups along x, y and z; more along z step the 1D grids.
const GX: u32 = {GX}u;
const GY: u32 = {GY}u;
const GZ: u32 = {GZ}u;
const SY: u32 = {SY}u;
const SIZE: u32 = {SIZE}u;
const JH: u32 = {JH}u;
const JE: u32 = {JE}u;
const AE: u32 = {AE}u;
const AH: u32 = {AH}u;
const WAVES: u32 = {WAVES}u;
const EW: u32 = {EW}u;
const WALLS: u32 = {WALLS}u;
const WALLS_H: u32 = {WALLS_H}u;
const GE: u32 = {GE}u;
const GH: u32 = {GH}u;
// The general points' values per step after the waves' drives.
const GV: u32 = {GV}u;
// Elements, discrete ports and sources; a step's drives in all; where the
// sheets' E lie in `lumped`.
const SHEETS: u32 = {SHEETS}u;
const ROW: u32 = {ROW}u;
const FREE: u32 = {FREE}u;
// Lossy metals' surfaces, and where their places lie in `lumped`.
const SURFACES: u32 = {SURFACES}u;
const SURFACE_LIST: u32 = {SURFACE_LIST}u;
// Words per conductor's wall and per sheet, and the longest sheet state.
const WALL_WORDS: u32 = 6u;
const SHEET_WORDS: u32 = 8u;
const SHEET_STATE: u32 = 32u;
// A sheet's flag: stepped by its map, held at its drive, or solved on the
// CPU.
const MAPPED: u32 = 0u;
const PINNED: u32 = 1u;
const SOLVED: u32 = 2u;
const DT: f32 = {DT};
// The straight wires in `lumped` (see `wire_words`): their segments',
// nodes' and given E edges' counts, where each's words lie, and their
// currents and charges.
const WIRE_SEGMENTS: u32 = {WIRE_SEGMENTS}u;
const WIRE_NODES: u32 = {WIRE_NODES}u;
const WIRE_EDGES: u32 = {WIRE_EDGES}u;
const SEGMENT_AT: u32 = {SEGMENT_AT}u;
const WIRE_NODE_AT: u32 = {WIRE_NODE_AT}u;
const EDGE_AT: u32 = {EDGE_AT}u;
const CURRENT_AT: u32 = {CURRENT_AT}u;
const CHARGE_AT: u32 = {CHARGE_AT}u;
const MIDDLE_AT: u32 = {MIDDLE_AT}u;
const FIELD_AT: u32 = {FIELD_AT}u;
const NARROW: bool = {NARROW};
// Whether the corrections read a Bloch-periodic run's feed samples, from
// SAMPLES_AT in a step's drives, rather than the 1D grids.
const BLOCH: bool = {BLOCH};
const SAMPLES_AT: u32 = {SAMPLES_AT}u;

const NONE: u32 = 0xffffffffu;
const HELD: u32 = 0xfffffffeu;
const NEGATE: u32 = 0x80000000u;

struct Step {
    k: u32,
    gather_offset: u32,
    gather_count: u32,
    energy_slot: u32,
    // The field set: 1 for a Bloch-periodic run's imaginary part.
    part: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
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
// Periodic copies: place, source.
@group(0) @binding(7) var<storage, read> copies: array<vec2<u32>>;
// The plane waves' 1D grids: every E, then every H.
@group(0) @binding(8) var<storage, read_write> aux: array<f32>;
@group(0) @binding(9) var<storage, read> records: array<Record>;
// Per step of the batch, each wave's source, the general points' values
// that change in time, each sheet's drive and the varying sheets' maps.
@group(0) @binding(10) var<storage, read> drives: array<f32>;
@group(0) @binding(11) var<storage, read> gather_index: array<u32>;
@group(0) @binding(12) var<storage, read_write> gathered: array<f32>;
@group(0) @binding(13) var<storage, read_write> partials: array<f32>;
@group(0) @binding(14) var<uniform> step: Step;
// Conductors' walls: WALLS headers (target, first term, count, factor,
// its surface's place in `lumped` or NONE, unused), then the terms (E,
// weight). The first WALLS_H are H's; the rest the E points that faces
// borrowing area add to, their terms H.
@group(0) @binding(15) var<storage, read> walls: array<u32>;
// The general points, E's then H's: 12 words each (target, first term,
// term count, nonlinear, ε or μ, dt σ/2, ε₀χ⁽²⁾, ε₀χ⁽³⁾, and where its
// values that change in time lie in each step's drives, NONE if they do
// not), then their terms, 8 words each (kind: 0 Debye, 1 pole pair,
// 2 Lorentz or Drude; then its coefficients).
@group(0) @binding(16) var<storage, read> general: array<u32>;
// Per point its flux, the field before the update and E⊥²; then per term
// its two values (P and the last P, or P's real and imaginary parts).
@group(0) @binding(17) var<storage, read_write> state: array<f32>;
// The sheets' headers (E's place, g, cb, state size, where the map's
// coefficients lie here and in a step's drives, either NONE, where the
// state lies, pinned), their maps (α, c, A, a) and states, the sheets' E
// as the update left it; then per lossy metal's surface its target,
// weight, term count and terms (R, the current's own share, the H
// values'), then its state (H after the last step, the step's middle H,
// the wall's E, the currents); last, the surfaces' places.
@group(0) @binding(18) var<storage, read_write> lumped: array<u32>;
// A Bloch-periodic run's other field set, which its wraps turn into `f`'s.
@group(0) @binding(19) var<storage, read_write> other: array<f32>;

// The place in the table of the point at `t` in `f`.
fn place_of(t: u32) -> u32 {
    if NARROW {
        return (coef[t >> 1u] >> ((t & 1u) * 16u)) & 0xffffu;
    }
    return coef[t];
}

fn inside(p: vec3<u32>) -> bool {
    return p.x >= 1u && p.y >= 1u && p.z >= 1u && p.x <= NX && p.y <= NY && p.z <= NZ;
}

// The place among the 1D grids' points of an invocation in the workgroups
// past the grid's.
fn beyond(group: vec3<u32>, local: u32) -> u32 {
    return (((group.z - GZ) * GY + group.y) * GX + group.x) * {WG_SIZE}u + local;
}

// The 1D grids' H, with the grid's H: they share nothing.
@compute @workgroup_size({WG})
fn update_h(
    @builtin(global_invocation_id) p: vec3<u32>,
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) local: u32,
) {
    if group.z >= GZ {
        aux_h(beyond(group, local));
        return;
    }
    if !inside(p) {
        return;
    }
    let i = p.x + SX * (p.y + SY * p.z);
    let rx = axes[p.x];
    let ry = axes[SX + p.y];
    let rz = axes[SX + SY + p.z];
{UPDATE_H}
}

// The 1D grids' E, with the grid's E: the H corrections, which read the
// 1D grids' E, are done, and the E corrections read only their H.
@compute @workgroup_size({WG})
fn update_e(
    @builtin(global_invocation_id) p: vec3<u32>,
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) local: u32,
) {
    if group.z >= GZ {
        aux_e(beyond(group, local));
        return;
    }
    if !inside(p) {
        return;
    }
    let i = p.x + SX * (p.y + SY * p.z);
    let rx = axes[p.x];
    let ry = axes[SX + p.y];
    let rz = axes[SX + SY + p.z];
{UPDATE_E}
}

// Conductors' walls: H takes the rest of its update from the open part.
@compute @workgroup_size(64)
fn walls_h(@builtin(global_invocation_id) id: vec3<u32>) {
    let w = id.x;
    if w >= WALLS_H {
        return;
    }
    let h = WALL_WORDS * w;
    let first = walls[h + 1u];
    let count = walls[h + 2u];
    var curl = 0.0;
    for (var t = 0u; t < count; t++) {
        let o = WALL_WORDS * WALLS + 2u * (first + t);
        curl += bitcast<f32>(walls[o + 1u]) * f[walls[o]];
    }
    // A lossy metal's wall: its currents' memory, weighted.
    let surface = walls[h + 4u];
    if surface != NONE {
        let terms = lumped[surface + 2u];
        let currents = surface + 6u + 3u * terms;
        var memory = 0.0;
        for (var t = 0u; t < terms; t++) {
            memory += real(lumped[surface + 3u + 3u * t]) * real(lumped[currents + t]);
        }
        curl += real(lumped[surface + 1u]) * memory;
    }
    f[walls[h]] += bitcast<f32>(walls[h + 3u]) * curl;
}

// The E points around faces that lend area: their part of the update.
@compute @workgroup_size(64)
fn walls_e(@builtin(global_invocation_id) id: vec3<u32>) {
    let w = WALLS_H + id.x;
    if w >= WALLS {
        return;
    }
    let h = WALL_WORDS * w;
    let first = walls[h + 1u];
    let count = walls[h + 2u];
    var curl = 0.0;
    for (var t = 0u; t < count; t++) {
        let o = WALL_WORDS * WALLS + 2u * (first + t);
        curl += bitcast<f32>(walls[o + 1u]) * f[walls[o]];
    }
    f[walls[h]] += bitcast<f32>(walls[h + 3u]) * curl;
}

// A lossy metal's surface after H's corrections: the wall's E it met over
// the step, for the energy balance, and its currents for the next.
@compute @workgroup_size(64)
fn surfaces_h(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= SURFACES {
        return;
    }
    let o = lumped[SURFACE_LIST + id.x];
    let terms = lumped[o + 2u];
    let s = o + 3u + 3u * terms;
    let before = real(lumped[s]);
    let after = f[lumped[o]];
    var memory = 0.0;
    var resistance = 0.0;
    for (var t = 0u; t < terms; t++) {
        let r = real(lumped[o + 3u + 3u * t]);
        memory += r * real(lumped[s + 3u + t]);
        resistance += r;
    }
    let middle = (before + after) / 2.0;
    lumped[s + 1u] = bitcast<u32>(middle);
    lumped[s + 2u] = bitcast<u32>(resistance * middle - memory);
    for (var t = 0u; t < terms; t++) {
        let current = real(lumped[s + 3u + t]);
        let next = real(lumped[o + 4u + 3u * t]) * current
            + real(lumped[o + 5u + 3u * t]) * (before + after);
        lumped[s + 3u + t] = bitcast<u32>(next);
    }
    lumped[s] = bitcast<u32>(after);
}

// Before a step, each diode's and circuit's E as the CPU solved it from
// the last step's, sent as its drive.
@compute @workgroup_size(64)
fn solved_e(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = id.x;
    if k >= SHEETS || lumped[SHEET_WORDS * k + 7u] != SOLVED {
        return;
    }
    let h = SHEET_WORDS * k;
    f[lumped[h]] = drives[step.k * ROW + WAVES + GV + k] / real(lumped[h + 1u]);
}

// Word `w` of a sheet's coefficients: at `coef` in `lumped`, or where they
// vary in time, at `moving` in this step's drives.
fn coefficient(w: u32, coef: u32, moving: u32) -> f32 {
    if moving != NONE {
        return drives[step.k * ROW + WAVES + GV + SHEETS + moving + w];
    }
    return real(lumped[coef + w]);
}

// A sheet after E's update: E⁺ = (free − cb β)/(1 + cb α), β = c·x + drive
// (or E⁺ = drive, pinned), x⁺ = A x + a E⁺, the sheet's E being g times
// its edge's.
@compute @workgroup_size(64)
fn sheets_e(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = id.x;
    if k >= SHEETS {
        return;
    }
    let h = SHEET_WORDS * k;
    let place = lumped[h];
    let g = real(lumped[h + 1u]);
    let cb = real(lumped[h + 2u]);
    let n = lumped[h + 3u];
    let coef = lumped[h + 4u];
    let moving = lumped[h + 5u];
    let s = lumped[h + 6u];
    let free = g * f[place];
    lumped[FREE + k] = bitcast<u32>(free);
    // A diode or a circuit: the CPU solves it from `free`, and its E comes
    // back before the next step.
    if lumped[h + 7u] == SOLVED {
        return;
    }
    let drive = drives[step.k * ROW + WAVES + GV + k];
    var beta = drive;
    for (var j = 0u; j < n; j++) {
        beta += coefficient(1u + j, coef, moving) * real(lumped[s + j]);
    }
    var e = drive;
    if lumped[h + 7u] == MAPPED {
        e = (free - cb * beta) / (1.0 + cb * coefficient(0u, coef, moving));
    }
    var next: array<f32, SHEET_STATE>;
    for (var i = 0u; i < n; i++) {
        var sum = coefficient(1u + n + n * n + i, coef, moving) * e;
        for (var j = 0u; j < n; j++) {
            sum += coefficient(1u + n + n * i + j, coef, moving) * real(lumped[s + j]);
        }
        next[i] = sum;
    }
    for (var i = 0u; i < n; i++) {
        lumped[s + i] = bitcast<u32>(next[i]);
    }
    f[place] = e / g;
}

fn real(word: u32) -> f32 {
    return bitcast<f32>(word);
}

// Keeps point k's field before the update and, for nonlinear E, the
// squares of the other two E components, each averaged over its four
// neighbors.
fn keep(k: u32) {
    let at = general[12u * k];
    state[4u * k + 1u] = f[at];
    if general[12u * k + 3u] == 0u {
        return;
    }
    let c = at / SIZE;
    let i = at % SIZE;
    let strides = array<u32, 3>(1u, SX, SX * SY);
    let su = strides[c];
    var transverse = 0.0;
    for (var t = 0u; t < 3u; t++) {
        if t == c {
            continue;
        }
        let base = t * SIZE;
        let st = strides[t];
        let a = f[base + i - su];
        let b = f[base + i];
        let d = f[base + i + st - su];
        let e = f[base + i + st];
        transverse += (a * a + b * b + d * d + e * e) / 4.0;
    }
    state[4u * k + 2u] = transverse;
}

// Before the step, E's and H's alike: E does not change before its update.
@compute @workgroup_size(64)
fn keep_all(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < GE + GH {
        keep(id.x);
    }
}

// Steps point k from the drive the fixed update took, x⁺ = a x + b s, as
// the CPU's general update does.
fn advance(k: u32) {
    let o = 12u * k;
    let at = general[o];
    let first = general[o + 1u];
    let count = general[o + 2u];
    let slot = general[o + 8u];
    var value = real(general[o + 4u]);
    var half_loss = real(general[o + 5u]);
    let values = step.k * ROW + WAVES + slot;
    if slot != NONE {
        value = drives[values];
        half_loss = drives[values + 1u];
    }
    let old = state[4u * k + 1u];
    let entry = table[place_of(at)];
    let drive = (f[at] - entry.x * old) / entry.y;
    let flux = state[4u * k] + DT * drive;
    var numerator = flux - half_loss * old;
    var denominator = value + half_loss;
    let terms = 12u * (GE + GH);
    let states = 4u * (GE + GH);
    for (var t = first; t < first + count; t++) {
        let w = terms + 8u * t;
        let s = states + 2u * t;
        let kind = general[w];
        var c = vec4<f32>(
            real(general[w + 1u]),
            real(general[w + 2u]),
            real(general[w + 3u]),
            real(general[w + 4u]),
        );
        if slot != NONE {
            let v = values + 2u + 4u * (t - first);
            c = vec4<f32>(drives[v], drives[v + 1u], drives[v + 2u], drives[v + 3u]);
        }
        let c0 = c.x;
        let c1 = c.y;
        let c2 = c.z;
        let c3 = c.w;
        if kind == 0u {
            numerator -= c0 * state[s] + c1 * old;
            denominator += c1;
        } else if kind == 1u {
            numerator -= 2.0 * (c0 * state[s] - c1 * state[s + 1u] + c2 * old);
            denominator += 2.0 * c2;
        } else {
            let next = c0 * state[s] + c1 * state[s + 1u] + c2 * old;
            state[s + 1u] = state[s];
            state[s] = next;
            numerator -= next;
        }
    }
    var field = numerator / denominator;
    if general[o + 3u] != 0u {
        // E with denominator E + ε₀(χ⁽²⁾E² + χ⁽³⁾(E² + E⊥²)E) = numerator,
        // by Newton's method from the linear solution.
        let chi2 = real(general[o + 6u]);
        let chi3 = real(general[o + 7u]);
        let transverse = state[4u * k + 2u];
        for (var n = 0u; n < 30u; n++) {
            let residual = denominator * field + chi2 * field * field
                + chi3 * (field * field + transverse) * field - numerator;
            let slope = denominator + 2.0 * chi2 * field + chi3 * (3.0 * field * field + transverse);
            let step = residual / slope;
            field -= step;
            if abs(step) <= 1e-7 * abs(field) {
                break;
            }
        }
    }
    let sum = field + old;
    state[4u * k] = flux - half_loss * sum;
    for (var t = first; t < first + count; t++) {
        let w = terms + 8u * t;
        let s = states + 2u * t;
        let kind = general[w];
        var c = vec4<f32>(
            real(general[w + 1u]),
            real(general[w + 2u]),
            real(general[w + 3u]),
            real(general[w + 4u]),
        );
        if slot != NONE {
            let v = values + 2u + 4u * (t - first);
            c = vec4<f32>(drives[v], drives[v + 1u], drives[v + 2u], drives[v + 3u]);
        }
        let c0 = c.x;
        let c1 = c.y;
        let c2 = c.z;
        let c3 = c.w;
        if kind == 0u {
            state[s] = c0 * state[s] + c1 * sum;
        } else if kind == 1u {
            let re = c0 * state[s] - c1 * state[s + 1u] + c2 * sum;
            let im = c0 * state[s + 1u] + c1 * state[s] + c3 * sum;
            state[s] = re;
            state[s + 1u] = im;
        }
    }
    f[at] = field;
}

@compute @workgroup_size(64)
fn general_e(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < GE {
        advance(id.x);
    }
}

@compute @workgroup_size(64)
fn general_h(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x < GH {
        advance(GE + id.x);
    }
}

fn incident(place: vec4<u32>) -> f32 {
    var sum = 0.0;
    for (var t = place.y; t < place.y + place.z; t++) {
        let term = terms[t];
        if BLOCH {
            sum += term.factor * drives[step.k * ROW + SAMPLES_AT + term.index];
            continue;
        }
        sum += term.factor * ((1.0 - term.weight) * aux[term.index] + term.weight * aux[term.index + 1u]);
    }
    return sum;
}

@compute @workgroup_size(64)
fn correct_h(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= JH {
        return;
    }
    let place = targets[step.part * (JH + JE) + id.x];
    f[place.x] += incident(place);
}

@compute @workgroup_size(64)
fn correct_e(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= JE {
        return;
    }
    let place = targets[step.part * (JH + JE) + JH + id.x];
    f[place.x] += incident(place);
}

// A source with NEGATE set gives its value negated: a half run's image.
fn copy(o: u32) {
    let pair = copies[o];
    let value = f[pair.y & ~NEGATE];
    f[pair.x] = select(value, -value, (pair.y & NEGATE) != 0u);
}

// A Bloch-periodic run's wrap: `f` (the real part) and `other` take
// their source's values turned by e^{∓jφ}, as (cos φ, ∓ sin φ).
fn wrap(o: u32, c: f32, s: f32) {
    let pair = copies[o];
    let a = f[pair.y];
    let b = other[pair.y];
    f[pair.x] = a * c + b * s;
    other[pair.x] = b * c - a * s;
}

{COPIES}

fn aux_h(j: u32) {
    if j >= AH {
        return;
    }
    let r = records[AE + j];
    let k = AE + j;
    aux[k] = r.a * aux[k] - r.b * (aux[r.index + 1u] - aux[r.index]);
}

fn aux_e(j: u32) {
    if j >= AE {
        return;
    }
    let r = records[j];
    if r.drive == HELD {
        return;
    }
    if r.drive != NONE {
        aux[j] = drives[step.k * ROW + r.drive];
        return;
    }
    aux[j] = r.a * aux[j] - r.b * (aux[r.index + 1u] - aux[r.index]);
}

var<workgroup> sums: array<f32, 256>;

// What the recording reads after a step: the energy in the first EW
// workgroups when the step sums it, then the gathered values.
@compute @workgroup_size(256)
fn record(
    @builtin(local_invocation_id) local: vec3<u32>,
    @builtin(workgroup_id) group: vec3<u32>,
) {
    var first = 0u;
    if step.energy_slot != NONE {
        if group.x < EW {
            energy(local.x, group.x);
            return;
        }
        first = EW;
    }
    let id = (group.x - first) * 256u + local.x;
    if id < step.gather_count {
        let o = step.gather_offset + id;
        // Past the fields, what `lumped` holds.
        let index = gather_index[o];
        if index >= 6u * SIZE {
            gathered[o] = real(lumped[index - 6u * SIZE]);
        } else {
            gathered[o] = f[index];
        }
    }
}

// ½ ε E² + ½ μ H² over every point's dual cell, one partial sum per
// workgroup; ghosts have no length and add nothing.
fn energy(local: u32, group: u32) {
    var sum = 0.0;
    var i = group * 256u + local;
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
                sum += 0.5 * table[place_of(c * SIZE + i)].z * v * v * volumes[c];
            }
        }
        i += EW * 256u;
    }
    // The straight wires' L' I²/2 and Q²/2C.
    var j = group * 256u + local;
    while j < WIRE_SEGMENTS + WIRE_NODES {
        if j < WIRE_SEGMENTS {
            let current = real(lumped[CURRENT_AT + j]);
            sum += real(lumped[SEGMENT_AT + 12u * j + 6u]) * current * current;
        } else {
            let n = j - WIRE_SEGMENTS;
            let charge = real(lumped[CHARGE_AT + n]);
            sum += 0.5 * real(lumped[WIRE_NODE_AT + 4u * n]) * charge * charge;
        }
        j += EW * 256u;
    }
    sums[local] = sum;
    workgroupBarrier();
    for (var width = 128u; width > 0u; width >>= 1u) {
        if local < width {
            sums[local] += sums[local + width];
        }
        workgroupBarrier();
    }
    if local == 0u {
        partials[step.energy_slot * EW + group] = sums[0];
    }
}

// A straight wire's node's potential, 0 where it is grounded.
fn wire_potential(n: u32) -> f32 {
    return real(lumped[WIRE_NODE_AT + 4u * n]) * real(lumped[CHARGE_AT + n]);
}

// Steps each segment's current half a step past E, from E along its taps,
// its nodes' charges and a lossy metal's impedance, implicit in the new
// current; then the impedance's inductor currents.
@compute @workgroup_size(64)
fn wire_current(@builtin(global_invocation_id) id: vec3<u32>) {
    let s = id.x;
    if s >= WIRE_SEGMENTS {
        return;
    }
    let h = SEGMENT_AT + 12u * s;
    let first = lumped[h + 2u];
    var e = 0.0;
    for (var t = 0u; t < lumped[h + 3u]; t++) {
        let o = first + 2u * t;
        e += real(lumped[o + 1u]) * f[lumped[o]];
    }
    let drop = wire_potential(lumped[h + 1u]) - wire_potential(lumped[h]);
    let terms = lumped[h + 8u];
    let count = lumped[h + 9u];
    let inductors = lumped[h + 10u];
    var memory = 0.0;
    var resistance = 0.0;
    for (var t = 0u; t < count; t++) {
        let r = real(lumped[terms + 3u * t]);
        memory += r * real(lumped[inductors + t]);
        resistance += r;
    }
    let before = real(lumped[CURRENT_AT + s]);
    let after = real(lumped[h + 4u]) * before
        + real(lumped[h + 5u]) * (e - drop * real(lumped[h + 7u]) + memory);
    lumped[CURRENT_AT + s] = bitcast<u32>(after);
    if count == 0u {
        return;
    }
    let middle = (before + after) / 2.0;
    lumped[MIDDLE_AT + s] = bitcast<u32>(middle);
    lumped[FIELD_AT + s] = bitcast<u32>(resistance * middle - memory);
    for (var t = 0u; t < count; t++) {
        let o = terms + 3u * t;
        let next = real(lumped[o + 1u]) * real(lumped[inductors + t])
            + real(lumped[o + 2u]) * (before + after);
        lumped[inductors + t] = bitcast<u32>(next);
    }
}

// Gives the currents to the E edges they cross, one thread per edge, and
// steps the nodes' charges, one per node.
@compute @workgroup_size(64)
fn wire_inject(@builtin(global_invocation_id) id: vec3<u32>) {
    let k = id.x;
    if k < WIRE_EDGES {
        let h = EDGE_AT + 4u * k;
        let first = lumped[h + 1u];
        var sum = 0.0;
        for (var t = 0u; t < lumped[h + 2u]; t++) {
            let o = first + 2u * t;
            sum += real(lumped[o + 1u]) * real(lumped[CURRENT_AT + lumped[o]]);
        }
        f[lumped[h]] += sum;
        return;
    }
    let n = k - WIRE_EDGES;
    if n >= WIRE_NODES {
        return;
    }
    let h = WIRE_NODE_AT + 4u * n;
    let first = lumped[h + 1u];
    var flow = 0.0;
    for (var t = 0u; t < lumped[h + 2u]; t++) {
        let w = lumped[first + t];
        let current = real(lumped[CURRENT_AT + (w & ~NEGATE)]);
        if (w & NEGATE) != 0u {
            flow -= current;
        } else {
            flow += current;
        }
    }
    lumped[CHARGE_AT + n] = bitcast<u32>(real(lumped[CHARGE_AT + n]) + DT * flow);
}
