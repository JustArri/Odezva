import type { DiagnosticResultArray } from '$lib/generated/runtime/models';

/**
 * How well a cell resolves the highest frequency: by the usual FDTD
 * rule, 20 or more cells per wavelength is fine, 10 is the least to trust.
 */
export type Resolution = 'fine' | 'coarse' | 'poor';

export function resolution(cellsPerWavelength: number): Resolution {
    if (cellsPerWavelength >= 20) return 'fine';
    if (cellsPerWavelength >= 10) return 'coarse';
    return 'poor';
}

/** Neighboring cells of one resolution, merged to draw as one. */
export type CellRun = {
    start: number;
    end: number;
    resolution: Resolution;
    /** The smallest and largest cell and cells per wavelength in the run. */
    sizes: [number, number];
    perWavelength: [number, number];
};

/**
 * A 1D mesh in project length units: every node, the extent the PMLs sit
 * outside of, and the cells in runs of one resolution.
 */
export type MeshView = {
    nodes: number[];
    extent: [number, number];
    runs: CellRun[];
    cells: number;
    sizes: [number, number];
    fewest: number;
};

function reals(mesh: DiagnosticResultArray, name: string): number[] {
    const array = mesh.arrays[name];
    if (!array || array.dtype !== 'real') throw new Error(`the mesh has no ${name}`);
    return array.values as number[];
}

function number(mesh: DiagnosticResultArray, name: string): number {
    const value = mesh.values[name];
    if (!value || typeof value === 'string') throw new Error(`the mesh has no ${name}`);
    return value.value;
}

/** Neighboring cells along a line merged into runs of one resolution. */
function cellRuns(nodes: number[], sizes: number[], per: number[]): CellRun[] {
    const runs: CellRun[] = [];
    for (let j = 0; j < sizes.length; j++) {
        const kind = resolution(per[j]);
        const last = runs.at(-1);
        if (last && last.resolution === kind) {
            last.end = nodes[j + 1];
            last.sizes = [Math.min(last.sizes[0], sizes[j]), Math.max(last.sizes[1], sizes[j])];
            last.perWavelength = [
                Math.min(last.perWavelength[0], per[j]),
                Math.max(last.perWavelength[1], per[j])
            ];
        } else
            runs.push({
                start: nodes[j],
                end: nodes[j + 1],
                resolution: kind,
                sizes: [sizes[j], sizes[j]],
                perWavelength: [per[j], per[j]]
            });
    }
    return runs;
}

/** Condenses a mesher's answer, in meters, to what the view draws. */
export function meshView(mesh: DiagnosticResultArray, metersPerUnit: number): MeshView {
    const nodes = reals(mesh, 'z').map((z) => z / metersPerUnit);
    const sizes = reals(mesh, 'cell_size').map((h) => h / metersPerUnit);
    const runs = cellRuns(nodes, sizes, reals(mesh, 'cells_per_wavelength'));
    return {
        nodes,
        extent: [
            number(mesh, 'extent_start') / metersPerUnit,
            number(mesh, 'extent_end') / metersPerUnit
        ],
        runs,
        cells: sizes.length,
        sizes: [Math.min(...sizes), Math.max(...sizes)],
        fewest: number(mesh, 'fewest_cells_per_wavelength')
    };
}

/**
 * Nodes far enough apart to draw as lines: at `pixels` per unit, one per
 * `gap` pixels at most, so dense parts do not turn into a solid block.
 */
export function drawnNodes(nodes: number[], pixels: number, gap = 3): number[] {
    const result: number[] = [];
    for (const node of nodes)
        if (!result.length || (node - result[result.length - 1]) * pixels >= gap) result.push(node);
    return result;
}

/** Cells of one resolution below fine, in one column, merged to draw as one. */
export type CellPatch = {
    x: [number, number];
    z: [number, number];
    resolution: Resolution;
};

/**
 * A 2D mesh in project length units: the lines along x and z, the extent
 * the PMLs sit outside of, and the cells too coarse to be fine.
 */
export type MeshView2d = {
    x: number[];
    z: number[];
    extentX: [number, number];
    extentZ: [number, number];
    cells: [number, number];
    sizes: [number, number];
    fewest: number;
    patches: CellPatch[];
};

/** Condenses a 2D mesher's answer, in meters, to what the canvas draws. */
export function meshView2d(mesh: DiagnosticResultArray, metersPerUnit: number): MeshView2d {
    const x = reals(mesh, 'x').map((value) => value / metersPerUnit);
    const z = reals(mesh, 'z').map((value) => value / metersPerUnit);
    const sizes = [...reals(mesh, 'cell_size_x'), ...reals(mesh, 'cell_size_z')].map(
        (h) => h / metersPerUnit
    );
    const per = reals(mesh, 'cells_per_wavelength');
    const [cx, cz] = [x.length - 1, z.length - 1];
    const patches: CellPatch[] = [];
    for (let i = 0; i < cx; i++) {
        let open: CellPatch | null = null;
        for (let k = 0; k < cz; k++) {
            const kind = resolution(per[i * cz + k]);
            if (kind === 'fine') {
                open = null;
                continue;
            }
            if (open && open.resolution === kind) open.z[1] = z[k + 1];
            else {
                open = { x: [x[i], x[i + 1]], z: [z[k], z[k + 1]], resolution: kind };
                patches.push(open);
            }
        }
    }
    const scaled = (name: string) => number(mesh, name) / metersPerUnit;
    return {
        x,
        z,
        extentX: [scaled('extent_x_start'), scaled('extent_x_end')],
        extentZ: [scaled('extent_start'), scaled('extent_end')],
        cells: [cx, cz],
        sizes: [Math.min(...sizes), Math.max(...sizes)],
        fewest: number(mesh, 'fewest_cells_per_wavelength'),
        patches
    };
}

/**
 * A 3D mesh in project length units: the lines along x, y and z, the
 * extent the PMLs sit outside of, and along each axis its slabs of cells in
 * runs of one resolution, each slab by its worst cell.
 */
export type MeshView3d = {
    lines: [number[], number[], number[]];
    extent: { min: [number, number, number]; max: [number, number, number] };
    cells: [number, number, number];
    sizes: [number, number];
    fewest: number;
    runs: [CellRun[], CellRun[], CellRun[]];
    /** Each cell's material id, x fastest, then y, then z; null if the
     * mesher gives none. */
    materials: Int32Array | null;
    /** With subgridding, the coarse grid around this one: its lines and the
     * extent its PMLs sit outside of. */
    coarse: { lines: Lines3; extent: { min: Vec3; max: Vec3 } } | null;
    /** Finer boxes inside this grid, each before the boxes inside it. */
    boxes: MeshBox[];
    /** Every grid's lines along each axis, merged: where the mesh plane may
     * lie. */
    planes: Lines3;
};

type Vec3 = [number, number, number];
type Lines3 = [number[], number[], number[]];

/** A box of finer cells: 1 inside the solver's grid, 2 inside a box; its
 * cells' materials as the solver's grid's. */
export type MeshBox = { level: number; lines: Lines3; materials: Int32Array | null };

/** The boxes from their levels and line counts and their lines. */
function meshBoxes(mesh: DiagnosticResultArray, metersPerUnit: number): MeshBox[] {
    const table = mesh.arrays['boxes'];
    if (!table || table.dtype !== 'real') return [];
    const counts = table.values as number[];
    const lines = (['x', 'y', 'z'] as const).map((a) =>
        reals(mesh, `box_${a}`).map((value) => value / metersPerUnit)
    );
    const runs = mesh.arrays['box_materials'];
    const stream = runs && runs.dtype === 'real' ? (runs.values as number[]) : null;
    let run = 0;
    const at = [0, 0, 0];
    const boxes: MeshBox[] = [];
    for (let k = 0; k + 3 < counts.length; k += 4) {
        const box = [0, 1, 2].map((a) => {
            const taken = lines[a].slice(at[a], at[a] + counts[k + 1 + a]);
            at[a] += counts[k + 1 + a];
            return taken;
        }) as Lines3;
        // Each box's runs end with its cells.
        let materials: Int32Array | null = null;
        if (stream) {
            const cells = box.reduce((product, nodes) => product * (nodes.length - 1), 1);
            materials = new Int32Array(cells);
            let filled = 0;
            while (filled < cells && run + 1 < stream.length) {
                const count = Math.min(stream[run + 1], cells - filled);
                materials.fill(stream[run], filled, filled + count);
                filled += count;
                run += 2;
            }
            if (filled !== cells) materials = null;
        }
        boxes.push({ level: counts[k], lines: box, materials });
    }
    return boxes;
}

/** Lines merged in order, those within `tolerance` of one taken once. */
export function mergedLines(sets: number[][], tolerance: number): number[] {
    const all = sets.flat().sort((a, b) => a - b);
    const merged: number[] = [];
    for (const line of all)
        if (!merged.length || line - merged[merged.length - 1] > tolerance) merged.push(line);
    return merged;
}

/** Each cell's material from runs of `[id, count, …]`, or null without them. */
function cellMaterials(mesh: DiagnosticResultArray, cells: number): Int32Array | null {
    const array = mesh.arrays['cell_materials'];
    if (!array || array.dtype !== 'real') return null;
    const runs = array.values as number[];
    const out = new Int32Array(cells);
    let at = 0;
    for (let r = 0; r + 1 < runs.length; r += 2) {
        out.fill(runs[r], at, Math.min(at + runs[r + 1], cells));
        at += runs[r + 1];
    }
    return at === cells ? out : null;
}

/** Condenses a 3D mesher's answer, in meters, to what the view draws. */
export function meshView3d(mesh: DiagnosticResultArray, metersPerUnit: number): MeshView3d {
    const axes = ['x', 'y', 'z'] as const;
    const lines = axes.map((a) => reals(mesh, a).map((value) => value / metersPerUnit));
    const sizes = axes.map((a) => reals(mesh, `cell_size_${a}`).map((h) => h / metersPerUnit));
    const runs = axes.map((a, i) =>
        cellRuns(lines[i], sizes[i], reals(mesh, `cells_per_wavelength_${a}`))
    );
    const scaled = (name: string) => number(mesh, name) / metersPerUnit;
    const all = sizes.flat();
    const coarse = mesh.arrays['coarse_x']
        ? {
              lines: axes.map((a) =>
                  reals(mesh, `coarse_${a}`).map((value) => value / metersPerUnit)
              ) as Lines3,
              extent: {
                  min: axes.map((a) => scaled(`coarse_extent_${a}_start`)) as Vec3,
                  max: axes.map((a) => scaled(`coarse_extent_${a}_end`)) as Vec3
              }
          }
        : null;
    const boxes = meshBoxes(mesh, metersPerUnit);
    const planes = [0, 1, 2].map((i) => {
        const span = (coarse?.lines[i] ?? lines[i]).at(-1)! - (coarse?.lines[i] ?? lines[i])[0];
        return mergedLines(
            [coarse?.lines[i] ?? [], lines[i], ...boxes.map((box) => box.lines[i])],
            1e-9 * span
        );
    }) as Lines3;
    return {
        lines: lines as MeshView3d['lines'],
        extent: {
            min: axes.map((a) => scaled(`extent_${a}_start`)) as [number, number, number],
            max: axes.map((a) => scaled(`extent_${a}_end`)) as [number, number, number]
        },
        cells: sizes.map((h) => h.length) as [number, number, number],
        sizes: [Math.min(...all), Math.max(...all)],
        fewest: number(mesh, 'fewest_cells_per_wavelength'),
        runs: runs as MeshView3d['runs'],
        materials: cellMaterials(mesh, sizes[0].length * sizes[1].length * sizes[2].length),
        coarse,
        boxes,
        planes
    };
}
