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

/** Condenses a mesher's answer, in meters, to what the view draws. */
export function meshView(mesh: DiagnosticResultArray, metersPerUnit: number): MeshView {
    const nodes = reals(mesh, 'z').map((z) => z / metersPerUnit);
    const sizes = reals(mesh, 'cell_size').map((h) => h / metersPerUnit);
    const per = reals(mesh, 'cells_per_wavelength');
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
