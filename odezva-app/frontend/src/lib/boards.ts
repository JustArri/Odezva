/** KiCad boards as the GUI shows them: what needs no fetching. */

import type { BoardView, NodeInfo, ProjectDetails } from '$lib/generated/editor/models';

export type BoardInfo = Extract<NodeInfo, { kind: 'board' }>;

/** A board's layer node. */
export type BoardLayerInfo = Extract<NodeInfo, { kind: 'board_layer' }>;

export const isBoard = (node: NodeInfo): node is BoardInfo => node.kind === 'board';

/** Whether a board is drawn in the project: it has no file. */
export const isDrawnBoard = (node: NodeInfo): boolean => node.kind === 'board' && !node.source;

/** The drawn board a node is or is in, if it is in one. */
export function drawnBoardOf(details: ProjectDetails, node: NodeInfo): BoardInfo | null {
    let at: NodeInfo | undefined = node;
    for (let depth = 0; at && depth <= details.geometry.length; depth++) {
        if (at.kind === 'board') return at.source ? null : at;
        const parent: number | null | undefined = at.parent;
        at = details.geometry.find((entry) => entry.id === parent);
    }
    return null;
}

/** The board a node is or is in, drawn or read from a file. */
export function boardOf(details: ProjectDetails, node: NodeInfo): BoardInfo | null {
    let at: NodeInfo | undefined = node;
    for (let depth = 0; at && depth <= details.geometry.length; depth++) {
        if (isBoard(at)) return at;
        const parent: number | null | undefined = at.parent;
        at = details.geometry.find((entry) => entry.id === parent);
    }
    return null;
}

/** A board's child kinds: its layers, nets, vias, parts and a part, and drawn copper, zones, vias and fences. */
export const boardChildKinds = [
    'board_layer',
    'board_net',
    'board_vias',
    'board_parts',
    'board_part',
    'copper',
    'zone',
    'via',
    'via_fence'
] as const;

/** Whether a node is in a board: a KiCad board's import makes it, a drawn board's are yours. */
export const isOfBoard = (node: NodeInfo) =>
    (boardChildKinds as readonly string[]).includes(node.kind);

/** A board child's tags less the one its import gave it, which the tree need not repeat. */
export function ownTags(node: NodeInfo): string[] {
    const given =
        node.kind === 'board_layer'
            ? `layer:${node.name}`
            : node.kind === 'board_net' && node.net
              ? `net:${node.net}`
              : null;
    return (node.tags ?? []).filter((tag) => tag !== given);
}

/** Whether a board's child holds no nodes: a part, copper, a zone, a via or a fence, or a KiCad board's net. */
export const isBoardLeaf = (node: NodeInfo, details?: ProjectDetails) =>
    node.kind === 'board_part' ||
    node.kind === 'copper' ||
    node.kind === 'zone' ||
    node.kind === 'via' ||
    node.kind === 'via_fence' ||
    (node.kind === 'board_net' && !details?.geometry.some((entry) => entry.parent === node.id));

/** The name a board's vias go by, as its node and as a layer of what it leaves out. */
export const VIAS = 'vias';

/**
 * What a board leaves out: the layers, and the nets on each, whose nodes
 * are disabled or `skip`ped (hidden in a view).
 */
export function boardLeftOut(
    details: ProjectDetails,
    node: BoardInfo,
    skip: (id: number) => boolean = () => false
): (layer: string, net?: string | null) => boolean {
    const layers = new Set<string>();
    const nets = new Set<string>();
    for (const child of details.geometry.filter((n) => n.parent === node.id)) {
        if (!child.enabled || skip(child.id)) layers.add(child.name);
        for (const net of details.geometry.filter((n) => n.parent === child.id))
            if (net.kind === 'board_net' && (!net.enabled || skip(net.id)))
                nets.add(`${child.name}\t${net.net}`);
    }
    return (layer, net) => layers.has(layer) || nets.has(`${layer}\t${net ?? ''}`);
}

/** The node of a board's layer, or of a net on a layer (`vias` for its plated holes). */
export function boardChild(
    details: ProjectDetails,
    node: BoardInfo,
    layer: string,
    net?: string | null
): NodeInfo | undefined {
    const layerNode = details.geometry.find((n) => n.parent === node.id && n.name === layer);
    if (net == null || !layerNode) return layerNode;
    return details.geometry.find(
        (n) => n.parent === layerNode.id && n.kind === 'board_net' && n.net === net
    );
}

/** A board layer's material. */
export const layerMaterial = (details: ProjectDetails, node: BoardInfo, layer: string) => {
    const child = boardChild(details, node, layer);
    return child?.kind === 'board_layer' ? child.material : undefined;
};

/** The material of a board's copper: its first copper layer's. */
export function boardCopperMaterial(
    details: ProjectDetails,
    node: BoardInfo,
    view: BoardView | null
) {
    const layer = view?.layers.find((layer) => layer.copper);
    return layer ? layerMaterial(details, node, layer.name) : undefined;
}

/** The copper a board puts in the model: what it does not leave out, each piece a loop at its z. */
export function boardCopper(
    view: BoardView,
    details: ProjectDetails,
    node: BoardInfo,
    skip?: (id: number) => boolean
): [number, number, number][][] {
    const out = boardLeftOut(details, node, skip);
    return view.copper
        .filter((piece) => !out(piece.layer, piece.net))
        .map((piece) => piece.outline.map(([x, y]) => [x, y, piece.z] as [number, number, number]));
}

/** A line on a board: its file, layers and size. */
export function boardSummary(view: BoardView | null, unit: string): string {
    if (!view) return 'reading…';
    const copper = view.layers.filter((layer) => layer.copper).length;
    const top = Math.max(...view.layers.map((layer) => layer.top), 0);
    return `${view.file_name || 'drawn'} · ${copper} copper layers · ${+top.toPrecision(4)} ${unit} thick`;
}

/** Reads a file the user picks, as text. */
export function pickBoardFile(): Promise<{ name: string; content: string } | null> {
    return pickTextFile('.kicad_pcb');
}

/** The name a footprint file gives its footprint, without a library's prefix. */
export function footprintName(content: string): string | null {
    const found = /^\s*\((?:footprint|module)\s+(?:"((?:[^"\\]|\\.)*)"|([^\s()]+))/.exec(content);
    const name = found?.[1] ?? found?.[2];
    return name == null ? null : name.slice(name.indexOf(':') + 1);
}

/** A text file the user picks, of the kinds `accept` names. */
export function pickTextFile(accept: string): Promise<{ name: string; content: string } | null> {
    return new Promise((resolve) => {
        const input = document.createElement('input');
        input.type = 'file';
        input.accept = accept;
        input.onchange = async () => {
            const file = input.files?.[0];
            resolve(file ? { name: file.name, content: await file.text() } : null);
        };
        input.oncancel = () => resolve(null);
        input.click();
    });
}
