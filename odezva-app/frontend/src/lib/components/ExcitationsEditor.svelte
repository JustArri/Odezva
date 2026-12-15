<script lang="ts">
    import * as edits from '$lib/edits';
    import { errorMessage } from '$lib/api/fetch';
    import type {
        ExcitationInfo,
        ExcitationKindString,
        Face,
        ModeString
    } from '$lib/generated/editor/models';
    import { angleText, faces, fieldText, waveFace, waveField } from '$lib/excitations';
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

    const tem = (angle: string): ModeString => ({ type: 'tem', polarization: { angle } });

    function defaults(type: ExcitationKindString['type']): ExcitationKindString {
        if (type === 'port') {
            // The first face no port uses yet.
            const used = new Set(
                excitations.flatMap((e) => (e.kind.type === 'port' ? [e.kind.face] : []))
            );
            const face = (['z_min', 'z_max'] as Face[]).find((face) => !used.has(face)) ?? 'z_min';
            return { type, face, modes: [tem('0')] };
        }
        return {
            type,
            direction: { theta: '0', phi: '0' },
            polarization: { angle: '0' },
            amplitude: '1'
        };
    }

    function summary(entry: ExcitationInfo): string {
        const kind = entry.kind;
        const signal = details.signals.find((s) => s.id === entry.signal)?.name ?? '?';
        if (kind.type === 'port') {
            const modes = kind.modes.map((mode) => angleText(mode.polarization.angle));
            return `Port at ${faces[kind.face]}, ${modes.join(' and ')} · ${signal}`;
        }
        const field = waveField(kind);
        const along = waveFace(kind) === 'z_min' ? '+z' : '−z';
        return `Plane wave ${along}${field ? `, ${fieldText(field)}` : ''} · ${signal}`;
    }

    /** A new mode perpendicular to the port's first, or 90° when it has no value. */
    function nextMode(target: ExcitationInfo): ModeString {
        if (target.kind.type !== 'port') return tem('90');
        const first = target.kind.modes[0]?.polarization.angle.value;
        const angle = first?.kind === 'value' ? first.value + 90 : 90;
        return tem(String(Number(angle.toFixed(9))));
    }

    function addMode(target: ExcitationInfo) {
        if (target.kind.type !== 'port') return;
        const modes = toSource(target.kind).modes;
        return run(() => patchKind(target, ['modes'], [...modes, nextMode(target)]));
    }

    function removeMode(target: ExcitationInfo, index: number) {
        if (target.kind.type !== 'port') return;
        const modes = toSource(target.kind).modes.filter((_, i) => i !== index);
        return run(() => patchKind(target, ['modes'], modes));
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
                        that comes back, for S-parameters. Each mode is driven in a run of its own
                        and has its own row and column in the S-matrix; in 1D a mode is a TEM wave
                        whose E points at the polarization angle from x towards y. Modes on one face
                        must be perpendicular.
                    </p>
                    <div class="grid grid-cols-2 gap-3">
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
                        <OptionalExpr
                            label="Reference impedance"
                            unit="Ω"
                            info={kind.reference_impedance}
                            fallback="The port medium's wave impedance"
                            initial="50"
                            commit={(value) => patchKind(target, ['reference_impedance'], value)} />
                    </div>
                    <section class="grid gap-2">
                        <div class="flex items-center justify-between">
                            <h3 class="font-semibold">Modes</h3>
                            <button
                                type="button"
                                class="btn btn-secondary btn-sm"
                                onclick={() => addMode(target)}>
                                + Mode
                            </button>
                        </div>
                        {#each kind.modes as mode, index (index)}
                            <div class="flex items-end gap-3">
                                <span class="text-muted w-16 pb-2">Mode {index + 1}</span>
                                <div class="flex-1">
                                    <ExprInput
                                        label="TEM, polarization angle"
                                        unit="°"
                                        info={mode.polarization.angle}
                                        commit={(value) =>
                                            patchKind(
                                                target,
                                                ['modes', String(index), 'polarization', 'angle'],
                                                value
                                            )} />
                                </div>
                                <button
                                    type="button"
                                    class="btn btn-secondary"
                                    disabled={kind.modes.length === 1}
                                    title={kind.modes.length === 1
                                        ? 'A port needs at least one mode'
                                        : undefined}
                                    onclick={() => removeMode(target, index)}>
                                    Remove
                                </button>
                            </div>
                        {/each}
                    </section>
                {:else}
                    {@const field = waveField(kind)}
                    <p class="text-muted">
                        A plane wave enters through the face it travels away from, with the signal
                        scaled to the amplitude. θ is measured from +z and φ from +x; ψ turns E from
                        θ̂ towards φ̂. In 1D, θ is 0 (along +z) or 180 (along −z).
                    </p>
                    <div class="grid grid-cols-2 gap-3">
                        <ExprInput
                            label="Direction θ"
                            unit="°"
                            info={kind.direction.theta}
                            commit={(value) => patchKind(target, ['direction', 'theta'], value)} />
                        <ExprInput
                            label="Direction φ"
                            unit="°"
                            info={kind.direction.phi}
                            commit={(value) => patchKind(target, ['direction', 'phi'], value)} />
                        <ExprInput
                            label="Polarization ψ"
                            unit="°"
                            info={kind.polarization.angle}
                            commit={(value) =>
                                patchKind(target, ['polarization', 'angle'], value)} />
                        <ExprInput
                            label="Amplitude"
                            unit="V/m"
                            info={kind.amplitude}
                            commit={(value) => patchKind(target, ['amplitude'], value)} />
                    </div>
                    {#if field}
                        <p class="text-muted text-xs tabular-nums">
                            E points along ({field
                                .map((value) => Number(value.toFixed(4)))
                                .join(', ')}).
                        </p>
                    {/if}
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select an excitation, or add a port or a plane wave.</p>
        {/if}
    </div>
</div>
