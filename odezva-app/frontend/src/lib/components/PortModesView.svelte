<script lang="ts">
    import { errorMessage } from '$lib/api/fetch';
    import * as edits from '$lib/edits';
    import type {
        ExcitationKindString,
        ModeString,
        SetupId,
        System
    } from '$lib/generated/editor/models';
    import type { DiagnosticResultArray } from '$lib/generated/runtime/models';
    import { faces, systems } from '$lib/excitations';
    import { portModesSetup } from '$lib/state/jobs.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { toSource } from '$lib/source';
    import { formatNumber, frequencyScale, frequencyUnits, lengthScale } from '$lib/units';

    let {
        store,
        setup,
        changed
    }: {
        store: ProjectStore;
        setup: SetupId;
        /** Anything whose change makes shown modes stale. */
        changed: unknown;
    } = $props();

    const details = $derived(store.details!);
    const ports = $derived(details.excitations.filter((e) => e.kind.type === 'waveguide_port'));

    let survey = $state<DiagnosticResultArray | null>(null);
    let error = $state<string | null>(null);
    let busy = $state(false);
    /** The mode whose fields are drawn: port, system, index. */
    let picked = $state<{ port: number; system: System; index: number } | null>(null);

    $effect(() => {
        void setup;
        void JSON.stringify(changed);
        void store.model?.revision;
        survey = null;
        error = null;
        picked = null;
    });

    async function solve() {
        busy = true;
        error = null;
        try {
            survey = await portModesSetup(store.id, setup);
        } catch (caught) {
            survey = null;
            error = errorMessage(caught);
        } finally {
            busy = false;
        }
    }

    function values(name: string): number[] {
        const array = survey?.arrays[name];
        return array && array.dtype === 'real' ? (array.values as number[]) : [];
    }

    /** A port's modes of one system: number, n_eff (0 when it does not propagate), cutoff. */
    function rows(port: number, system: System) {
        const tag = `${port}.${system}`;
        const n = values(`${tag}.n_eff`);
        const cutoff = values(`${tag}.cutoff`);
        return n.map((n_eff, index) => ({ number: index + 1, n_eff, cutoff: cutoff[index] }));
    }

    const frequency = $derived.by(() => {
        const value = survey?.values['mode_frequency'];
        if (value == null || typeof value === 'string') return '';
        const unit = details.units.frequency;
        return `${formatNumber(value.value / frequencyScale[unit])} ${frequencyUnits[unit]}`;
    });

    function cutoffText(hertz: number): string {
        if (!hertz) return 'none';
        const unit = details.units.frequency;
        return `${formatNumber(hertz / frequencyScale[unit])} ${frequencyUnits[unit]}`;
    }

    function listed(port: number, system: System, number: number): boolean {
        const kind = details.excitations.find((e) => e.id === port)?.kind;
        if (kind?.type !== 'waveguide_port') return false;
        return kind.modes.some(
            (mode) => mode.type === 'eigenmode' && mode.system === system && mode.number === number
        );
    }

    async function add(port: number, system: System, number: number) {
        const excitation = details.excitations.find((e) => e.id === port);
        if (excitation?.kind.type !== 'waveguide_port') return;
        const kind = toSource(excitation.kind) as ExcitationKindString & {
            type: 'waveguide_port';
        };
        const mode: ModeString = { type: 'eigenmode', system, number };
        error = null;
        try {
            await edits.excitations.update(store, port, {
                kind: { ...kind, modes: [...kind.modes, mode] }
            });
        } catch (caught) {
            error = errorMessage(caught);
        }
    }

    /** The picked mode's E along the line, as an SVG path in a 0–1 box. */
    const plot = $derived.by(() => {
        if (!picked) return null;
        const tag = `${picked.port}.${picked.system}`;
        const positions = values(`${tag}.position`);
        const all = values(`${tag}.e`);
        const n = positions.length;
        const e = all.slice(picked.index * n, picked.index * n + n);
        if (!n || e.length !== n) return null;
        const peak = Math.max(...e.map(Math.abs)) || 1;
        const [x0, x1] = [positions[0], positions[n - 1]];
        const span = x1 - x0 || 1;
        const path = e
            .map((value, k) => {
                const x = (positions[k] - x0) / span;
                const y = 0.5 - (0.45 * value) / peak;
                return `${k ? 'L' : 'M'}${(x * 100).toFixed(2)},${(y * 40).toFixed(2)}`;
            })
            .join(' ');
        const scale = lengthScale[details.units.length];
        return {
            path,
            from: formatNumber(x0 / scale),
            to: formatNumber(x1 / scale),
            label: `${systems[picked.system]} ${picked.index + 1}`
        };
    });
</script>

<div class="border-line grid gap-2 rounded-md border p-3">
    <div class="flex items-center gap-2">
        <button
            type="button"
            class="btn btn-secondary"
            disabled={busy || !ports.length}
            onclick={solve}>
            {busy ? 'Solving…' : 'Solve port modes'}
        </button>
        <span class="text-muted text-xs">
            {ports.length
                ? 'Each port’s first modes along its face, as a run would solve them, to pick the modes it lists.'
                : 'The project has no waveguide ports.'}
        </span>
    </div>
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
    {#if survey}
        <p class="text-muted text-xs">
            At the mode frequency, {frequency}. Modes without an effective index do not propagate
            there; those below the cladding’s index belong to the walls the port puts at its ends.
        </p>
        {#each ports as port (port.id)}
            {#if port.kind.type === 'waveguide_port'}
                <section class="grid gap-1">
                    <h4 class="font-semibold">{port.name} · {faces[port.kind.face]}</h4>
                    <div class="grid grid-cols-2 gap-3">
                        {#each Object.entries(systems) as [system, label] (system)}
                            {@const own = system as System}
                            <table class="text-xs tabular-nums">
                                <thead>
                                    <tr class="text-muted">
                                        <th class="text-left font-normal">{label}</th>
                                        <th class="text-right font-normal">n_eff</th>
                                        <th class="text-right font-normal">Cutoff</th>
                                        <th></th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {#each rows(port.id, own) as row (row.number)}
                                        <tr
                                            class={picked?.port === port.id &&
                                            picked.system === own &&
                                            picked.index === row.number - 1
                                                ? 'bg-accent/10'
                                                : ''}>
                                            <td>
                                                <button
                                                    type="button"
                                                    class="hover:underline"
                                                    disabled={!row.n_eff}
                                                    onclick={() =>
                                                        (picked = {
                                                            port: port.id,
                                                            system: own,
                                                            index: row.number - 1
                                                        })}>
                                                    {row.number}
                                                </button>
                                            </td>
                                            <td class="text-right">
                                                {row.n_eff ? row.n_eff.toFixed(4) : '–'}
                                            </td>
                                            <td class="text-right">{cutoffText(row.cutoff)}</td>
                                            <td class="text-right">
                                                {#if listed(port.id, own, row.number)}
                                                    <span class="text-muted">listed</span>
                                                {:else if row.n_eff}
                                                    <button
                                                        type="button"
                                                        class="text-accent hover:underline"
                                                        onclick={() =>
                                                            add(port.id, own, row.number)}>
                                                        + add
                                                    </button>
                                                {/if}
                                            </td>
                                        </tr>
                                    {/each}
                                </tbody>
                            </table>
                        {/each}
                    </div>
                </section>
            {/if}
        {/each}
        {#if plot}
            <figure class="grid gap-1">
                <svg viewBox="0 0 100 40" class="h-28 w-full" preserveAspectRatio="none">
                    <line x1="0" y1="20" x2="100" y2="20" class="stroke-line" stroke-width="0.3" />
                    <path
                        d={plot.path}
                        fill="none"
                        class="stroke-accent"
                        stroke-width="1.2"
                        vector-effect="non-scaling-stroke" />
                </svg>
                <figcaption class="text-muted flex justify-between text-xs">
                    <span>{plot.from}</span>
                    <span>E along the face, {plot.label}</span>
                    <span>{plot.to}</span>
                </figcaption>
            </figure>
        {/if}
    {/if}
</div>
