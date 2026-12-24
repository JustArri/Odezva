/** KiCad boards as the GUI shows them: what needs no fetching. */

import type { BoardView, NodeInfo, ProjectDetails } from '$lib/generated/editor/models';

export type BoardInfo = Extract<NodeInfo, { kind: 'board' }>;

/** A board's layer node. */
export type BoardLayerInfo = Extract<NodeInfo, { kind: 'board_layer' }>;

export const isBoard = (node: NodeInfo): node is BoardInfo => node.kind === 'board';

/** A board's child kinds: its layers, nets, vias, parts and a part. */
export const boardChildKinds = [
    'board_layer',
    'board_net',
    'board_vias',
    'board_parts',
    'board_part'
] as const;

/** Whether a node is made by a board's import, so it cannot be made, moved or renamed. */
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

/** Whether a board's child holds no nodes: a net or a part. */
export const isBoardLeaf = (node: NodeInfo) =>
    node.kind === 'board_net' || node.kind === 'board_part';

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
