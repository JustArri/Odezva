<script lang="ts">
    import Help from './Help.svelte';
    import { errorMessage } from '$lib/api/fetch';
    import * as edits from '$lib/edits';
    import type {
        ExcitationKindString,
        ModeString,
        SetupId,
        System
    } from '$lib/generated/editor/models';
    import type { DiagnosticResultArray } from '$lib/generated/runtime/models';
    import { faces, modeText, systems } from '$lib/excitations';
    import FieldMap from './FieldMap.svelte';
    import { portModesSetup } from '$lib/state/jobs.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { toSource } from '$lib/source';
    import { formatNumber, frequencyScale, frequencyUnits, lengthScale, unitOf } from '$lib/units';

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
    /** 3D ports have one list of modes, each with E across the face. */
    const three = $derived(details.domain.dimension === 'three');
    const ports = $derived(details.excitations.filter((e) => e.kind.type === 'waveguide_port'));

    let survey = $state<DiagnosticResultArray | null>(null);
    let error = $state<string | null>(null);
    let busy = $state(false);
    /** The mode whose fields are drawn: port, system, index. */
    let picked = $state<{ port: number; system: System | null; index: number } | null>(null);

    $effect(() => {
        void setup;
        void JSON.stringify(changed);
        void store.model?.revision;
        survey = null;
        error = null;
        // An answer still on its way is for what was before.
        request++;
        busy = false;
        picked = null;
    });

    let request = 0;

    async function solve() {
        const mine = ++request;
        busy = true;
        error = null;
        try {
            const answer = await portModesSetup(store.id, setup);
            if (mine === request) survey = answer;
        } catch (caught) {
            if (mine !== request) return;
            survey = null;
            error = errorMessage(caught);
        } finally {
            if (mine === request) busy = false;
        }
    }

    function values(name: string): number[] {
        const array = survey?.arrays[name];
        return array && array.dtype === 'real' ? (array.values as number[]) : [];
    }

    /** A port's modes of one system (none in 3D): number, n_eff (0 when it does not propagate), cutoff. */
    function rows(port: number, system: System | null) {
        const tag = system ? `${port}.${system}` : `${port}`;
        const n = values(`${tag}.n_eff`);
        const cutoff = values(`${tag}.cutoff`);
        return n.map((n_eff, index) => ({ number: index + 1, n_eff, cutoff: cutoff[index] }));
    }

    /** A port's listed modes with a path or loop: their voltage, current and line
     * impedance at the mode frequency, in the project's units, as texts. */
    function lines(port: number) {
        const kind = details.excitations.find((e) => e.id === port)?.kind;
        if (kind?.type !== 'waveguide_port') return [];
        const number = (key: string) => {
            const value = survey?.values[key];
            return value == null || typeof value === 'string' ? null : value.value;
        };
        const text = (value: number | null, key: 'voltage' | 'current' | 'resistance') => {
            if (value == null) return null;
            const unit = unitOf(details.units, key);
            return `${formatNumber(Number((value / unit.scale).toPrecision(5)))} ${unit.symbol}`;
        };
        return kind.modes.flatMap((mode, index) => {
            const z = number(`${port}.${index}.line_impedance`);
            if (z == null) return [];
            return [
                {
                    index,
                    label: modeText(mode),
                    voltage: text(number(`${port}.${index}.voltage`), 'voltage'),
                    current: text(number(`${port}.${index}.current`), 'current'),
                    impedance: Number.isFinite(z) ? text(z, 'resistance') : 'none'
                }
            ];
        });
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

    function listed(port: number, system: System | null, number: number): boolean {
        const kind = details.excitations.find((e) => e.id === port)?.kind;
        if (kind?.type !== 'waveguide_port') return false;
        return kind.modes.some(
            (mode) =>
                mode.type === 'eigenmode' &&
                (mode.system ?? null) === system &&
                mode.number === number
        );
    }

    async function add(port: number, system: System | null, number: number) {
        const excitation = details.excitations.find((e) => e.id === port);
        if (excitation?.kind.type !== 'waveguide_port') return;
        const kind = toSource(excitation.kind) as ExcitationKindString & {
            type: 'waveguide_port';
        };
        const mode: ModeString = system
            ? { type: 'eigenmode', system, number }
            : { type: 'eigenmode', number };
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
        if (!picked || !picked.system) return null;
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

    /** The picked 3D mode's |E_t| across its port's plane, in display units. */
    const map = $derived.by(() => {
        if (!picked || picked.system) return null;
        const key = `${picked.port}`;
        const scale = lengthScale[details.units.length];
        const u = values(`${key}.u`).map((p) => p / scale);
        const v = values(`${key}.v`).map((p) => p / scale);
        const n = u.length * v.length;
        const at = picked.index * n;
        const eu = values(`${key}.e_u`).slice(at, at + n);
        const ev = values(`${key}.e_v`).slice(at, at + n);
        if (!n || eu.length !== n || ev.length !== n) return null;
        const magnitude = Float64Array.from(eu, (e, k) => Math.hypot(e, ev[k]));
        const axes = survey?.values[`${key}.axes`];
        const [a, b] = typeof axes === 'string' ? [...axes] : ['u', 'v'];
        return {
            u,
            v,
            magnitude,
            axes: [a, b] as [string, string],
            label: `mode ${picked.index + 1}`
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
        <div class="text-muted flex items-center gap-1 text-xs">
            At the mode frequency, {frequency}.
            <Help title="Port modes">
                <p>
                    Modes without an effective index do not propagate at the mode frequency{three
                        ? '.'
                        : '; those below the cladding’s index belong to the walls the port puts at its ends.'}
                </p>
                {#if three}
                    <p>Pick a mode’s number to see its E across the port’s plane.</p>
                {/if}
            </Help>
        </div>
        {#each ports as port (port.id)}
            {#if port.kind.type === 'waveguide_port'}
                <section class="grid gap-1">
                    <h4 class="font-semibold">{port.name} · {faces[port.kind.face]}</h4>
                    <div class={three ? 'grid gap-3' : 'grid grid-cols-2 gap-3'}>
                        {#each three ? [[null, 'Mode']] : Object.entries(systems) as [system, label] (system)}
                            {@const own = system as System | null}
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
                    {#each lines(port.id) as line (line.index)}
                        <p class="text-xs tabular-nums">
                            <span class="text-muted">
                                Listed mode {line.index + 1}, {line.label}:
                            </span>
                            Z {line.impedance}{line.voltage
                                ? `, V ${line.voltage}`
                                : ''}{line.current ? `, I ${line.current}` : ''}
                            <span class="text-muted">
                                of unit power{three ? '' : ' per meter of y'}
                            </span>
                        </p>
                    {/each}
                </section>
            {/if}
        {/each}
        {#if map}
            <figure class="grid gap-1">
                <FieldMap
                    x={map.u}
                    z={map.v}
                    values={map.magnitude}
                    diverging={false}
                    lengthUnit={details.units.length}
                    valueName="|E_t|"
                    valueUnit="V/m"
                    axes={map.axes}
                    maxHeight={320} />
                <figcaption class="text-muted text-xs">
                    E across the port's plane, {map.label}, of unit power
                </figcaption>
            </figure>
        {/if}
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
