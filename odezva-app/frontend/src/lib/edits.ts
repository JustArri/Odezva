/**
 * Every edit the GUI makes to a project, each recorded with how to undo it.
 * An update remembers the entity as it was; a delete recreates it on undo,
 * under a new id that later steps follow.
 */

import * as api from '$lib/generated/editor/api';
import { ok } from '$lib/api/fetch';
import { drawnBoardOf } from '$lib/boards';
import type {
    NodeRef,
    CreateParameter,
    RescaleUnitsSettingQuantities,
    DomainPatch,
    ElementInput,
    ElementPatch,
    CellsString,
    LatticeStepString,
    FootprintString,
    PointString,
    CircuitString,
    ExcitationInput,
    ExcitationKindString,
    ExcitationPatch,
    IntervalString,
    MaterialInput,
    MaterialKindString,
    MaterialPatch,
    NodeInfo,
    NodeInput,
    NodePatch,
    OutputInput,
    OutputKindString,
    OutputPatch,
    ParameterUpdate,
    Mask,
    MaskPatch,
    ProjectDetails,
    SetupInput,
    SetupPatch,
    ShapeString,
    SignalInput,
    SignalKindString,
    SignalPatch,
    SolverSetupString,
    Optimization,
    OptimizationPatch,
    Sweep,
    SweepPatch,
    TableInput,
    TablePatch,
    TransformString,
    Units
} from '$lib/generated/editor/models';
import { grouped, record, rebind, resolve } from '$lib/state/history.svelte';
import { toSource } from '$lib/source';

/** What an edit needs of an open project. */
export type Target = { id: string; details: ProjectDetails | null };

type Entity = { id: number; name: string };

type Ops<I extends Entity, Input, Patch> = {
    noun: string;
    list: (details: ProjectDetails) => I[];

    /** The entity as an input, to recreate it or to patch it back. */
    state: (info: I) => Input & Patch;

    create: (project: string, input: Input) => Promise<number>;
    update: (project: string, id: number, patch: Patch) => Promise<unknown>;
    remove: (project: string, id: number) => Promise<unknown>;
};

function collection<I extends Entity, Input, Patch>(kind: string, ops: Ops<I, Input, Patch>) {
    const find = (target: Target, id: number) =>
        target.details ? ops.list(target.details).find((entry) => entry.id === id) : undefined;

    return {
        async create(target: Target, input: Input): Promise<number> {
            const project = target.id;
            const id = await ops.create(project, input);
            record(project, {
                label: `add ${ops.noun}`,
                undo: () => ops.remove(project, resolve(project, kind, id)),
                redo: async () => rebind(project, kind, id, await ops.create(project, input))
            });
            return id;
        },

        async update(target: Target, id: number, patch: Patch) {
            const project = target.id;
            // Taken first: the change event may arrive before the answer.
            const info = find(target, id);
            const before = info && (ops.state(info) as Patch);
            await ops.update(project, id, patch);
            if (!info) return;
            record(project, {
                label: `edit ${ops.noun} ‘${info.name}’`,
                undo: () => ops.update(project, resolve(project, kind, id), before!),
                redo: () => ops.update(project, resolve(project, kind, id), patch)
            });
        },

        async remove(target: Target, id: number) {
            const project = target.id;
            const info = find(target, id);
            const input = info && (ops.state(info) as Input);
            await ops.remove(project, id);
            if (!info) return;
            record(project, {
                label: `delete ${ops.noun} ‘${info.name}’`,
                undo: async () => rebind(project, kind, id, await ops.create(project, input!)),
                redo: () => ops.remove(project, resolve(project, kind, id))
            });
        }
    };
}

/** The parent as it is now: undo recreates deleted nodes under new ids. */
function withParent<T extends { parent?: number | string | null }>(project: string, request: T): T {
    return typeof request.parent !== 'number'
        ? request
        : { ...request, parent: resolve(project, 'nodes', request.parent) };
}

/** A node's own fields as a request: its kind's, and where it is. */
function nodeFields(info: NodeInfo): NodeInput {
    const common = {
        name: info.name,
        enabled: info.enabled,
        tags: info.tags ?? [],
        transform: toSource(info.transform ?? {}) as TransformString,
        place: info.place ?? null,
        top_level: !!info.top_level,
        parent: info.parent ?? null,
        index: info.index
    };
    // A copy node's excitations are set either way, so that undo sets them back.
    const copies = { excitations: info.excitations ?? 'first' } as const;
    switch (info.kind) {
        case 'group':
            return { ...common, kind: 'group' };
        case 'object':
            return {
                ...common,
                kind: 'object',
                material: info.material ?? null,
                shape: toSource(info.shape) as ShapeString
            };
        case 'boolean':
            return {
                ...common,
                kind: 'boolean',
                material: info.material ?? null,
                operation: info.operation
            };
        case 'offset':
            return {
                ...common,
                kind: 'offset',
                material: info.material ?? null,
                distance: info.distance.expression
            };
        case 'shell':
            return {
                ...common,
                kind: 'shell',
                material: info.material ?? null,
                thickness: info.thickness.expression,
                side: info.side,
                open: [...(info.open ?? [])]
            };
        case 'extrude':
            return {
                ...common,
                kind: 'extrude',
                material: info.material ?? null,
                height: info.height.expression,
                ...(info.taper ? { taper: info.taper.expression } : {})
            };
        case 'revolve':
            return {
                ...common,
                kind: 'revolve',
                material: info.material ?? null,
                axis: info.axis,
                ...(info.origin ? { origin: toSource(info.origin) as PointString } : {}),
                ...(info.start_angle ? { start_angle: info.start_angle.expression } : {}),
                ...(info.end_angle ? { end_angle: info.end_angle.expression } : {})
            };
        case 'loft':
            return {
                ...common,
                kind: 'loft',
                material: info.material ?? null,
                ...(info.twist ? { twist: info.twist.expression } : {}),
                ...(info.origin ? { origin: toSource(info.origin) as PointString } : {})
            };
        case 'array':
            return {
                ...common,
                ...copies,
                kind: 'array',
                steps: toSource(info.steps) as LatticeStepString[],
                cells: info.cells ? (toSource(info.cells) as CellsString) : null
            };
        case 'mirror':
            return {
                ...common,
                ...copies,
                kind: 'mirror',
                axis: info.axis,
                ...(info.origin ? { origin: toSource(info.origin) as PointString } : {})
            };
        case 'polar':
            return {
                ...common,
                ...copies,
                kind: 'polar',
                ...(info.axis ? { axis: info.axis } : {}),
                ...(info.origin ? { origin: toSource(info.origin) as PointString } : {}),
                count: info.count.expression
            };
        case 'symmetric':
            return {
                ...common,
                ...copies,
                kind: 'symmetric',
                group: info.group,
                ...(info.axis ? { axis: info.axis } : {}),
                ...(info.origin ? { origin: toSource(info.origin) as PointString } : {})
            };
        case 'sheet':
            return {
                ...common,
                kind: 'sheet',
                axis: info.axis,
                at: info.at.expression,
                material: info.material,
                profile: toSource(info.profile) as ShapeString,
                ...(info.thickness ? { thickness: info.thickness.expression } : {})
            };
        case 'wire':
            return {
                ...common,
                kind: 'wire',
                material: info.material,
                path: toSource(info.path) as PointString[],
                radius: info.radius.expression,
                ...(info.straight ? { straight: true } : {})
            };
        case 'board':
            return {
                ...common,
                kind: 'board',
                ...(info.source ? { source: info.source } : {}),
                ...(info.outline ? { outline: toSource(info.outline) as ShapeString } : {})
            };
        // A KiCad board's import makes these, and they come back with it; a
        // drawn board's come back as its children.
        case 'board_layer':
            return {
                ...common,
                kind: 'board_layer',
                material: info.material,
                copper: !!info.copper,
                ...(info.thickness ? { thickness: info.thickness.expression } : {})
            };
        case 'board_net':
            return { ...common, kind: 'board_net', net: info.net };
        case 'board_vias':
        case 'board_parts':
            return { ...common, kind: info.kind };
        case 'board_part':
            return {
                ...common,
                kind: 'board_part',
                ...(info.footprint
                    ? { footprint: toSource(info.footprint) as FootprintString }
                    : {})
            };
        case 'copper':
            return {
                ...common,
                kind: 'copper',
                shape: toSource(info.shape) as ShapeString,
                ...(info.start ? { start: info.start } : {}),
                ...(info.end ? { end: info.end } : {})
            };
        case 'via':
            return {
                ...common,
                kind: 'via',
                position: toSource(info.position) as PointString,
                drill: info.drill.expression,
                size: info.size.expression,
                from: info.from,
                to: info.to
            };
        case 'zone':
            return {
                ...common,
                kind: 'zone',
                ...(info.outline ? { outline: toSource(info.outline) as ShapeString } : {}),
                clearance: info.clearance.expression,
                ...(info.connect && info.connect !== 'solid' ? { connect: info.connect } : {}),
                ...(info.spoke_width ? { spoke_width: info.spoke_width.expression } : {}),
                ...(info.thermal_gap ? { thermal_gap: info.thermal_gap.expression } : {}),
                ...(info.min_width ? { min_width: info.min_width.expression } : {})
            };
        case 'via_fence':
            return {
                ...common,
                kind: 'via_fence',
                along: info.along,
                pitch: info.pitch.expression,
                offset: info.offset.expression,
                ...(info.rows && info.rows !== 'both' ? { rows: info.rows } : {}),
                drill: info.drill.expression,
                size: info.size.expression,
                from: info.from,
                to: info.to,
                ...(info.clearance ? { clearance: info.clearance.expression } : {})
            };
        case 'mesh':
            return {
                ...common,
                kind: 'mesh',
                source: info.source,
                material: info.material,
                ...(info.scale ? { scale: info.scale.expression } : {})
            };
    }
}

/** A node and what it holds, to create them again. */
function nodeTree(details: ProjectDetails, info: NodeInfo, depth = 0): NodeInput {
    // A KiCad board makes its children again from its file.
    const children =
        depth > details.geometry.length || (info.kind === 'board' && info.source)
            ? []
            : details.geometry
                  .filter((entry) => entry.parent === info.id)
                  .sort((a, b) => a.index - b.index)
                  .map((child) => {
                      // A child goes where it is listed: no parent or index of its own.
                      const rest: Partial<NodeInput> = nodeTree(details, child, depth + 1);
                      delete rest.parent;
                      delete rest.index;
                      return rest as NodeInput;
                  });
    return { ...nodeFields(info), ...(children.length ? { children } : {}) };
}

/** A patch that sets a node back to `info`. */
function nodePatch(info: NodeInfo, details: ProjectDetails | null): NodePatch {
    const fields: Partial<NodeInput> = nodeFields(info);
    delete fields.kind;
    if (info.kind === 'board') {
        // A board's file changes by re-import only.
        const board = { ...fields } as Partial<Extract<NodeInput, { kind: 'board' }>>;
        delete board.source;
        return board as NodePatch;
    }
    if (info.kind.startsWith('board_') && !(details && drawnBoardOf(details, info))) {
        // Its import names and places it: only these change.
        return {
            enabled: info.enabled,
            tags: info.tags ?? [],
            ...(info.kind === 'board_layer'
                ? { material: info.material, thickness: info.thickness?.expression ?? null }
                : {})
        };
    }
    if (info.kind === 'copper') {
        const copper = fields as Partial<Extract<NodeInput, { kind: 'copper' }>>;
        return { ...copper, start: copper.start ?? null, end: copper.end ?? null } as NodePatch;
    }
    if (info.kind === 'zone') {
        const zone = fields as Partial<Extract<NodeInput, { kind: 'zone' }>>;
        return {
            ...zone,
            outline: zone.outline ?? null,
            connect: zone.connect ?? 'solid',
            spoke_width: zone.spoke_width ?? null,
            thermal_gap: zone.thermal_gap ?? null,
            min_width: zone.min_width ?? null
        } as NodePatch;
    }
    if (info.kind === 'via_fence') {
        const fence = fields as Partial<Extract<NodeInput, { kind: 'via_fence' }>>;
        return {
            ...fence,
            rows: fence.rows ?? 'both',
            clearance: fence.clearance ?? null
        } as NodePatch;
    }
    if (info.kind === 'mesh') {
        // A mesh's triangles change by re-import only.
        const mesh = { ...fields } as Partial<Extract<NodeInput, { kind: 'mesh' }>>;
        delete mesh.source;
        return { ...mesh, scale: mesh.scale ?? null } as NodePatch;
    }
    return fields as NodePatch;
}

/**
 * Edits of the geometry tree: groups, objects and booleans. Deleting a node
 * deletes what it holds; undo brings it all back.
 */
export const nodes = {
    async create(target: Target, input: NodeInput): Promise<number> {
        const project = target.id;
        const id = ok(await api.createNode(project, withParent(project, input))).data.id;
        record(project, {
            label: `add ${input.kind} ‘${input.name}’`,
            undo: () =>
                api.deleteNode(project, resolve(project, 'nodes', id), { with_contents: true }),
            redo: async () =>
                rebind(
                    project,
                    'nodes',
                    id,
                    ok(await api.createNode(project, withParent(project, input))).data.id
                )
        });
        return id;
    },

    async update(target: Target, id: number, patch: NodePatch) {
        const project = target.id;
        // Taken first: the change event may arrive before the answer.
        const info = target.details?.geometry.find((entry) => entry.id === id);
        const before = info && nodePatch(info, target.details);
        ok(await api.updateNode(project, id, withParent(project, patch)));
        if (!info) return;
        record(project, {
            label: `edit ${info.kind} ‘${info.name}’`,
            undo: () =>
                api.updateNode(
                    project,
                    resolve(project, 'nodes', id),
                    withParent(project, before!)
                ),
            redo: () =>
                api.updateNode(project, resolve(project, 'nodes', id), withParent(project, patch))
        });
    },

    async remove(target: Target, id: number) {
        const project = target.id;
        const info = target.details?.geometry.find((entry) => entry.id === id);
        const input = info && target.details && nodeTree(target.details, info);
        ok(await api.deleteNode(project, id, { with_contents: true }));
        if (!info) return;
        record(project, {
            label: `delete ${info.kind} ‘${info.name}’`,
            undo: async () =>
                rebind(
                    project,
                    'nodes',
                    id,
                    ok(await api.createNode(project, withParent(project, input!))).data.id
                ),
            redo: () =>
                api.deleteNode(project, resolve(project, 'nodes', id), { with_contents: true })
        });
    }
};

/** Enables or disables `ids`, as one step to undo. */
export async function setNodesEnabled(target: Target, ids: number[], enabled: boolean) {
    const changing = ids.filter(
        (id) => target.details?.geometry.find((info) => info.id === id)?.enabled !== enabled
    );
    await grouped(
        target.id,
        `${enabled ? 'enable' : 'disable'} ${changing.length} nodes`,
        async () => {
            for (const id of changing) await nodes.update(target, id, { enabled });
        }
    );
}

/** Deletes `ids` and what they hold, as one step to undo; those inside another of them go with it. */
export async function removeNodes(target: Target, ids: number[]) {
    const geometry = target.details?.geometry ?? [];
    const inside = (id: number) => {
        const seen = new Set<number>();
        for (
            let parent = geometry.find((info) => info.id === id)?.parent;
            parent != null && !seen.has(parent);
            parent = geometry.find((info) => info.id === parent)?.parent
        ) {
            if (ids.includes(parent)) return true;
            seen.add(parent);
        }
        return false;
    };
    const top = ids.filter((id) => !inside(id));
    await grouped(target.id, `delete ${top.length} nodes`, async () => {
        for (const id of top) await nodes.remove(target, id);
    });
}

/**
 * Enables or disables the nodes that carry `tag`, and on boards leaves out
 * or keeps the layer or net it names; undone node by node, as it was.
 */
export async function setTagEnabled(target: Target, tag: string, enabled: boolean) {
    const project = target.id;
    const before = new Map((target.details?.geometry ?? []).map((info) => [info.id, info]));
    const changed = ok(await api.setTagEnabled(project, { tag, enabled })).data;
    const was = changed.nodes.flatMap((info) => {
        const old = before.get(info.id);
        return old ? [old] : [];
    });
    const loads = [
        ...changed.elements.map((id) => ['elements', id] as const),
        ...changed.excitations.map((id) => ['excitations', id] as const),
        ...changed.outputs.map((id) => ['outputs', id] as const)
    ];
    if (!was.length && !loads.length) return;
    record(project, {
        label: `${enabled ? 'enable' : 'disable'} tag ‘${tag}’`,
        undo: async () => {
            for (const info of was) {
                const patch: NodePatch = { enabled: info.enabled };
                await api.updateNode(project, resolve(project, 'nodes', info.id), patch);
            }
            // Only those that changed are listed: each was the other way.
            for (const [section, id] of loads) {
                const now = resolve(project, section, id);
                const patch = { enabled: !enabled };
                if (section === 'elements') await api.updateElement(project, now, patch);
                else if (section === 'excitations') await api.updateExcitation(project, now, patch);
                else await api.updateOutput(project, now, patch);
            }
        },
        redo: () => api.setTagEnabled(project, { tag, enabled })
    });
}

/**
 * Where an element, excitation or output sits, in full, so undo puts it
 * back in its node, enabled as it was.
 */
const placingState = (info: {
    parent?: NodeRef | null;
    gap?: boolean;
    enabled?: boolean;
    tags?: string[];
}) => ({
    parent: info.parent ?? null,
    gap: info.gap ?? false,
    enabled: info.enabled ?? true,
    tags: info.tags ?? []
});

export const elements = collection<ProjectDetails['elements'][number], ElementInput, ElementPatch>(
    'elements',
    {
        noun: 'element',
        list: (details) => details.elements,
        state: (info) => ({
            name: info.name,
            position: toSource(info.position) as PointString,
            end: info.end ? (toSource(info.end) as PointString) : null,
            circuit: toSource(info.circuit) as CircuitString,
            ...placingState(info)
        }),
        create: async (project, input) => ok(await api.createElement(project, input)).data.id,
        update: (project, id, patch) => api.updateElement(project, id, patch),
        remove: (project, id) => api.deleteElement(project, id)
    }
);

export const materials = collection<
    ProjectDetails['materials'][number],
    MaterialInput,
    MaterialPatch
>('materials', {
    noun: 'material',
    list: (details) => details.materials,
    // Built-in materials take only a name and a preview color.
    state: (info) =>
        info.builtin
            ? ({ name: info.name, preview_color: toSource(info.preview_color) } as MaterialInput)
            : {
                  name: info.name,
                  preview_color: toSource(info.preview_color),
                  kind: toSource(info.kind) as MaterialKindString
              },
    create: async (project, input) => ok(await api.createMaterial(project, input)).data.id,
    update: (project, id, patch) => api.updateMaterial(project, id, patch),
    remove: (project, id) => api.deleteMaterial(project, id)
});

export const signals = collection<ProjectDetails['signals'][number], SignalInput, SignalPatch>(
    'signals',
    {
        noun: 'signal',
        list: (details) => details.signals,
        state: (info) => ({ name: info.name, kind: toSource(info.kind) as SignalKindString }),
        create: async (project, input) => ok(await api.createSignal(project, input)).data.id,
        update: (project, id, patch) => api.updateSignal(project, id, patch),
        remove: (project, id) => api.deleteSignal(project, id)
    }
);

export const excitations = collection<
    ProjectDetails['excitations'][number],
    ExcitationInput,
    ExcitationPatch
>('excitations', {
    noun: 'excitation',
    list: (details) => details.excitations,
    state: (info) => ({
        name: info.name,
        signal: info.signal,
        kind: toSource(info.kind) as ExcitationKindString,
        ...placingState(info)
    }),
    create: async (project, input) => ok(await api.createExcitation(project, input)).data.id,
    update: (project, id, patch) => api.updateExcitation(project, id, patch),
    remove: (project, id) => api.deleteExcitation(project, id)
});

export const outputs = collection<ProjectDetails['outputs'][number], OutputInput, OutputPatch>(
    'outputs',
    {
        noun: 'output',
        list: (details) => details.outputs,
        state: (info) => ({
            name: info.name,
            kind: toSource(info.kind) as OutputKindString,
            ...placingState(info)
        }),
        create: async (project, input) => ok(await api.createOutput(project, input)).data.id,
        update: (project, id, patch) => api.updateOutput(project, id, patch),
        remove: (project, id) => api.deleteOutput(project, id)
    }
);

export const setups = collection<ProjectDetails['setups'][number], SetupInput, SetupPatch>(
    'setups',
    {
        noun: 'setup',
        list: (details) => details.setups,
        state: (info) => ({ name: info.name, setup: toSource(info.setup) as SolverSetupString }),
        create: async (project, input) => ok(await api.createSetup(project, input)).data.id,
        update: (project, id, patch) => api.updateSetup(project, id, patch),
        remove: (project, id) => api.deleteSetup(project, id)
    }
);

export const sweeps = collection<ProjectDetails['sweeps'][number], Sweep, SweepPatch>('sweeps', {
    noun: 'sweep',
    list: (details) => details.sweeps,
    state: (info) => ({
        name: info.name,
        setup: info.setup,
        parameters: info.parameters,
        combine: info.combine ?? 'all'
    }),
    create: async (project, input) => ok(await api.createSweep(project, input)).data.id,
    update: (project, id, patch) => api.updateSweep(project, id, patch),
    remove: (project, id) => api.deleteSweep(project, id)
});

export const optimizations = collection<
    ProjectDetails['optimizations'][number],
    Optimization,
    OptimizationPatch
>('optimizations', {
    noun: 'optimization',
    list: (details) => details.optimizations,
    state: (info) => ({
        name: info.name,
        setup: info.setup,
        parameters: info.parameters ?? [],
        masks: info.masks ?? [],
        goals: info.goals ?? [],
        algorithm: info.algorithm ?? 'nelder_mead',
        drive: info.drive ?? 'auto',
        batch: info.batch ?? null,
        budget: info.budget ?? 100,
        tolerance: info.tolerance ?? 1e-3,
        verify: info.verify ?? null,
        fixed_mesh: info.fixed_mesh ?? false
    }),
    create: async (project, input) => ok(await api.createOptimization(project, input)).data.id,
    update: (project, id, patch) => api.updateOptimization(project, id, patch),
    remove: (project, id) => api.deleteOptimization(project, id)
});

const parameterOps = collection<
    ProjectDetails['parameters'][number],
    CreateParameter,
    ParameterUpdate
>('parameters', {
    noun: 'parameter',
    list: (details) => details.parameters,
    state: (info) => ({
        name: info.name,
        expression: info.expression,
        description: info.description
    }),
    create: async (project, input) =>
        ok(await api.createParameter(project, input)).data.parameter.id,
    update: (project, id, patch) => api.updateParameter(project, id, patch),
    remove: (project, id) => api.deleteParameter(project, id)
});

export const parameters = {
    ...parameterOps,

    /**
     * Deletes a parameter. With `inline`, one that fields use is deleted
     * too, its value put in their place; undo puts its name back.
     */
    async remove(target: Target, id: number, inline = false) {
        if (!inline) return parameterOps.remove(target, id);
        const project = target.id;
        const info = target.details?.parameters.find((entry) => entry.id === id);
        const remove = async (current: number) =>
            ok(await api.deleteParameter(project, current, { inline: true })).data.inlined ?? [];
        let inlined = await remove(id);
        if (!info) return;
        const input = {
            name: info.name,
            expression: info.expression,
            description: info.description
        };
        record(project, {
            label: `delete parameter ‘${info.name}’`,
            undo: async () => {
                const created = ok(
                    await api.createParameter(project, { ...input, restore: inlined })
                );
                rebind(project, 'parameters', id, created.data.parameter.id);
            },
            redo: async () => {
                inlined = await remove(resolve(project, 'parameters', id));
            }
        });
    }
};

export const masks = collection<ProjectDetails['masks'][number], Mask, MaskPatch>('masks', {
    noun: 'mask',
    list: (details) => details.masks,
    state: (info) => ({
        name: info.name,
        size: info.size,
        levels: info.levels ?? 2,
        symmetry: info.symmetry ?? 'none',
        value: info.value
    }),
    create: async (project, input) => ok(await api.createMask(project, input)).data.id,
    update: (project, id, patch) => api.updateMask(project, id, patch),
    remove: (project, id) => api.deleteMask(project, id)
});

const tableOps = collection<ProjectDetails['tables'][number], TableInput, TablePatch>('tables', {
    noun: 'table',
    list: (details) => details.tables,
    state: (info) => ({
        name: info.name,
        description: info.description,
        columns: info.columns,
        rows: info.rows.map((row) => row.map((cell) => cell.expression))
    }),
    create: async (project, input) => ok(await api.createTable(project, input)).data.id,
    update: (project, id, patch) => api.updateTable(project, id, patch),
    remove: (project, id) => api.deleteTable(project, id)
});

export const tables = {
    ...tableOps,

    /**
     * Changes a table. Undo sends back only what the patch changed, so a
     * column renamed in place is renamed back in its readers too.
     */
    async update(target: Target, id: number, patch: TablePatch) {
        const project = target.id;
        const info = target.details?.tables.find((entry) => entry.id === id);
        await api.updateTable(project, id, patch).then(ok);
        if (!info) return;
        const before: TablePatch = {};
        if (patch.name != null) before.name = info.name;
        if (patch.description != null) before.description = info.description;
        if (patch.columns != null) before.columns = info.columns;
        if (patch.rows != null)
            before.rows = info.rows.map((row) => row.map((cell) => cell.expression));
        record(project, {
            label: `edit table ‘${info.name}’`,
            undo: () => api.updateTable(project, resolve(project, 'tables', id), before).then(ok),
            redo: () => api.updateTable(project, resolve(project, 'tables', id), patch).then(ok)
        });
    }
};

/** Records a change of a project-wide setting, given what to send to set it. */
async function setting<T>(
    target: Target,
    label: string,
    current: T | undefined,
    next: T,
    send: (project: string, value: T) => Promise<unknown>
) {
    const project = target.id;
    // `current` is a copy taken by the caller before sending.
    await send(project, next);
    if (current === undefined) return;
    record(project, {
        label,
        undo: () => send(project, current),
        redo: () => send(project, next)
    });
}

export const updateDomain = (target: Target, patch: DomainPatch) => {
    const domain = target.details?.domain;
    const before: DomainPatch | undefined = domain && {
        background: domain.background,
        boundaries: domain.boundaries,
        padding: toSource(domain.padding)
    };
    return setting(target, 'edit the domain', before, patch, (project, value) =>
        api.updateDomain(project, value)
    );
};

export const setName = (target: Target, name: string) =>
    setting(target, 'rename the project', target.details?.name, name, (project, value) =>
        api.setName(project, value)
    );

export const setUnits = (target: Target, units: Units) =>
    setting(
        target,
        'change the units',
        target.details ? { ...target.details.units } : undefined,
        units,
        (project, value) => api.setUnits(project, value)
    );

/**
 * Changes the units and rewrites every field to keep its value; undone by
 * rescaling back, which restores the text. Returns the setup settings kept
 * as written, since no solver gave their quantity.
 */
export async function rescaleUnits(
    target: Target,
    units: Units,
    settingQuantities: RescaleUnitsSettingQuantities
): Promise<string[]> {
    const project = target.id;
    const before = target.details ? { ...target.details.units } : undefined;
    const send = async (value: Units) =>
        ok(
            await api.rescaleUnits(project, {
                units: value,
                setting_quantities: settingQuantities
            })
        ).data.unscaled;
    const unscaled = await send(units);
    if (before)
        record(project, {
            label: 'rescale the units',
            undo: () => send(before),
            redo: () => send(units)
        });
    return unscaled;
}

export const setFrequenciesOfInterest = (target: Target, range: IntervalString) =>
    setting(
        target,
        'change the frequencies of interest',
        target.details ? toSource(target.details.frequencies_of_interest) : undefined,
        range,
        (project, value) => api.setFrequenciesOfInterest(project, value)
    );
