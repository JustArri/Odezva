import { expect, test } from 'bun:test';
import { currentLoop, voltagePath, type MeshLines } from './integrals';

/** Lines 0 to 10 every 1 along x and z, and y in 3D, with a PML cell beyond each end. */
function mesh(threeD: boolean): MeshLines {
    const lines = Array.from({ length: 13 }, (_, i) => i - 1);
    return {
        lines: [lines, threeD ? lines : null, lines],
        extent: [[0, 10], threeD ? [0, 10] : null, [0, 10]]
    };
}

test('a path snaps its ends to nodes and runs along x, then y, then z', () => {
    expect(voltagePath([1.2, 2, 3.4], [5.6, 7, 3.4], mesh(true))).toEqual([
        [1, 2, 3],
        [6, 2, 3],
        [6, 7, 3]
    ]);
    // Not into the PML; without a mesh, as written.
    expect(voltagePath([-3, 0, 0], [0, 0, 20], mesh(true))[0]).toEqual([0, 0, 0]);
    expect(voltagePath([0.5, 0, 0], [0.5, 0, 2], null)).toEqual([
        [0.5, 0, 0],
        [0.5, 0, 2]
    ]);
});

test('a 3D loop lies on cell centers, flat along its thinnest axis', () => {
    const { corners, flat } = currentLoop([2.2, 3.1, 5.2], [7.9, 7.6, 5.2], false, mesh(true));
    expect(flat).toBe(2);
    // Counterclockwise seen from +z: +x along the low y, then +y.
    expect(corners).toEqual([
        [2.5, 3.5, 5.5],
        [7.5, 3.5, 5.5],
        [7.5, 7.5, 5.5],
        [2.5, 7.5, 5.5]
    ]);
});

test('a 2D loop runs counterclockwise seen from +y: up z first', () => {
    const { corners, flat } = currentLoop([1.2, 0, 2.3], [3.8, 0, 5.7], true, mesh(false));
    expect(flat).toBe(1);
    expect(corners).toEqual([
        [1.5, 0, 2.5],
        [1.5, 0, 5.5],
        [3.5, 0, 5.5],
        [3.5, 0, 2.5]
    ]);
});
