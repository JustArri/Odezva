import type { NpyArray } from '$lib/api/npy';
import type { ProjectDetails } from '$lib/generated/editor/models';
import { tubeContains } from '$lib/tube';
import { cssColor } from '$lib/materials';
import { conductorMaterial, shownConductors } from '$lib/conductors';
import { outline, outlineLoops, type Outline } from '$lib/shapes';
import { loopsContain, loopsDistance } from '$lib/contours';
import { bevelField } from '$lib/bevels';
import {
    axisIndex,
    placedBodies,
    profileAxes,
    treeSolids,
    type Affine3,
    type Placed,
    type Solid,
    type SolidTree,
    type Vec3
} from '$lib/solids';
import type { Affine } from '$lib/transform';
import { bodyCopies, drawnBodies, leafWorld, type Body } from '$lib/tree';

export type Axis3 = 'x' | 'y' | 'z';

const axes3: Axis3[] = ['x', 'y', 'z'];

const AXES: Axis3[] = ['x', 'y', 'z'];

/** The map's axes for each cutting plane's normal: across, then up. */
export const planeAxes: Record<Axis3, [Axis3, Axis3]> = {
    x: ['y', 'z'],
    y: ['x', 'z'],
    z: ['x', 'y']
};

/** The points along x, y and z of a 3D field's grid, or `null` for another grid. */
export function volumeShape(grid: Record<string, NpyArray>): [number, number, number] | null {
    const counts = AXES.map((axis) => grid[`grid.${axis}`]?.data.length ?? 0);
    return counts.every((n) => n >= 1) ? (counts as [number, number, number]) : null;
}

/** The plane a volume opens on: across its one thin axis, else normal to y. */
export function defaultNormal(shape: [number, number, number]): Axis3 {
    const thin = AXES.filter((_, a) => shape[a] === 1);
    return thin.length === 1 ? thin[0] : 'y';
}

/** The axis a volume of one line of points runs along, if it is one. */
export function lineAxis(shape: [number, number, number]): Axis3 | null {
    const long = AXES.filter((_, a) => shape[a] > 1);
    return long.length === 1 ? long[0] : null;
}

/**
 * The values of an `[nx, ny, nz]` array (`[frames, nx, ny, nz]` with
 * `frames`) on the plane `index` along `normal`, shaped `[across, up]`.
 */
export function sliceArray(
    array: NpyArray,
    shape: [number, number, number],
    normal: Axis3,
    index: number,
    frames = false
): NpyArray {
    const [a, b] = planeAxes[normal].map((axis) => AXES.indexOf(axis));
    const n = AXES.indexOf(normal);
    const strides = [shape[1] * shape[2], shape[2], 1];
    const count = frames ? (array.shape[0] ?? 1) : 1;
    const size = shape[0] * shape[1] * shape[2];
    const width = array.complex ? 2 : 1;
    const out = new Float64Array(count * shape[a] * shape[b] * width);
    let k = 0;
    for (let f = 0; f < count; f++) {
        for (let i = 0; i < shape[a]; i++) {
            for (let j = 0; j < shape[b]; j++) {
                const at = f * size + i * strides[a] + j * strides[b] + index * strides[n];
                for (let c = 0; c < width; c++) out[k++] = array.data[at * width + c];
            }
        }
    }
    const plane = [shape[a], shape[b]];
    return { shape: frames ? [count, ...plane] : plane, complex: array.complex, data: out };
}

/**
 * A 3D result's arrays on one cutting plane, named as a 2D map's: the
 * plane's axes become `grid.x` (across) and `grid.z` (up). A volume one
 * line of points thick becomes a line's: its coordinates `grid.z`, its
 * values flat. Field components and other arrays keep their names; those
 * in `framed` lead with a frame axis.
 */
export function sliceArrays(
    arrays: Record<string, NpyArray>,
    shape: [number, number, number],
    normal: Axis3,
    index: number,
    framed: string[] = []
): Record<string, NpyArray> {
    const line = lineAxis(shape);
    const size = shape[0] * shape[1] * shape[2];
    const out: Record<string, NpyArray> = {};
    for (const [name, array] of Object.entries(arrays)) {
        // The nodes' materials cut like values.
        if (name.startsWith('grid.') && name !== 'grid.materials') continue;
        const frames = framed.includes(name);
        const points = array.data.length / (array.complex ? 2 : 1) / (frames ? array.shape[0] : 1);
        if (points !== size || array.shape.length !== (frames ? 4 : 3)) {
            out[name] = array;
        } else if (line) {
            const length = shape[AXES.indexOf(line)];
            out[name] = {
                ...array,
                shape: frames ? [array.shape[0], length] : [length]
            };
        } else {
            out[name] = sliceArray(array, shape, normal, index, frames);
        }
    }
    if (line) {
        out['grid.z'] = arrays[`grid.${line}`];
    } else {
        const [across, up] = planeAxes[normal];
        out['grid.x'] = arrays[`grid.${across}`];
        out['grid.z'] = arrays[`grid.${up}`];
    }
    return out;
}

/** The inverse of an affine map, or `null` if it flattens space. */
export function invert3(map: Affine3): Affine3 | null {
    const [[a, b, c], [d, e, f], [g, h, i]] = map.m;
    const det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if (!Number.isFinite(det) || Math.abs(det) < 1e-300) return null;
    const m: Affine3['m'] = [
        [(e * i - f * h) / det, (c * h - b * i) / det, (b * f - c * e) / det],
        [(f * g - d * i) / det, (a * i - c * g) / det, (c * d - a * f) / det],
        [(d * h - e * g) / det, (b * g - a * h) / det, (a * e - b * d) / det]
    ];
    const o = map.o;
    const shift = m.map((row) => -(row[0] * o[0] + row[1] * o[1] + row[2] * o[2])) as Vec3;
    return { m, o: shift };
}

/** Whether a plane outline holds the point (x, z). */
function insideOutline(shape: Outline, [x, z]: [number, number]): boolean {
    switch (shape.kind) {
        case 'loops':
            return loopsContain(shape.loops, [x, z]);
        case 'polygon': {
            let inside = false;
            const points = shape.points;
            for (let i = 0, j = points.length - 1; i < points.length; j = i++) {
                const [xi, zi] = points[i];
                const [xj, zj] = points[j];
                if (zi > z !== zj > z && x < ((xj - xi) * (z - zi)) / (zj - zi) + xi) {
                    inside = !inside;
                }
            }
            return inside;
        }
        case 'ellipse':
        case 'ring': {
            // Back through the axes to the unit circle (or the ring's radii).
            const [[p, q], [r, s]] = shape.axes;
            const det = p * s - q * r;
            if (det === 0) return false;
            const [dx, dz] = [x - shape.center[0], z - shape.center[1]];
            const u = (s * dx - q * dz) / det;
            const v = (-r * dx + p * dz) / det;
            const radius = Math.hypot(u, v);
            if (shape.kind === 'ellipse') return radius <= 1;
            if (radius < shape.inner || radius > shape.outer) return false;
            if (!shape.sector) return true;
            const angle = (Math.atan2(v, u) - shape.sector.start + 4 * Math.PI) % (2 * Math.PI);
            return angle <= shape.sector.sweep;
        }
    }
}

/** Whether a solid holds the point p of its own frame. */
export function insideSolid(shape: Solid, p: Vec3): boolean {
    switch (shape.kind) {
        case 'box': {
            const inBox = [0, 1, 2].every(
                (a) =>
                    p[a] >= Math.min(shape.min[a], shape.max[a]) &&
                    p[a] <= Math.max(shape.min[a], shape.max[a])
            );
            if (!inBox || !shape.bevels.some(Boolean)) return inBox;
            const size = Math.max(...[0, 1, 2].map((a) => shape.max[a] - shape.min[a]));
            return bevelField(shape.min, shape.max, shape.bevels, p)[0] <= 1e-12 * size;
        }
        case 'cone': {
            const axis = [0, 1, 2].map((a) => shape.end[a] - shape.start[a]);
            const length2 = axis[0] ** 2 + axis[1] ** 2 + axis[2] ** 2;
            if (length2 === 0) return false;
            const d = [0, 1, 2].map((a) => p[a] - shape.start[a]);
            const t = (d[0] * axis[0] + d[1] * axis[1] + d[2] * axis[2]) / length2;
            if (t < 0 || t > 1) return false;
            const r = Math.sqrt(d.reduce((sum, v, a) => sum + (v - t * axis[a]) ** 2, 0));
            const at = ([s0, s1]: [number, number]) => s0 + (s1 - s0) * t;
            return r <= at(shape.radii);
        }
        case 'torus': {
            const [u, v] = profileAxes[shape.axis].map((axis) => axisIndex[axis]);
            const w = axisIndex[shape.axis];
            const rho = Math.hypot(p[u] - shape.center[u], p[v] - shape.center[v]);
            return Math.hypot(rho - shape.radius, p[w] - shape.center[w]) <= shape.tube;
        }
        case 'revolve': {
            const [u, v] = profileAxes[shape.axis].map((axis) => axisIndex[axis]);
            const w = axisIndex[shape.axis];
            const [du, dv] = [p[u] - shape.origin[u], p[v] - shape.origin[v]];
            const rho = Math.hypot(du, dv);
            if (shape.sector && rho > 0) {
                const turn = 2 * Math.PI;
                const angle = (((Math.atan2(dv, du) - shape.sector.start) % turn) + turn) % turn;
                if (angle > shape.sector.sweep + 1e-12) return false;
            }
            return insideOutline(shape.profile, [shape.origin[u] + rho, p[w]]);
        }
        case 'ellipsoid':
            return (
                [0, 1, 2].reduce(
                    (sum, a) => sum + ((p[a] - shape.center[a]) / shape.radii[a]) ** 2,
                    0
                ) <= 1
            );
        case 'tube':
            return tubeContains(shape.line, shape.radius, shape.flat, p);
        case 'cylinder': {
            const axis = [0, 1, 2].map((a) => shape.end[a] - shape.start[a]);
            const length2 = axis[0] ** 2 + axis[1] ** 2 + axis[2] ** 2;
            if (length2 === 0) return false;
            const d = [0, 1, 2].map((a) => p[a] - shape.start[a]);
            const t = (d[0] * axis[0] + d[1] * axis[1] + d[2] * axis[2]) / length2;
            if (t < 0 || t > 1) return false;
            const r2 = d.reduce((sum, v, a) => sum + (v - t * axis[a]) ** 2, 0);
            return r2 <= shape.radius ** 2;
        }
        case 'extrusion': {
            const a = AXES.indexOf(shape.axis);
            const [low, high] = [Math.min(shape.from, shape.to), Math.max(shape.from, shape.to)];
            if (p[a] < low || p[a] > high) return false;
            const [u, v] = { x: [1, 2], y: [0, 2], z: [0, 1] }[shape.axis];
            const q: [number, number] = [p[u], p[v]];
            const inward = (p[a] - shape.from) * shape.taper;
            if (!inward) return insideOutline(shape.profile, q);
            // Tapered: as deep inside the profile as the sides have moved.
            const inside = insideOutline(shape.profile, q);
            const depth = loopsDistance(outlineLoops(shape.profile), q);
            return inward > 0 ? inside && depth >= inward : inside || depth <= -inward;
        }
    }
}

/**
 * Closed loops around the cells `inside` marks on an `nu` × `nv` raster,
 * as lattice points: each a staircase along the cells' edges, the inside
 * on its left, so holes come out turned the other way.
 */
export function rasterLoops(inside: Uint8Array, nu: number, nv: number): [number, number][][] {
    const filled = (i: number, j: number) =>
        i >= 0 && j >= 0 && i < nu && j < nv && inside[i * nv + j] === 1;
    // Edges by their start, as [end u, end v]; each lattice point starts at most two.
    const edges = new Map<number, [number, number][]>();
    const key = (i: number, j: number) => i * (nv + 1) + j;
    const add = (from: [number, number], to: [number, number]) => {
        const list = edges.get(key(...from));
        if (list) list.push(to);
        else edges.set(key(...from), [to]);
    };
    for (let i = 0; i < nu; i++) {
        for (let j = 0; j < nv; j++) {
            if (!filled(i, j)) continue;
            if (!filled(i, j - 1)) add([i, j], [i + 1, j]);
            if (!filled(i + 1, j)) add([i + 1, j], [i + 1, j + 1]);
            if (!filled(i, j + 1)) add([i + 1, j + 1], [i, j + 1]);
            if (!filled(i - 1, j)) add([i, j + 1], [i, j]);
        }
    }
    const loops: [number, number][][] = [];
    for (const [start, list] of edges) {
        while (list.length) {
            const first: [number, number] = [Math.floor(start / (nv + 1)), start % (nv + 1)];
            const loop: [number, number][] = [first];
            let next = list.pop()!;
            while (next[0] !== first[0] || next[1] !== first[1]) {
                loop.push(next);
                const onward = edges.get(key(...next));
                if (!onward?.length) break;
                next = onward.pop()!;
            }
            // Only the corners, where the staircase turns.
            const corners = loop.filter((point, k) => {
                const before = loop[(k + loop.length - 1) % loop.length];
                const after = loop[(k + 1) % loop.length];
                return (
                    (before[0] - point[0]) * (after[1] - point[1]) !==
                    (before[1] - point[1]) * (after[0] - point[0])
                );
            });
            if (corners.length >= 3) loops.push(corners);
        }
    }
    return loops;
}

/**
 * Which enabled object holds the center of each cell of an `nu` × `nv`
 * raster over the plane at `at` along `normal`, by its index in `placed`
 * (−1 for none), at `i · nv + j` with `j` counted up. The last object
 * holding a point owns it, as in the model.
 */
function sectionOwners(
    details: ProjectDetails,
    normal: Axis3,
    at: number,
    span: PlaneSpan,
    nu: number,
    nv: number
) {
    const [across, up] = planeAxes[normal];
    const [a, b, n] = [across, up, normal].map((axis) => AXES.indexOf(axis));
    const du = (span.across[1] - span.across[0]) / nu;
    const dv = (span.up[1] - span.up[0]) / nv;
    // Each body with its solids' maps back to their own frames.
    const placed = placedBodies(details).flatMap((body) => {
        const locals = new Map<Placed, Affine3>();
        for (const item of treeSolids(body.tree)) {
            const local = invert3(item.world);
            if (!local) return [];
            locals.set(item, local);
        }
        return [{ ...body, locals }];
    });
    const holds = (tree: SolidTree, point: Vec3, locals: Map<Placed, Affine3>): boolean => {
        if (tree.kind === 'boolean') {
            const inside = tree.operands.map((operand) => holds(operand, point, locals));
            if (tree.operation === 'union') return inside.some(Boolean);
            if (tree.operation === 'intersect') return inside.every(Boolean);
            return inside[0] && !inside.slice(1).some(Boolean);
        }
        const { m, o } = locals.get(tree.placed)!;
        const p: Vec3 = [0, 1, 2].map(
            (r) => m[r][0] * point[0] + m[r][1] * point[1] + m[r][2] * point[2] + o[r]
        ) as Vec3;
        return insideSolid(tree.placed.solid, p);
    };
    const owner = new Int32Array(nu * nv).fill(-1);
    const point: Vec3 = [0, 0, 0];
    for (let i = 0; i < nu; i++) {
        for (let j = 0; j < nv; j++) {
            point[a] = span.across[0] + (i + 0.5) * du;
            point[b] = span.up[0] + (j + 0.5) * dv;
            point[n] = at;
            for (let k = placed.length - 1; k >= 0; k--) {
                if (holds(placed[k].tree, point, placed[k].locals)) {
                    owner[i * nv + j] = k;
                    break;
                }
            }
        }
    }
    return { placed, owner };
}

/**
 * The material id at each pixel of a `width` × `height` image of the plane
 * at `at` along `normal` over `span`, rows from the top, as `rasterize`
 * lays them out; the domain's background where no object is.
 */
export function sectionMaterials(
    details: ProjectDetails,
    normal: Axis3,
    at: number,
    span: PlaneSpan,
    width: number,
    height: number
): Float64Array {
    const { placed, owner } = sectionOwners(details, normal, at, span, width, height);
    const ids = placed.map(({ material }) => Number(material));
    const out = new Float64Array(width * height).fill(Number(details.domain.background));
    for (let c = 0; c < width; c++) {
        for (let r = 0; r < height; r++) {
            const k = owner[c * height + (height - 1 - r)];
            if (k >= 0) out[r * width + c] = ids[k];
        }
    }
    return out;
}

/** As [`sectionMaterials`], for a 2D project's x–z plane. */
export function planeMaterials(
    details: ProjectDetails,
    span: PlaneSpan,
    width: number,
    height: number
): Float64Array {
    // Each body with its outlines' maps back to their own frames.
    type Local = { form: Outline; world: Affine; det: number };
    const placed = drawnBodies(details).flatMap(({ node, body }) => {
        const locals = new Map<Body, Local>();
        for (const leaf of bodyCopies(body)) {
            const form = outline(leaf.object.shape);
            const world = leafWorld(details, leaf);
            if (!form || !world) return [];
            const [[p, q], [r, t]] = world.m;
            const det = p * t - q * r;
            if (det === 0) return [];
            locals.set(leaf, { form, world, det });
        }
        return [{ body, locals, material: Number(node.material) }];
    });
    const holds = (body: Body, x: number, z: number, locals: Map<Body, Local>): boolean => {
        if (body.kind === 'boolean') {
            const inside = body.operands.map((operand) => holds(operand, x, z, locals));
            if (body.operation === 'union') return inside.some(Boolean);
            if (body.operation === 'intersect') return inside.every(Boolean);
            return inside[0] && !inside.slice(1).some(Boolean);
        }
        const { form, world, det } = locals.get(body)!;
        const [[p, q], [s, t]] = world.m;
        const [dx, dz] = [x - world.o[0], z - world.o[1]];
        const local: [number, number] = [(t * dx - q * dz) / det, (-s * dx + p * dz) / det];
        return insideOutline(form, local);
    };
    const out = new Float64Array(width * height).fill(Number(details.domain.background));
    const du = (span.across[1] - span.across[0]) / width;
    const dv = (span.up[1] - span.up[0]) / height;
    for (let c = 0; c < width; c++) {
        for (let r = 0; r < height; r++) {
            const x = span.across[0] + (c + 0.5) * du;
            const z = span.up[1] - (r + 0.5) * dv;
            for (let k = placed.length - 1; k >= 0; k--) {
                if (holds(placed[k].body, x, z, placed[k].locals)) {
                    out[r * width + c] = placed[k].material;
                    break;
                }
            }
        }
    }
    return out;
}

/** A plane's span: across it from `across[0]` to `across[1]`, up from `up[0]` to `up[1]`. */
export type PlaneSpan = { across: [number, number]; up: [number, number] };

/**
 * Where the enabled objects cut the plane at `at` along `normal`, as a
 * 2D map draws its structure: one outline per object, sampled on a raster
 * of up to `samples` points along the longer side, in project units with
 * y = −up. Later objects cover earlier ones, as in the model.
 */
export function sectionStructure(
    details: ProjectDetails,
    normal: Axis3,
    at: number,
    span: PlaneSpan,
    samples = 240
): { name: string; path: string; matrix: string; fill: string }[] {
    const width = span.across[1] - span.across[0];
    const height = span.up[1] - span.up[0];
    if (!(width > 0) || !(height > 0)) return [];
    const step = Math.max(width, height) / samples;
    const nu = Math.max(1, Math.round(width / step));
    const nv = Math.max(1, Math.round(height / step));
    const [du, dv] = [width / nu, height / nv];
    const { placed, owner } = sectionOwners(details, normal, at, span, nu, nv);
    return placed.flatMap(({ node, material: fill }, k) => {
        const inside = new Uint8Array(nu * nv);
        let any = false;
        for (let c = 0; c < owner.length; c++) {
            if (owner[c] === k) {
                inside[c] = 1;
                any = true;
            }
        }
        if (!any) return [];
        const path = rasterLoops(inside, nu, nv)
            .map(
                (loop) =>
                    'M' +
                    loop
                        .map(([i, j]) => `${span.across[0] + i * du} ${-(span.up[0] + j * dv)}`)
                        .join('L') +
                    'Z'
            )
            .join('');
        const material = details.materials.find((m) => m.id === fill);
        return [{ name: node.name, path, matrix: 'matrix(1 0 0 1 0 0)', fill: cssColor(material) }];
    });
}

/**
 * Where the sheets and wires meet the plane at `at` along `normal`, drawn
 * as `sectionStructure` draws objects: a sheet within `tolerance` of the
 * plane as its outline, one across it as the line it cuts, a wire through
 * it as a dot.
 */
export function sectionConductors(
    details: ProjectDetails,
    normal: Axis3,
    at: number,
    tolerance: number
): { name: string; path: string; edges: string; matrix: string; fill: string }[] {
    const n = axes3.indexOf(normal);
    const [u, v] = planeAxes[normal].map((axis) => axes3.indexOf(axis));
    const point = (p: number[]) => `${p[u]} ${-p[v]}`;
    return shownConductors(details).flatMap(({ node, pieces }) => {
        const fill = cssColor(
            details.materials.find((m) => m.id === conductorMaterial(details, node))
        );
        let path = '';
        let edges = '';
        for (const points of pieces) {
            const off = points.map((p) => p[n] - at);
            if (node.kind !== 'wire' && off.every((d) => Math.abs(d) <= tolerance)) {
                const loop = 'M' + points.map(point).join('L') + 'Z';
                path += loop;
                edges += loop;
                continue;
            }
            // Where its edges (a wire's runs) cross the plane.
            const runs = node.kind === 'wire' ? points.length - 1 : points.length;
            const crossings: number[][] = [];
            for (let k = 0; k < runs; k++) {
                const j = (k + 1) % points.length;
                const [a, b] = [off[k], off[j]];
                if ((a < 0 && b < 0) || (a > 0 && b > 0) || a === b) continue;
                const t = a / (a - b);
                crossings.push(points[k].map((x, i) => x + t * (points[j][i] - x)));
            }
            if (node.kind === 'wire') {
                for (const c of crossings) edges += `M${point(c)}l0 0`;
                continue;
            }
            // A flat polygon meets the plane along one line: pair the
            // crossings in order along it.
            if (crossings.length < 2) continue;
            const along = [0, 1, 2]
                .map((i) => Math.abs(crossings[crossings.length - 1][i] - crossings[0][i]))
                .reduce((best, d, i, all) => (d > all[best] ? i : best), 0);
            crossings.sort((a, b) => a[along] - b[along]);
            for (let k = 0; k + 1 < crossings.length; k += 2)
                edges += `M${point(crossings[k])}L${point(crossings[k + 1])}`;
        }
        if (!edges) return [];
        return [{ name: node.name, path, edges, matrix: 'matrix(1 0 0 1 0 0)', fill }];
    });
}
