/** KiCad boards as the GUI shows them: what needs no fetching. */

import type { BoardView, NodeInfo } from '$lib/generated/editor/models';

export type BoardInfo = Extract<NodeInfo, { kind: 'board' }>;

export const isBoard = (node: NodeInfo): node is BoardInfo => node.kind === 'board';

/** The copper a board puts in the model: what it does not leave out, each piece a loop at its z. */
export function boardCopper(view: BoardView, node: BoardInfo): [number, number, number][][] {
    const layers = new Set(node.leave_out?.layers ?? []);
    const nets = new Set(node.leave_out?.nets ?? []);
    return view.copper
        .filter((piece) => !layers.has(piece.layer) && !nets.has(piece.net))
        .map((piece) => piece.outline.map(([x, y]) => [x, y, piece.z] as [number, number, number]));
}

/** A line on a board: its file, layers and size. */
export function boardSummary(view: BoardView | null, unit: string): string {
    if (!view) return 'reading…';
    const copper = view.layers.filter((layer) => layer.copper).length;
    const top = Math.max(...view.layers.map((layer) => layer.top), 0);
    return `${view.file_name} · ${copper} copper layers · ${+top.toPrecision(4)} ${unit} thick`;
}

/** Reads a file the user picks, as text. */
export function pickBoardFile(): Promise<{ name: string; content: string } | null> {
    return new Promise((resolve) => {
        const input = document.createElement('input');
        input.type = 'file';
        input.accept = '.kicad_pcb';
        input.onchange = async () => {
            const file = input.files?.[0];
            resolve(file ? { name: file.name, content: await file.text() } : null);
        };
        input.oncancel = () => resolve(null);
        input.click();
    });
}
