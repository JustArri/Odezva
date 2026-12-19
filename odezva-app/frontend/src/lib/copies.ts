/**
 * Nodes that copy their contents, as the editor's model expands them:
 * arrays on a lattice, mirrors, turns about an axis and point groups.
 * Copy 0, the identity, is where the contents are drawn.
 */
import type { Axis, NodeInfo, PointGroup, ProjectDetails } from '$lib/generated/editor/models';
import { constant } from '$lib/geometry';
import {
    IDENTITY3,
    apply3,
    compose3,
    profileAxes,
    transform3,
    type Affine3,
    type Vec3
} from '$lib/solids';
import { ancestors, type Affine } from '$lib/transform';

import type { CopyInfo } from '$lib/nodes';

export const isCopying = (node: NodeInfo): node is CopyInfo =>
    node.kind === 'array' ||
    node.kind === 'mirror' ||
    node.kind === 'polar' ||
    node.kind === 'symmetric';

/** Whether any field in `value`, as the editor reports it, uses `$i`, `$j`, `$k` or `$n`. */
export function usesCopyIndices(value: unknown): boolean {
    if (!value || typeof value !== 'object') return false;
    const record = value as Record<string, unknown>;
    if (record.kind === 'varying') {
        const used = record.variables as Record<string, boolean> | undefined;
        return !!(used?.i || used?.j || used?.k || used?.n);
    }
    return Object.values(record).some(usesCopyIndices);
}

/** The most copies one node makes, as the editor allows. */
export const MAX_COPIES = 10_000;

const AXIS = { x: 0, y: 1, z: 2 } as const;

/** A point group's turns and whether it has mirror planes. */
export function groupParts(group: PointGroup): [number, boolean] {
    if (group === 'Cs') return [1, true];
    return [Number(group.slice(1, 2)), group.endsWith('v')];
}

type Info = { value: Parameters<typeof constant>[0] } | undefined | null;
const num = (info: Info, fallback = 0) => (info ? constant(info.value) : fallback);

function point(p: { x?: Info; y?: Info; z?: Info } | null | undefined): Vec3 | null {
    const xyz = [num(p?.x), num(p?.y), num(p?.z)];
    return xyz.some((v) => v == null) ? null : (xyz as Vec3);
}

/** `m` acting about `origin`. */
function about(m: Affine3['m'], origin: Vec3): Affine3 {
    const turned = apply3({ m, o: [0, 0, 0] }, origin);
    return { m, o: [0, 1, 2].map((i) => origin[i] - turned[i]) as Vec3 };
}

/** A turn about `axis` through `origin`, its first other axis towards its second. */
function turn(axis: Axis, origin: Vec3, angle: number): Affine3 {
    const [u, v] = profileAxes[axis].map((a) => AXIS[a]);
    const m = IDENTITY3.m.map((row) => [...row]) as Affine3['m'];
    const [s, c] = [Math.sin(angle), Math.cos(angle)];
    m[u][u] = c;
    m[u][v] = -s;
    m[v][u] = s;
    m[v][v] = c;
    return about(m, origin);
}

function mirror(normal: Axis, origin: Vec3): Affine3 {
    const m = IDENTITY3.m.map((row) => [...row]) as Affine3['m'];
    m[AXIS[normal]][AXIS[normal]] = -1;
    return about(m, origin);
}

const whole = (count: number | null) =>
    count != null && Number.isInteger(count) && count >= 1 && count <= MAX_COPIES ? count : null;

/**
 * A copy node's copies in its own frame, the identity first, each with
 * its index; `null` while a field has no value or a count is not whole.
 */
export function copyMaps(node: CopyInfo): { index: number[]; map: Affine3 }[] | null {
    switch (node.kind) {
        case 'array': {
            let copies = [{ index: [] as number[], map: IDENTITY3 }];
            for (const step of node.steps) {
                const count = whole(num(step.count, NaN));
                const delta = point(step.step);
                if (count == null || !delta) return null;
                copies = copies.flatMap(({ index, map }) =>
                    Array.from({ length: count }, (_, i) => ({
                        index: [...index, i],
                        map: {
                            m: map.m,
                            o: map.o.map((o, k) => o + i * delta[k]) as Vec3
                        }
                    }))
                );
                if (copies.length > MAX_COPIES) return null;
            }
            return copies;
        }
        case 'mirror': {
            const origin = point(node.origin);
            if (!origin) return null;
            return [
                { index: [0], map: IDENTITY3 },
                { index: [1], map: mirror(node.axis, origin) }
            ];
        }
        case 'polar': {
            const origin = point(node.origin);
            const count = whole(num(node.count, NaN));
            if (!origin || count == null) return null;
            const axis = node.axis ?? 'y';
            return Array.from({ length: count }, (_, k) => ({
                index: [k],
                map: turn(axis, origin, (2 * Math.PI * k) / count)
            }));
        }
        case 'symmetric': {
            const origin = point(node.origin);
            if (!origin) return null;
            const axis = node.axis ?? 'y';
            const [n, mirrored] = groupParts(node.group);
            const turns = Array.from({ length: n }, (_, k) =>
                turn(axis, origin, (2 * Math.PI * k) / n)
            );
            const plane = mirror(profileAxes[axis][1], origin);
            const maps = mirrored ? [...turns, ...turns.map((t) => compose3(t, plane))] : turns;
            return maps.map((map, k) => ({ index: [k], map }));
        }
    }
}

export function inverse3(map: Affine3): Affine3 | null {
    const m = map.m;
    const cofactor = (r: number, c: number) => {
        const [r0, r1] = [(r + 1) % 3, (r + 2) % 3];
        const [c0, c1] = [(c + 1) % 3, (c + 2) % 3];
        return m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0];
    };
    const det = m[0][0] * cofactor(0, 0) + m[0][1] * cofactor(0, 1) + m[0][2] * cofactor(0, 2);
    if (!det || !Number.isFinite(det)) return null;
    const inv = [0, 1, 2].map((r) => [0, 1, 2].map((c) => cofactor(c, r) / det)) as Affine3['m'];
    const back = apply3({ m: inv, o: [0, 0, 0] }, map.o);
    return { m: inv, o: back.map((v) => -v) as Vec3 };
}

/** The map of what is in `node` to where it is: its own transform and its holders'. */
export function holderWorld3(details: ProjectDetails, node: number): Affine3 | null {
    let world: Affine3 = IDENTITY3;
    for (const entry of ancestors(details, node)) {
        const map = transform3(entry.transform);
        if (!map) return null;
        world = compose3(map, world);
    }
    return world;
}

/**
 * A copy node's copies as maps of space where the node is, `world` its
 * frame's map; `null` while they have no place.
 */
export function worldCopies(
    node: CopyInfo,
    world: Affine3 | null
): { index: number[]; map: Affine3 }[] | null {
    const maps = copyMaps(node);
    const back = world && inverse3(world);
    if (!maps || !world || !back) return null;
    return maps.map(({ index, map }) => ({
        index,
        map: compose3(world, compose3(map, back))
    }));
}

/** A map of space as the x–z plane's, for 2D projects. */
export const planeMap = (map: Affine3): Affine => ({
    m: [
        [map.m[0][0], map.m[0][2]],
        [map.m[2][0], map.m[2][2]]
    ],
    o: [map.o[0], map.o[2]]
});

/** A copy's name: `name[2]`, or `name[2,3]` in an array. */
export const copyName = (name: string, index: number[]) => `${name}[${index.join(',')}]`;

export const groupLabels: Record<PointGroup, string> = {
    C2: 'C₂',
    C3: 'C₃',
    C4: 'C₄',
    C5: 'C₅',
    C6: 'C₆',
    C7: 'C₇',
    C8: 'C₈',
    C2v: 'C₂ᵥ',
    C3v: 'C₃ᵥ',
    C4v: 'C₄ᵥ',
    C5v: 'C₅ᵥ',
    C6v: 'C₆ᵥ',
    C7v: 'C₇ᵥ',
    C8v: 'C₈ᵥ',
    Cs: 'Cₛ'
};

/**
 * The copy nodes that copy what sits in `parent`, the outermost first:
 * for an `excitation`, those that copy excitations.
 */
export function copiersOf(
    details: ProjectDetails | null | undefined,
    parent: number | string | null | undefined,
    excitation: boolean
): CopyInfo[] {
    if (!details || typeof parent !== 'number') return [];
    return ancestors(details, parent)
        .filter(isCopying)
        .filter((node) => !excitation || node.excitations === 'copy')
        .reverse();
}

/**
 * The name of copy `copy` of what sits in `parent`, as the model gives it:
 * `feed[2]`, or `feed[1][2,0]` inside two copy nodes, numbered over the
 * copy nodes that copy it (those that copy excitations, for an
 * `excitation`), the outermost first and its last index fastest. Not
 * copied, its name; `feed, copy 3` while the copies have no place.
 */
export function copyNumberName(
    details: ProjectDetails | null | undefined,
    name: string,
    parent: number | string | null | undefined,
    copy: number,
    excitation: boolean
): string {
    const fallback = copy ? `${name}, copy ${copy}` : name;
    const around = copiersOf(details, parent, excitation);
    if (!details || !around.length) return fallback;
    const indices = around.map((node) => copyMaps(node)?.map((entry) => entry.index) ?? null);
    if (indices.some((list) => !list?.length)) return fallback;
    let rest = copy;
    const parts: string[] = [];
    for (const list of [...indices].reverse() as number[][][]) {
        parts.unshift(copyName('', list[rest % list.length]));
        rest = Math.floor(rest / list.length);
    }
    return rest ? fallback : name + parts.join('');
}
