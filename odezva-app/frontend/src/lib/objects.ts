import type {
    NodeInfo,
    NodeInput,
    Operation,
    ProjectDetails,
    ShapeString,
    TransformString
} from '$lib/generated/editor/models';
import { nodes, type Target } from '$lib/edits';
import { toSource } from '$lib/source';
import { intoXZ, renameAxes } from '$lib/planeFrame';
import {
    isObject,
    isOperand,
    materialOf,
    nodeOf,
    operationLabels,
    type HolderInfo,
    type ObjectInfo,
    objectNoun
} from '$lib/nodes';
import { grouped } from '$lib/state/history.svelte';
import { interval, objectSpans, zRange } from '$lib/geometry';
import { freshName } from '$lib/materials';
import { outline, outlineBounds, placed, shapeIn } from '$lib/shapes';
import {
    objectWorld3,
    placedBounds,
    profileAxes,
    solid,
    solidBounds,
    type Box3,
    type Vec3
} from '$lib/solids';
import { objectWorld } from '$lib/transform';
import { children, groupContentBounds } from '$lib/tree';
import { formatNumber } from '$lib/units';
import { newConductor, type ConductorInfo } from '$lib/conductors';
import type { MeshInfo } from '$lib/meshes';

export function defaultMaterial(details: ProjectDetails): number {
    const own = details.materials.filter((material) => !material.builtin);
    const pick =
        own.at(-1) ??
        details.materials.find((material) => material.builtin === 'pec') ??
        details.materials[0];
    return pick.id;
}

/** Adds a sheet or a wire of perfect conductor to `parent`, by what is there. */
export function appendConductor(
    target: Target,
    details: ProjectDetails,
    parent: number | null,
    kind: 'sheet' | 'polygon' | 'wire'
): Promise<number> {
    const box = groupContentBounds(details, parent);
    const pec = details.materials.find((material) => material.builtin === 'pec');
    const material = pec?.id ?? defaultMaterial(details);
    const name = freshName(kind === 'polygon' ? 'sheet' : kind, children(details, parent));
    const space = details.domain.dimension === 'three';
    return nodes.create(target, newConductor(kind, material, parent, space, name, box));
}

/** Adds an object to `parent` (null: the top), after what is there. */
export async function appendObject(
    target: Target,
    details: ProjectDetails,
    parent: number | null = null
): Promise<number> {
    const box = groupContentBounds(details, parent);
    const name = freshName(objectNoun(details.domain.dimension), children(details, parent));
    // An operand takes its boolean's material.
    const material = isOperand(details, { parent }) ? null : defaultMaterial(details);
    const create = (shape: ShapeString) =>
        nodes.create(target, { kind: 'object', name, material, shape, parent });
    if (details.domain.dimension === 'three') {
        // A cube beside what is there along x.
        const x0 = box ? box.x[1] : 0;
        const at = (value: number) => formatNumber(value);
        return create({
            type: 'box',
            min: { x: at(x0), y: '0', z: '0' },
            max: { x: at(x0 + 10), y: '10', z: '10' }
        });
    }
    if (details.domain.dimension === 'two') {
        // To the right of what is there, as tall as it.
        const [x0, z0, z1] = box ? [box.x[1], box.z[0], box.z[1]] : [0, 0, 10];
        const width = box ? Math.max(box.x[1] - box.x[0], z1 - z0) / 2 || 10 : 10;
        return create(shapeIn('box', [x0, x0 + width], [z0, z1 > z0 ? z1 : z0 + width]));
    }
    if (parent != null) {
        const [start, end] = box ? box.z : [0, 10];
        const width = end - start || 10;
        return create(interval(formatNumber(end), formatNumber(end + width)));
    }
    const spans = objectSpans(details);
    const last = spans.reduce<(typeof spans)[number] | null>(
        (best, span) => (!best || span.end > best.end ? span : best),
        null
    );
    const start = last ? last.end : 0;
    const width = last ? last.end - last.start : 10;
    return create(interval(formatNumber(start), formatNumber(start + width)));
}

// The new part keeps the original end expression, so a parametric end stays parametric.
export function splitObject(
    project: Target,
    details: ProjectDetails,
    target: ObjectInfo,
    at: string
): Promise<number> {
    const range = zRange(target.shape);
    const start = range.start.expression;
    const end = range.end.expression;
    const name = nextName(target.name, children(details, target.parent ?? null));
    return grouped(project.id, `split ‘${target.name}’`, async () => {
        await nodes.update(project, target.id, { shape: interval(start, at) });
        return nodes.create(project, {
            kind: 'object',
            name,
            material: target.material,
            shape: interval(at, end),
            parent: target.parent ?? null
        });
    });
}

function nextName(name: string, taken: { name: string }[]): string {
    const base = name.replace(/\s+\d+$/, '');
    const names = new Set(taken.map((entry) => entry.name));
    for (let n = 2; ; n += 1) {
        if (!names.has(`${base} ${n}`)) return `${base} ${n}`;
    }
}

export async function deleteObject(
    project: Target,
    target: ObjectInfo | ConductorInfo | MeshInfo
): Promise<boolean> {
    await nodes.remove(project, target.id);
    return true;
}

/** Adds an empty group to `parent` (null: the top). */
export function appendGroup(
    target: Target,
    details: ProjectDetails,
    parent: number | null = null
): Promise<number> {
    return nodes.create(target, {
        kind: 'group',
        name: freshName('group', children(details, parent)),
        parent
    });
}

/** Deletes a group or boolean with what is in it; Undo brings them back. */
export async function deleteGroup(project: Target, target: HolderInfo): Promise<boolean> {
    await nodes.remove(project, target.id);
    return true;
}

/**
 * Combines `ids`, siblings or not, into a new boolean where the first of
 * them is: they become its operands in the order given, the first the body
 * a subtraction cuts. The boolean takes the first filled one's material,
 * and they give up theirs.
 */
export async function combine(
    project: Target,
    details: ProjectDetails,
    ids: number[],
    operation: Operation
): Promise<number | null> {
    const picked = ids.map((id) => nodeOf(details, id)).filter((node): node is NodeInfo => !!node);
    // Not a node and also what holds it.
    const top = picked.filter(
        (node) => !picked.some((other) => other !== node && isWithin(details, node, other.id))
    );
    if (!top.length) return null;
    const first = top[0];
    const parent = first.parent ?? null;
    const material =
        top.map(materialOf).find((value) => value != null) ??
        (isOperand(details, first) ? null : defaultMaterial(details));
    const label = operationLabels[operation].toLowerCase();
    return grouped(project.id, `${label} ${top.length} nodes`, async () => {
        const id = await nodes.create(project, {
            kind: 'boolean',
            name: freshName(label, children(details, parent)),
            operation,
            material: isOperand(details, first) ? null : material,
            parent,
            index: first.index
        });
        for (const node of top) {
            await nodes.update(project, node.id, {
                parent: id,
                ...(materialOf(node) != null ? { material: null } : {})
            });
        }
        return id;
    });
}

function isWithin(details: ProjectDetails, node: NodeInfo, holder: number): boolean {
    const seen = new Set<number>();
    for (let next = nodeOf(details, node.parent); next && !seen.has(next.id); ) {
        if (next.id === holder) return true;
        seen.add(next.id);
        next = nodeOf(details, next.parent);
    }
    return false;
}

/** The kinds of copy node, as the editor creates them. */
export type CopyKind = 'array' | 'mirror' | 'polar' | 'symmetric';

/** The box the objects in `ids` (or inside them) take, where they are; `null` without one. */
function nodesBox(details: ProjectDetails, ids: number[]): Box3 | null {
    const objects = details.geometry.filter(
        (node): node is ObjectInfo =>
            isObject(node) && ids.some((id) => node.id === id || isWithin(details, node, id))
    );
    const boxes = objects.flatMap((object): Box3[] => {
        if (details.domain.dimension === 'three') {
            const form = solid(object.shape);
            const world = objectWorld3(details, object);
            return form && world ? [placedBounds(solidBounds(form), world)] : [];
        }
        const form = outline(object.shape);
        const world = objectWorld(details, object);
        if (!form || !world) return [];
        const flat = outlineBounds(placed(form, world));
        return [{ min: [flat.x[0], 0, flat.z[0]], max: [flat.x[1], 0, flat.z[1]] }];
    });
    if (!boxes.length) return null;
    return {
        min: [0, 1, 2].map((i) => Math.min(...boxes.map((b) => b.min[i]))) as Vec3,
        max: [0, 1, 2].map((i) => Math.max(...boxes.map((b) => b.max[i]))) as Vec3
    };
}

/**
 * Puts the selected nodes in a new copy node at the first one's place:
 * an array stepping along x by half again their width, a mirror across
 * the plane at their right side, four turns or C₄ᵥ about y (z in 3D)
 * through the origin.
 */
export async function wrapInCopies(
    project: Target,
    details: ProjectDetails,
    ids: number[],
    kind: CopyKind
): Promise<number | null> {
    const picked = ids.map((id) => nodeOf(details, id)).filter((node): node is NodeInfo => !!node);
    const top = picked.filter(
        (node) => !picked.some((other) => other !== node && isWithin(details, node, other.id))
    );
    if (!top.length) return null;
    const first = top[0];
    const parent = first.parent ?? null;
    const one = details.domain.dimension === 'one';
    const space = details.domain.dimension === 'three';
    const box = nodesBox(
        details,
        top.map((node) => node.id)
    );
    // 1D projects lie along z, the others' x leads.
    const along = one ? 2 : 0;
    const width = box ? box.max[along] - box.min[along] : 0;
    const fmt = (value: number) => formatNumber(value || 10);
    const name = freshName(kind, children(details, parent));
    const axis = one ? 'z' : 'x';
    const common = { name, parent, index: first.index };
    const input: NodeInput =
        kind === 'array'
            ? {
                  ...common,
                  kind,
                  steps: [{ count: '3', step: { [axis]: fmt(1.5 * width) } }]
              }
            : kind === 'mirror'
              ? {
                    ...common,
                    kind,
                    axis,
                    origin: { [axis]: formatNumber(box ? box.max[along] : 0) }
                }
              : kind === 'polar'
                ? { ...common, kind, count: '4', ...(space ? { axis: 'z' as const } : {}) }
                : { ...common, kind, group: 'C4v', ...(space ? { axis: 'z' as const } : {}) };
    return grouped(project.id, `put ${top.length} nodes in a ${kind}`, async () => {
        const id = await nodes.create(project, input);
        for (const node of top) await nodes.update(project, node.id, { parent: id });
        return id;
    });
}

/**
 * Puts a node in a new offset or shell at its place, which takes its
 * material: an offset growing it by a tenth of its smallest size, a shell
 * of that thickness inside it.
 */
export async function wrapIn(
    project: Target,
    details: ProjectDetails,
    id: number,
    kind: 'offset' | 'shell'
): Promise<number | null> {
    const node = nodeOf(details, id);
    if (!node) return null;
    const parent = node.parent ?? null;
    const box = nodesBox(details, [id]);
    const sizes = box
        ? [0, 1, 2].map((i) => box.max[i] - box.min[i]).filter((size) => size > 0)
        : [];
    const size = formatNumber(sizes.length ? Math.min(...sizes) / 10 : 1);
    const operand = isOperand(details, node);
    const material = operand ? null : (materialOf(node) ?? defaultMaterial(details));
    const common = { name: freshName(kind, children(details, parent)), parent, index: node.index };
    const input: NodeInput =
        kind === 'offset'
            ? { ...common, kind, material, distance: size }
            : { ...common, kind, material, thickness: size, side: 'in' };
    return grouped(
        project.id,
        `put '${node.name}' in a${kind === 'offset' ? 'n' : ''} ${kind}`,
        async () => {
            const wrapper = await nodes.create(project, input);
            await nodes.update(project, id, {
                parent: wrapper,
                ...(materialOf(node) != null ? { material: null } : {})
            });
            return wrapper;
        }
    );
}

/**
 * The picked nodes a loft can take: sheets, and copy nodes holding only
 * sheets, two at least; else `null`.
 */
export function loftable(details: ProjectDetails, ids: number[]): NodeInfo[] | null {
    const picked = ids.map((id) => nodeOf(details, id));
    const sheetsIn = (node: NodeInfo) =>
        node.kind === 'sheet'
            ? 1
            : node.kind === 'array' ||
                node.kind === 'mirror' ||
                node.kind === 'polar' ||
                node.kind === 'symmetric'
              ? children(details, node.id).every((inner) => inner.kind === 'sheet')
                  ? children(details, node.id).length
                  : 0
              : 0;
    if (picked.some((node) => !node || !sheetsIn(node))) return null;
    const nodes = picked as NodeInfo[];
    return nodes.reduce((sum, node) => sum + sheetsIn(node), 0) >= 2 ? nodes : null;
}

/**
 * Puts the picked sheets, and copy nodes of them, in a new loft at the
 * first one's place, ordered by where they lie. The loft takes the first
 * sheet's material, and the sheets' transform when they all share it;
 * the sheets give up their material and thickness.
 */
export async function loftSheets(
    project: Target,
    details: ProjectDetails,
    ids: number[]
): Promise<number | null> {
    const picked = loftable(details, ids);
    if (!picked) return null;
    const first = picked[0];
    const sheets = picked.flatMap((node) =>
        node.kind === 'sheet' ? [node] : children(details, node.id)
    ) as Extract<NodeInfo, { kind: 'sheet' }>[];
    const height = (node: NodeInfo) => {
        const sheet = (node.kind === 'sheet' ? node : children(details, node.id)[0]) as Extract<
            NodeInfo,
            { kind: 'sheet' }
        >;
        return sheet.at.value.kind === 'value' ? sheet.at.value.value : 0;
    };
    const ordered = [...picked].sort((a, b) => height(a) - height(b));
    const parent = first.parent ?? null;
    const transforms = sheets.map((sheet) => JSON.stringify(toSource(sheet.transform ?? {})));
    const shared = transforms.every((transform) => transform === transforms[0]);
    const material = sheets.find((sheet) => sheet.material != null)?.material;
    const input: NodeInput = {
        name: freshName('loft', children(details, parent)),
        parent,
        index: first.index,
        kind: 'loft',
        material: material ?? defaultMaterial(details),
        ...(shared ? { transform: toSource(sheets[0].transform ?? {}) as TransformString } : {})
    };
    return grouped(project.id, `loft ${sheets.length} sheets`, async () => {
        const id = await nodes.create(project, input);
        for (const [index, node] of ordered.entries())
            await nodes.update(project, node.id, { parent: id, index });
        for (const sheet of sheets)
            await nodes.update(project, sheet.id, {
                material: null,
                thickness: null,
                ...(shared ? { transform: {} } : {})
            });
        return id;
    });
}

/**
 * Puts a sheet in a new extrude or revolve at its place, as its profile:
 * the sheet gives up its material and thickness to it. An extrude rises
 * 10 along the sheet's axis; a revolve turns a full turn about its plane's
 * second axis, on the line along the sheet's lower edge.
 */
export async function sweepSheet(
    project: Target,
    details: ProjectDetails,
    sheet: Extract<ConductorInfo, { kind: 'sheet' }>,
    kind: 'extrude' | 'revolve'
): Promise<number> {
    const parent = sheet.parent ?? null;
    const name = freshName(kind, children(details, parent));
    const common = { name, parent, index: sheet.index, material: sheet.material ?? null };
    const [, axis] = profileAxes[sheet.axis];
    const radial = (['x', 'y', 'z'] as const).find((a) => a !== axis && a !== sheet.axis)!;
    const plane = profileAxes[sheet.axis];
    const form = outline(renameAxes(sheet.profile, intoXZ(plane)));
    const bounds = form && outlineBounds(form);
    const lower = bounds ? (radial === plane[0] ? bounds.x[0] : bounds.z[0]) : 0;
    // The sheet's transform moves to the sweep: its profile takes none.
    const transform = toSource(sheet.transform ?? {}) as TransformString;
    const input: NodeInput =
        kind === 'extrude'
            ? { ...common, transform, kind, height: '10' }
            : { ...common, transform, kind, axis, origin: { [radial]: formatNumber(lower) } };
    return grouped(project.id, `make sheet '${sheet.name}' a ${kind}`, async () => {
        const id = await nodes.create(project, input);
        await nodes.update(project, sheet.id, {
            parent: id,
            material: null,
            thickness: null,
            transform: {}
        });
        return id;
    });
}
