<script lang="ts">
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        Direction,
        ExcitationInfo,
        ExcitationKindString,
        Face,
        Polarization
    } from '$lib/generated/editor/models';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { freshName } from '$lib/materials';
    import { toSource, withValue } from '$lib/source';
    import EntityList from './EntityList.svelte';
    import ExprInput from './ExprInput.svelte';
    import OptionalExpr from './OptionalExpr.svelte';
    import TextCell from './TextCell.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const excitations = $derived(details.excitations);
    const excitation = $derived(excitations.find((entry) => entry.id === selectedId()) ?? null);
    let error = $state<string | null>(null);

    const faces: Record<Face, string> = { z_min: 'z min', z_max: 'z max' };
    const directions: Record<Direction, string> = { plus_z: '+z', minus_z: '−z' };
    const polarizations: Record<Polarization, string> = { x: 'Ex', y: 'Ey' };

    function defaults(type: ExcitationKindString['type']): ExcitationKindString {
        if (type === 'port') {
            // The first face and polarization no port uses yet.
            const used = new Set(
                excitations.flatMap((e) =>
                    e.kind.type === 'port' ? [`${e.kind.face} ${e.kind.polarization ?? 'x'}`] : []
                )
            );
            const free = (['x', 'y'] as Polarization[])
                .flatMap((polarization) =>
                    (['z_min', 'z_max'] as Face[]).map((face) => ({ face, polarization }))
                )
                .find(({ face, polarization }) => !used.has(`${face} ${polarization}`));
            return { type, ...(free ?? { face: 'z_min', polarization: 'x' }) };
        }
        return { type, amplitude: '1', direction: 'plus_z', polarization: 'x' };
    }

    function summary(entry: ExcitationInfo): string {
        const kind = entry.kind;
        const signal = details.signals.find((s) => s.id === entry.signal)?.name ?? '?';
        if (kind.type === 'port') {
            return `Port at ${faces[kind.face]}, ${polarizations[kind.polarization ?? 'x']} · ${signal}`;
        }
        return `Plane wave ${directions[kind.direction]}, ${polarizations[kind.polarization]} · ${signal}`;
    }

    async function run(work: () => Promise<unknown>) {
        error = null;
        try {
            await work();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const add = (type: ExcitationKindString['type']) =>
        run(async () => {
            const builtin = details.signals.find((s) => s.builtin) ?? details.signals[0];
            const created = await edits.excitations.create(store, {
                name: freshName(type === 'port' ? 'port' : 'plane wave', excitations),
                signal: builtin.id,
                kind: defaults(type)
            });
            await select(store.id, 'excitations', created);
        });

    /** Sends the kind with the value at `path` replaced. */
    const patchKind = (target: ExcitationInfo, path: string[], value: unknown) =>
        edits.excitations.update(store, target.id, {
            kind: withValue(toSource(target.kind), path, value) as ExcitationKindString
        });

    async function remove(target: ExcitationInfo) {
        const answer = await ask(
            `Delete excitation ‘${target.name}’?`,
            'Setups and S-parameters that name it will report it as missing.',
            [{ label: 'Delete', value: 'delete', tone: 'danger' }]
        );
        if (answer !== 'delete') return;
        await run(async () => {
            await edits.excitations.remove(store, target.id);
            await select(store.id, 'excitations', null);
        });
    }

    const select_ = 'control';
</script>

<div class="flex h-full min-h-0">
    <div class="flex min-h-0 flex-col">
        <EntityList
            title="Excitations"
            items={excitations}
            selected={excitation?.id ?? null}
            select={(id) => select(store.id, 'excitations', id)}
            empty="No excitations: runs have nothing to drive them.">
            {#snippet row(entry)}
                <div class="truncate">{entry.name}</div>
                <div class="text-muted truncate text-xs">{summary(entry)}</div>
            {/snippet}
        </EntityList>
        <div class="border-line flex w-72 gap-2 border-t border-r p-2">
            <button
                type="button"
                class="btn btn-secondary btn-sm flex-1"
                onclick={() => add('port')}>
                + Port
            </button>
            <button
                type="button"
                class="btn btn-secondary btn-sm flex-1"
                onclick={() => add('plane_wave')}>
                + Plane wave
            </button>
        </div>
    </div>

    <div class="min-w-0 flex-1 overflow-auto">
        {#if excitation}
            {@const target = excitation}
            {@const kind = target.kind}
            <div class="grid max-w-2xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            label="Excitation name"
                            value={target.name}
                            commit={(name) =>
                                edits.excitations.update(store, target.id, {
                                    name: name.trim()
                                })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="label">Type</span>
                        <select
                            class={select_}
                            value={kind.type}
                            onchange={(event) =>
                                run(() =>
                                    edits.excitations.update(store, target.id, {
                                        kind: defaults(
                                            event.currentTarget
                                                .value as ExcitationKindString['type']
                                        )
                                    })
                                )}>
                            <option value="port">Port</option>
                            <option value="plane_wave">Plane wave</option>
                        </select>
                    </label>
                    <button type="button" class="btn btn-danger" onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}

                <label class="flex flex-col gap-1">
                    <span class="label">Signal</span>
                    <select
                        class={select_}
                        value={target.signal}
                        onchange={(event) =>
                            run(() =>
                                edits.excitations.update(store, target.id, {
                                    signal: Number(event.currentTarget.value)
                                })
                            )}>
                        {#each details.signals as signal (signal.id)}
                            <option value={signal.id}>{signal.name}</option>
                        {/each}
                    </select>
                </label>

                {#if kind.type === 'port'}
                    <p class="text-muted">
                        A port at a domain face launches a wave into the domain and records the wave
                        that comes back, for S-parameters. It drives and receives only its own
                        polarization: put two ports on one face, Ex and Ey, for both.
                    </p>
                    <div class="grid grid-cols-3 gap-3">
                        <label class="flex flex-col gap-1">
                            <span class="label">Face</span>
                            <select
                                class={select_}
                                value={kind.face}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(target, ['face'], event.currentTarget.value)
                                    )}>
                                {#each Object.entries(faces) as [value, label] (value)}
                                    <option {value}>{label}</option>
                                {/each}
                            </select>
                        </label>
                        <label class="flex flex-col gap-1">
                            <span class="label">Polarization</span>
                            <select
                                class={select_}
                                value={kind.polarization ?? 'x'}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(
                                            target,
                                            ['polarization'],
                                            event.currentTarget.value
                                        )
                                    )}>
                                {#each Object.entries(polarizations) as [value, label] (value)}
                                    <option {value}>{label}</option>
                                {/each}
                            </select>
                        </label>
                        <OptionalExpr
                            label="Reference impedance"
                            unit="Ω"
                            info={kind.reference_impedance}
                            fallback="The port medium's wave impedance"
                            initial="50"
                            commit={(value) => patchKind(target, ['reference_impedance'], value)} />
                    </div>
                {:else}
                    <p class="text-muted">
                        A plane wave enters through the face it travels away from, with the signal
                        scaled to the amplitude.
                    </p>
                    <div class="grid grid-cols-3 gap-3">
                        <label class="flex flex-col gap-1">
                            <span class="label">Direction</span>
                            <select
                                class={select_}
                                value={kind.direction}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(target, ['direction'], event.currentTarget.value)
                                    )}>
                                {#each Object.entries(directions) as [value, label] (value)}
                                    <option {value}>{label}</option>
                                {/each}
                            </select>
                        </label>
                        <label class="flex flex-col gap-1">
                            <span class="label">Polarization</span>
                            <select
                                class={select_}
                                value={kind.polarization}
                                onchange={(event) =>
                                    run(() =>
                                        patchKind(
                                            target,
                                            ['polarization'],
                                            event.currentTarget.value
                                        )
                                    )}>
                                {#each Object.entries(polarizations) as [value, label] (value)}
                                    <option {value}>{label}</option>
                                {/each}
                            </select>
                        </label>
                        <ExprInput
                            label="Amplitude"
                            unit="V/m"
                            info={kind.amplitude}
                            commit={(value) => patchKind(target, ['amplitude'], value)} />
                    </div>
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select an excitation, or add a port or a plane wave.</p>
        {/if}
    </div>
</div>
