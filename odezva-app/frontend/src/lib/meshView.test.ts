import { expect, test } from 'bun:test';
import { drawnNodes, meshView, meshView2d, meshView3d, resolution } from './meshView';
import type { DiagnosticResultArray } from './generated/runtime/models';

const real = (values: number[], unit = 'm') =>
    ({
        dtype: 'real',
        unit,
        values,
        dims: []
    }) as unknown as DiagnosticResultArray['arrays'][string];
const value = (v: number, unit = 'm') => ({ value: v, unit });

test('resolution follows the usual cells per wavelength', () => {
    expect(resolution(25)).toBe('fine');
    expect(resolution(12)).toBe('coarse');
    expect(resolution(4)).toBe('poor');
});

test('cells of one resolution merge into runs, in project units', () => {
    const mesh = {
        id: 'mesh',
        name: 'Mesh',
        values: {
            extent_start: value(0.001),
            extent_end: value(0.004),
            fewest_cells_per_wavelength: value(8, '')
        },
        arrays: {
            z: real([0, 0.001, 0.002, 0.003, 0.004]),
            cell_size: real([0.001, 0.001, 0.001, 0.001]),
            cells_per_wavelength: real([30, 25, 8, 9], '')
        }
    } as unknown as DiagnosticResultArray;
    const view = meshView(mesh, 0.001);
    expect(view.nodes.join()).toBe('0,1,2,3,4');
    expect(view.extent.join()).toBe('1,4');
    expect(view.runs.length).toBe(2);
    expect(view.runs[0].end).toBe(2);
    expect(view.runs[1].resolution).toBe('poor');
    expect(view.runs[1].perWavelength.join()).toBe('8,9');
    expect(view.cells).toBe(4);
});

test('dense nodes thin out to a few pixels apart', () => {
    expect(drawnNodes([0, 0.1, 0.2, 1, 1.05, 2], 10).join()).toBe('0,1,2');
});

test('a 2D mesh marks its coarse cells in columns, in project units', () => {
    const mesh = {
        id: 'mesh',
        name: 'Mesh',
        values: {
            extent_x_start: value(0),
            extent_x_end: value(0.002),
            extent_start: value(0.001),
            extent_end: value(0.003),
            fewest_cells_per_wavelength: value(8, '')
        },
        arrays: {
            x: real([0, 0.001, 0.002]),
            z: real([0, 0.001, 0.002, 0.003]),
            cell_size_x: real([0.001, 0.001]),
            cell_size_z: real([0.001, 0.001, 0.001]),
            // x outer: column 0 is fine, column 1 coarse, coarse, poor.
            cells_per_wavelength: real([30, 30, 30, 12, 15, 8], '')
        }
    } as unknown as DiagnosticResultArray;
    const view = meshView2d(mesh, 0.001);
    expect(view.x.join()).toBe('0,1,2');
    expect(view.extentZ.join()).toBe('1,3');
    expect(view.cells.join()).toBe('2,3');
    expect(view.patches.length).toBe(2);
    expect(view.patches[0].z.join()).toBe('0,2');
    expect(view.patches[1].resolution).toBe('poor');
});

test('a subgridded 3D mesh brings its coarse grid and boxes in boxes, in project units', () => {
    const axes = ['x', 'y', 'z'];
    const values: Record<string, { value: number; unit: string }> = {
        fewest_cells_per_wavelength: value(20, '')
    };
    const arrays: Record<string, ReturnType<typeof real>> = {};
    for (const a of axes) {
        values[`extent_${a}_start`] = value(0.002);
        values[`extent_${a}_end`] = value(0.006);
        values[`coarse_extent_${a}_start`] = value(0.002);
        values[`coarse_extent_${a}_end`] = value(0.01);
        arrays[a] = real([0.002, 0.004, 0.006]);
        arrays[`cell_size_${a}`] = real([0.002, 0.002]);
        arrays[`cells_per_wavelength_${a}`] = real([20, 20], '');
        arrays[`coarse_${a}`] = real([0, 0.002, 0.006, 0.01]);
        // A box from 4 to 6 mm with three lines, and one in it with two.
        arrays[`box_${a}`] = real([0.004, 0.005, 0.006, 0.0045, 0.005]);
    }
    arrays.boxes = real([1, 3, 3, 3, 2, 2, 2, 2], '');
    // The outer box's 8 cells: 3 of material 0, 5 of 1; the inner one's
    // single cell of 1.
    arrays.box_materials = real([0, 3, 1, 5, 1, 1], '');
    const view = meshView3d(
        { id: 'mesh', name: 'Mesh', values, arrays } as unknown as DiagnosticResultArray,
        0.001
    );
    expect(view.coarse?.lines[0].join()).toBe('0,2,6,10');
    expect(view.coarse?.extent.max.join()).toBe('10,10,10');
    expect(view.boxes.map((box) => box.level).join()).toBe('1,2');
    expect(view.boxes[1].lines[2].join()).toBe('4.5,5');
    expect([...view.boxes[0].materials!].join()).toBe('0,0,0,1,1,1,1,1');
    expect([...view.boxes[1].materials!].join()).toBe('1');
    expect(view.planes[0].join()).toBe('0,2,4,4.5,5,6,10');
});

test('a 3D mesh without subgridding has no coarse grid or boxes', () => {
    const values: Record<string, { value: number; unit: string }> = {
        fewest_cells_per_wavelength: value(20, '')
    };
    const arrays: Record<string, ReturnType<typeof real>> = {};
    for (const a of ['x', 'y', 'z']) {
        values[`extent_${a}_start`] = value(0);
        values[`extent_${a}_end`] = value(0.002);
        arrays[a] = real([0, 0.001, 0.002]);
        arrays[`cell_size_${a}`] = real([0.001, 0.001]);
        arrays[`cells_per_wavelength_${a}`] = real([20, 20], '');
    }
    const view = meshView3d(
        { id: 'mesh', name: 'Mesh', values, arrays } as unknown as DiagnosticResultArray,
        0.001
    );
    expect(view.coarse).toBe(null);
    expect(view.boxes.length).toBe(0);
    expect(view.planes[2].join()).toBe('0,1,2');
});
