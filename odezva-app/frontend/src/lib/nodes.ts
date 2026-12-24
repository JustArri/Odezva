import type { NodeInfo, ProjectDetails } from '$lib/generated/editor/models';
import type { SweepInfo } from '$lib/swept';

/** A shape filled with a material, or with nothing as a boolean's operand. */
export type ObjectInfo = Extract<NodeInfo, { kind: 'object' }>;
/** A folder of nodes with a transform. */
export type GroupInfo = Extract<NodeInfo, { kind: 'group' }>;
/** Its children combined, filled with its material. */
export type BooleanInfo = Extract<NodeInfo, { kind: 'boolean' }>;
/** A node that copies what it holds: an array, a mirror, a polar or a symmetric node. */
export type CopyInfo = Extract<NodeInfo, { kind: 'array' | 'mirror' | 'polar' | 'symmetric' }>;
/** What a board's import makes in it: its layers, nets, vias and parts. */
export type BoardChildInfo = Extract<
    NodeInfo,
    { kind: 'board_layer' | 'board_net' | 'board_vias' | 'board_parts' | 'board_part' }
>;
/** A node that holds others, or a board's child, which the tree shows as one. */
export type HolderInfo = GroupInfo | BooleanInfo | CopyInfo | SweepInfo | BoardChildInfo;

export const isObject = (node: NodeInfo): node is ObjectInfo => node.kind === 'object';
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

/** The boolean `parent` is, or is inside: the one whose operand a child of it is. */
export function booleanAround(
    details: ProjectDetails,
    parent: number | null | undefined
): BooleanInfo | null {
    const seen = new Set<number>();
    for (let next = nodeOf(details, parent); next && !seen.has(next.id); ) {
        if (next.kind === 'boolean') return next;
        seen.add(next.id);
        next = nodeOf(details, next.parent);
    }
    return null;
}

/** Whether a node is part of a boolean, so takes no material of its own. */
export const isOperand = (details: ProjectDetails, node: { parent?: number | null }) =>
    booleanAround(details, node.parent) != null;

/** The material a node is filled with, if it is one that fills. */
export const materialOf = (node: NodeInfo): number | null =>
    node.kind === 'object' ||
    node.kind === 'boolean' ||
    node.kind === 'extrude' ||
    node.kind === 'revolve' ||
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
