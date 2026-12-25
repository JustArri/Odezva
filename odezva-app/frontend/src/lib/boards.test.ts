import { expect, test } from 'bun:test';
import type { NodeInfo, ProjectDetails } from '$lib/generated/editor/models';
import { boardSummary, drawnBoardOf, footprintName, isBoardLeaf, isDrawnBoard } from './boards';

/** A node of `kind` with what the tree needs; the rest is not read. */
const node = (id: number, kind: string, parent: number | null, extra = {}) =>
    ({
        id,
        kind,
        parent,
        name: `n${id}`,
        index: id,
        enabled: true,
        ...extra
    }) as unknown as NodeInfo;

const details = (geometry: NodeInfo[]) => ({ geometry }) as unknown as ProjectDetails;

test('a board without a file is drawn, and its nodes find it', () => {
    const drawn = node(0, 'board', null);
    const kicad = node(10, 'board', null, { source: 'abc' });
    const d = details([
        drawn,
        node(1, 'board_layer', 0),
        node(2, 'board_net', 1),
        node(3, 'copper', 2),
        kicad,
        node(11, 'board_layer', 10),
        node(12, 'board_net', 11)
    ]);
    expect(isDrawnBoard(drawn)).toBe(true);
    expect(isDrawnBoard(kicad)).toBe(false);
    expect(drawnBoardOf(d, d.geometry[3])?.id).toBe(0);
    expect(drawnBoardOf(d, drawn)?.id).toBe(0);
    expect(drawnBoardOf(d, d.geometry[6])).toBe(null);
    // A net holding copper is no leaf; a KiCad board's net is.
    expect(isBoardLeaf(d.geometry[2], d)).toBe(false);
    expect(isBoardLeaf(d.geometry[6], d)).toBe(true);
    expect(isBoardLeaf(d.geometry[3], d)).toBe(true);
});

test('a drawn board says so in its summary', () => {
    const view = {
        file_name: '',
        layers: [
            { name: 'F.Cu', copper: true, bottom: 1.6, top: 1.6 },
            { name: 'core', copper: false, bottom: 0, top: 1.6 },
            { name: 'B.Cu', copper: true, bottom: 0, top: 0 }
        ]
    } as unknown as Parameters<typeof boardSummary>[0];
    expect(boardSummary(view, 'mm')).toBe('drawn · 2 copper layers · 1.6 mm thick');
});

test('a footprint file names its footprint without its library', () => {
    expect(footprintName('(footprint "Lib:SOT-23" (layer "F.Cu"))')).toBe('SOT-23');
    expect(footprintName('  (module R_0402 (layer F.Cu))')).toBe('R_0402');
    expect(footprintName('(kicad_pcb)')).toBe(null);
});
