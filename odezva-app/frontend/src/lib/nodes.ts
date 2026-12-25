import type { NodeInfo, ProjectDetails } from '$lib/generated/editor/models';
import type { LoftInfo, SweepInfo } from '$lib/swept';

/** A shape filled with a material, or with nothing as a boolean's operand. */
export type ObjectInfo = Extract<NodeInfo, { kind: 'object' }>;
/** A folder of nodes with a transform. */
export type GroupInfo = Extract<NodeInfo, { kind: 'group' }>;
/** Its children combined, filled with its material. */
export type BooleanInfo = Extract<NodeInfo, { kind: 'boolean' }>;
/** A node that copies what it holds: an array, a mirror, a polar or a symmetric node. */
export type CopyInfo = Extract<NodeInfo, { kind: 'array' | 'mirror' | 'polar' | 'symmetric' }>;
/** What is in a board: its layers, nets, vias and parts, and a drawn board's copper, zones, vias and fences. */
export type BoardChildInfo = Extract<
    NodeInfo,
    {
        kind:
            | 'board_layer'
            | 'board_net'
            | 'board_vias'
            | 'board_parts'
            | 'board_part'
            | 'copper'
            | 'zone'
            | 'via'
            | 'via_fence';
    }
>;
/** Its one child grown or shrunk, or walled: an offset or a shell. */
export type WrapInfo = Extract<NodeInfo, { kind: 'offset' | 'shell' }>;
/**
 * How far an offset or a shell reaches out of its child's surface, by its
 * fields' values; 0 for other nodes and while a field has no value.
 */
export function wrapReach(node: NodeInfo): number {
    const valueOf = (info: { value: { kind: string; value?: number } } | undefined) =>
        info?.value.kind === 'value' ? (info.value.value ?? 0) : 0;
    if (node.kind === 'offset') return Math.max(0, valueOf(node.distance));
    if (node.kind !== 'shell') return 0;
    const thickness = valueOf(node.thickness);
    return node.side === 'out' ? thickness : node.side === 'centered' ? thickness / 2 : 0;
}

/** A node that holds others, or a board's child, which the tree shows as one. */
export type HolderInfo =
    | GroupInfo
    | BooleanInfo
    | CopyInfo
    | SweepInfo
    | LoftInfo
    | WrapInfo
    | BoardChildInfo;

export const isObject = (node: NodeInfo): node is ObjectInfo => node.kind === 'object';
export const isWrap = (node: NodeInfo): node is WrapInfo =>
    node.kind === 'offset' || node.kind === 'shell';
export const isHolder = (node: NodeInfo): node is HolderInfo =>
    node.kind !== 'object' && node.kind !== 'sheet' && node.kind !== 'wire';

export const objectsOf = (details: ProjectDetails): ObjectInfo[] =>
    details.geometry.filter(isObject);
export const holdersOf = (details: ProjectDetails): HolderInfo[] =>
    details.geometry.filter(isHolder);
export const groupsOf = (details: ProjectDetails): GroupInfo[] =>
    details.geometry.filter((node): node is GroupInfo => node.kind === 'group');

export const nodeOf = (details: ProjectDetails, id: number | null | undefined) =>
    id == null ? undefined : details.geometry.find((node) => node.id === id);

export const objectOf = (details: ProjectDetails, id: number | null | undefined) => {
    const node = nodeOf(details, id);
    return node && isObject(node) ? node : undefined;
};

/**
 * The boolean, offset or shell `parent` is, or is inside: the one whose
 * material fills a child of it.
 */
export function fillerAround(
    details: ProjectDetails,
    parent: number | null | undefined
): BooleanInfo | WrapInfo | null {
    const seen = new Set<number>();
    for (let next = nodeOf(details, parent); next && !seen.has(next.id); ) {
        if (next.kind === 'boolean' || isWrap(next)) return next;
        seen.add(next.id);
        next = nodeOf(details, next.parent);
    }
    return null;
}

/** Whether a node is part of a boolean, so takes no material of its own. */
export const isOperand = (details: ProjectDetails, node: { parent?: number | null }) =>
    fillerAround(details, node.parent) != null;

/** The material a node is filled with, if it is one that fills. */
export const materialOf = (node: NodeInfo): number | null =>
    node.kind === 'object' ||
    node.kind === 'boolean' ||
    node.kind === 'extrude' ||
    node.kind === 'revolve' ||
    node.kind === 'loft' ||
    node.kind === 'offset' ||
    node.kind === 'shell' ||
    node.kind === 'sheet' ||
    node.kind === 'wire' ||
    node.kind === 'mesh' ||
    node.kind === 'board_layer'
        ? (node.material ?? null)
        : null;

export const kindLabels: Record<NodeInfo['kind'], string> = {
    group: 'Group',
    object: 'Object',
    boolean: 'Boolean',
    extrude: 'Extrude',
    revolve: 'Revolve',
    loft: 'Loft',
    offset: 'Offset',
    shell: 'Shell',
    array: 'Array',
    mirror: 'Mirror',
    polar: 'Polar copies',
    symmetric: 'Symmetric',
    sheet: 'Sheet',
    wire: 'Wire',
    board: 'Board',
    board_layer: 'Board layer',
    board_net: 'Net',
    board_vias: 'Vias',
    board_parts: 'Parts',
    board_part: 'Part',
    copper: 'Copper',
    zone: 'Zone',
    via: 'Via',
    via_fence: 'Via fence',
    mesh: 'Mesh'
};

/** What the GUI calls an object node: a solid in 3D, a shape in 1D and 2D. */
export const objectNoun = (dimension: string): 'solid' | 'shape' =>
    dimension === 'three' ? 'solid' : 'shape';

/** A node kind's label, an object's by the project's dimension. */
export const kindLabel = (kind: NodeInfo['kind'], dimension: string) =>
    kind === 'object' ? (dimension === 'three' ? 'Solid' : 'Shape') : kindLabels[kind];

export const operationLabels = {
    union: 'Union',
    subtract: 'Subtract',
    intersect: 'Intersect'
} as const;
