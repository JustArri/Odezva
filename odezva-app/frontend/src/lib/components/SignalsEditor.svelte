<script lang="ts">
    import * as edits from '$lib/edits';
    import * as api from '$lib/generated/editor/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type {
        ExprInfo,
        SignalInfo,
        SignalKindString,
        SignalPreview
    } from '$lib/generated/editor/models';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { freshName } from '$lib/materials';
    import { toSource, withValue } from '$lib/source';
    import { constant } from '$lib/geometry';
    import { formatNumber, frequencyScale, frequencyUnits, timeScale, timeUnits } from '$lib/units';
    import EntityList from './EntityList.svelte';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';
    import LineChart from './LineChart.svelte';
    import Help from './Help.svelte';

    let { store }: { store: ProjectStore } = $props();

    const details = $derived(store.details!);
    const signals = $derived(details.signals);
    const signal = $derived(signals.find((entry) => entry.id === selectedId()) ?? null);
    const frequency = $derived(frequencyUnits[details.units.frequency]);
    const time = $derived(timeUnits[details.units.time]);
    let error = $state<string | null>(null);

    const users = $derived(
        signal ? details.excitations.filter((e) => e.signal === signal.id).map((e) => e.name) : []
    );

    const types = {
        gaussian: 'Gaussian over the frequencies of interest',
        modulated_gaussian: 'Modulated Gaussian',
        gaussian_pulse: 'Gaussian pulse (from DC)',
        ricker: 'Ricker wavelet',
        tone_burst: 'Tone burst',
        sine: 'Sine with ramps',
        expression: 'Expression of $t'
    } as const;
    type SignalType = keyof typeof types;

    /** What each built-in pulse with parameters is, and its parameters. */
    const pulses: Partial<
        Record<
            SignalType,
            { about: string; fields: { key: string; label: string; unit: 'f' | 't' | '' }[] }
        >
    > = {
        modulated_gaussian: {
            about: 'A Gaussian-modulated cosine covering center ± bandwidth/2, falling to −20 dB at its edges.',
            fields: [
                { key: 'center', label: 'Center', unit: 'f' },
                { key: 'bandwidth', label: 'Bandwidth', unit: 'f' }
            ]
        },
        gaussian_pulse: {
            about: 'A Gaussian pulse without a carrier: its spectrum runs from DC, falling to −20 dB at the maximum frequency. The shortest pulse for a given maximum frequency.',
            fields: [{ key: 'max_frequency', label: 'Maximum frequency', unit: 'f' }]
        },
        ricker: {
            about: 'The second derivative of a Gaussian ("Mexican hat"): one short pulse with no DC, its spectrum peaking at the given frequency and −20 dB at 0.2 and 2.2 times it.',
            fields: [{ key: 'peak', label: 'Peak frequency', unit: 'f' }]
        },
        tone_burst: {
            about: 'A few cycles of a sine under a Hann window: fewer cycles, a shorter pulse and a wider band (±1.65 × frequency / cycles at −20 dB).',
            fields: [
                { key: 'frequency', label: 'Frequency', unit: 'f' },
                { key: 'cycles', label: 'Cycles', unit: '' }
            ]
        },
        sine: {
            about: 'A sine switched on and off smoothly over the ramp time, for a steady state at one frequency. Longer ramps give a narrower band.',
            fields: [
                { key: 'frequency', label: 'Frequency', unit: 'f' },
                { key: 'ramp', label: 'Ramp', unit: 't' },
                { key: 'duration', label: 'Duration', unit: 't' }
            ]
        }
    };

    function defaults(type: SignalType): SignalKindString {
        const range = details.frequencies_of_interest;
        const start = constant(range.start.value) ?? 1;
        const end = constant(range.end.value) ?? 10;
        switch (type) {
            case 'gaussian':
                return { type };
            case 'modulated_gaussian':
                return {
                    type,
                    center: formatNumber((start + end) / 2),
                    bandwidth: formatNumber(end - start)
                };
            case 'gaussian_pulse':
                return { type, max_frequency: formatNumber(end) };
            case 'ricker':
                return { type, peak: formatNumber(end / 2.2) };
            case 'tone_burst':
                return { type, frequency: formatNumber((start + end) / 2), cycles: '5' };
            case 'sine': {
                const center = (start + end) / 2;
                // Periods in the project's time unit.
                const period =
                    1 /
                    (center * frequencyScale[details.units.frequency]) /
                    timeScale[details.units.time];
                return {
                    type,
                    frequency: formatNumber(center),
                    ramp: formatNumber(Number((5 * period).toPrecision(2))),
                    duration: formatNumber(Number((30 * period).toPrecision(2)))
                };
            }
            case 'expression':
                return { type, waveform: 'sin(2 * PI * 1 * $t)', duration: '10' };
        }
    }

    function summary(entry: SignalInfo): string {
        const kind = entry.kind;
        switch (kind.type) {
            case 'gaussian':
                return 'Gaussian · frequencies of interest';
            case 'modulated_gaussian':
                return `Gaussian · ${kind.center.expression} ± ${kind.bandwidth.expression}/2 ${frequency}`;
            case 'gaussian_pulse':
                return `Gaussian pulse · up to ${kind.max_frequency.expression} ${frequency}`;
            case 'ricker':
                return `Ricker · peak ${kind.peak.expression} ${frequency}`;
            case 'tone_burst':
                return `Tone burst · ${kind.cycles.expression} cycles of ${kind.frequency.expression} ${frequency}`;
            case 'sine':
                return `Sine · ${kind.frequency.expression} ${frequency} for ${kind.duration.expression} ${time}`;
            case 'expression':
                return `${kind.waveform.expression} · ${kind.duration.expression} ${time}`;
        }
    }

    async function run(work: () => Promise<unknown>) {
        error = null;
        try {
            await work();
        } catch (failure) {
            error = errorMessage(failure);
        }
    }

    const add = () =>
        run(async () => {
            const created = await edits.signals.create(store, {
                name: freshName('signal', signals),
                kind: defaults('modulated_gaussian')
            });
            await select(store.id, 'signals', created);
        });

    const patchKind = (target: SignalInfo, key: string, expression: string) =>
        edits.signals.update(store, target.id, {
            kind: withValue(toSource(target.kind), [key], expression) as SignalKindString
        });

    async function remove(target: SignalInfo) {
        await run(async () => {
            await edits.signals.remove(store, target.id);
            await select(store.id, 'signals', null);
        });
    }

    // The preview follows the signal, the band and the units.
    let preview = $state<SignalPreview | null>(null);
    let previewError = $state<string | null>(null);
    const previewKey = $derived(
        signal
            ? JSON.stringify([
                  signal.id,
                  signal.kind,
                  details.frequencies_of_interest,
                  details.units
              ])
            : null
    );
    $effect(() => {
        const key = previewKey;
        const target = signal;
        if (!key || !target) return;
        let current = true;
        api.signalPreview(store.id, target.id, { points: 600 })
            .then((response) => {
                if (!current) return;
                preview = ok(response).data;
                previewError = null;
            })
            .catch((failure) => {
                if (!current) return;
                preview = null;
                previewError = errorMessage(failure);
            });
        return () => {
            current = false;
        };
    });

    const band = $derived.by(() => {
        const start = constant(details.frequencies_of_interest.start.value);
        const end = constant(details.frequencies_of_interest.end.value);
        return start != null && end != null ? { start, end } : null;
    });
</script>

<div class="flex h-full min-h-0">
    <EntityList
        title="Signals"
        items={signals}
        selected={signal?.id ?? null}
        select={(id) => select(store.id, 'signals', id)}
        remove={signal && !signal.builtin && !users.length ? remove : undefined}
        {add}
        addLabel="New">
        {#snippet row(entry)}
            <div class="flex items-center gap-2">
                <span class="truncate">{entry.name}</span>
                {#if entry.builtin}
                    <span class="text-faint ml-auto text-[10px] tracking-wide uppercase">
                        built-in
                    </span>
                {/if}
            </div>
            <div class="text-muted truncate text-xs">{summary(entry)}</div>
        {/snippet}
    </EntityList>

    <div class="min-w-0 flex-1 overflow-auto">
        {#if signal}
            {@const target = signal}
            {@const kind = target.kind}
            <div class="grid max-w-4xl gap-5 p-5">
                <div class="flex flex-wrap items-end gap-3">
                    <div class="flex min-w-48 flex-1 flex-col gap-1">
                        <span class="label">Name</span>
                        <TextCell
                            boxed
                            label="Signal name"
                            value={target.name}
                            commit={(name) =>
                                edits.signals.update(store, target.id, { name: name.trim() })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="label flex items-center gap-1">
                            Type
                            <Help title={types[kind.type]}>
                                {#if kind.type === 'gaussian'}
                                    <p>
                                        A Gaussian pulse whose spectrum covers the project's
                                        frequencies of interest, falling to −20 dB at its ends. It
                                        follows them when they change.
                                    </p>
                                    {#if target.builtin}
                                        <p>The built-in signal is always this kind.</p>
                                    {/if}
                                {:else if kind.type === 'expression'}
                                    <p>
                                        Any expression of <code>$t</code>
                                        (in {time}), zero after the duration.
                                    </p>
                                    <p>Signals are unit-free: excitations scale them.</p>
                                {:else}
                                    <p>{pulses[kind.type]!.about}</p>
                                {/if}
                            </Help>
                        </span>
                        <select
                            class="control"
                            disabled={target.builtin}
                            value={kind.type}
                            onchange={(event) =>
                                run(() =>
                                    edits.signals.update(store, target.id, {
                                        kind: defaults(event.currentTarget.value as SignalType)
                                    })
                                )}>
                            {#each Object.entries(types) as [value, label] (value)}
                                <option {value}>{label}</option>
                            {/each}
                        </select>
                    </label>
                    <button
                        type="button"
                        class="btn btn-danger"
                        disabled={target.builtin || users.length > 0}
                        title={target.builtin
                            ? 'The built-in signal cannot be deleted'
                            : users.length
                              ? `Used by ${users.join(', ')}`
                              : undefined}
                        onclick={() => remove(target)}>
                        Delete
                    </button>
                </div>
                {#if error}
                    <p class="text-danger text-xs">{error}</p>
                {/if}

                {#if kind.type !== 'gaussian' && kind.type !== 'expression'}
                    {@const pulse = pulses[kind.type]!}
                    {@const values = kind as unknown as Record<string, ExprInfo>}
                    <div class="grid grid-cols-3 gap-3">
                        {#each pulse.fields as field (field.key)}
                            <ExprInput
                                label={field.label}
                                unit={field.unit === 'f'
                                    ? frequency
                                    : field.unit === 't'
                                      ? time
                                      : undefined}
                                info={values[field.key]}
                                commit={(value) => patchKind(target, field.key, value)} />
                        {/each}
                    </div>
                {:else if kind.type === 'expression'}
                    <div class="grid grid-cols-[1fr_12rem] gap-3">
                        <ExprInput
                            label="Waveform"
                            info={kind.waveform}
                            commit={(value) => patchKind(target, 'waveform', value)} />
                        <ExprInput
                            label="Duration"
                            unit={time}
                            info={kind.duration}
                            commit={(value) => patchKind(target, 'duration', value)} />
                    </div>
                {/if}

                <section class="grid gap-2">
                    <h3 class="eyebrow">Preview</h3>
                    {#if previewError}
                        <p class="text-warn text-xs">{previewError}</p>
                    {:else if preview}
                        <div class="grid gap-4 lg:grid-cols-2">
                            <LineChart
                                xs={preview.times}
                                ys={preview.values}
                                xLabel="t / {time}"
                                yLabel="amplitude" />
                            <LineChart
                                xs={preview.frequencies}
                                ys={preview.spectrum_db}
                                xLabel="f / {frequency}"
                                yLabel="|S(f)| / dB"
                                yMin={-80}
                                yMax={0}
                                {band} />
                        </div>
                        <p class="text-faint text-xs">
                            The shaded band is the project's frequencies of interest.
                        </p>
                    {:else}
                        <p class="text-muted text-xs">Loading…</p>
                    {/if}
                </section>

                {#if users.length}
                    <p class="text-muted text-xs">Used by {users.join(', ')}.</p>
                {/if}
            </div>
        {:else}
            <p class="text-muted p-5">Select a signal, or create one.</p>
        {/if}
    </div>
</div>
