<script lang="ts">
    import * as api from '$lib/generated/api';
    import { errorMessage, ok } from '$lib/api/fetch';
    import type { SignalInfo, SignalKindString, SignalPreview } from '$lib/generated/models';
    import { ask } from '$lib/state/dialog.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import { select, selectedId } from '$lib/selection';
    import { freshName } from '$lib/materials';
    import { toSource, withValue } from '$lib/source';
    import { constant } from '$lib/geometry';
    import { formatNumber, frequencyUnits, timeUnits } from '$lib/units';
    import EntityList from './EntityList.svelte';
    import ExprInput from './ExprInput.svelte';
    import TextCell from './TextCell.svelte';
    import LineChart from './LineChart.svelte';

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
        gaussian: 'Gaussian over the frequency range',
        modulated_gaussian: 'Modulated Gaussian',
        expression: 'Expression of $t'
    } as const;
    type SignalType = keyof typeof types;

    function defaults(type: SignalType): SignalKindString {
        const range = details.frequency_range;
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
            case 'expression':
                return { type, waveform: 'sin(2 * PI * 1 * $t)', duration: '10' };
        }
    }

    function summary(entry: SignalInfo): string {
        const kind = entry.kind;
        switch (kind.type) {
            case 'gaussian':
                return 'Gaussian · frequency range';
            case 'modulated_gaussian':
                return `Gaussian · ${kind.center.expression} ± ${kind.bandwidth.expression}/2 ${frequency}`;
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
            const created = ok(
                await api.createSignal(store.id, {
                    name: freshName('signal', signals),
                    kind: defaults('modulated_gaussian')
                })
            );
            await select(store.id, 'signals', created.data.id);
        });

    const patchKind = (target: SignalInfo, key: string, expression: string) =>
        api.updateSignal(store.id, target.id, {
            kind: withValue(toSource(target.kind), [key], expression) as SignalKindString
        });

    async function remove(target: SignalInfo) {
        const answer = await ask(`Delete signal ‘${target.name}’?`, 'This cannot be undone.', [
            { label: 'Delete', value: 'delete', tone: 'danger' }
        ]);
        if (answer !== 'delete') return;
        await run(async () => {
            await api.deleteSignal(store.id, target.id);
            await select(store.id, 'signals', null);
        });
    }

    // The preview follows the signal, the band and the units.
    let preview = $state<SignalPreview | null>(null);
    let previewError = $state<string | null>(null);
    const previewKey = $derived(
        signal
            ? JSON.stringify([signal.id, signal.kind, details.frequency_range, details.units])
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
        const start = constant(details.frequency_range.start.value);
        const end = constant(details.frequency_range.end.value);
        return start != null && end != null ? { start, end } : null;
    });
</script>

<div class="flex h-full min-h-0">
    <EntityList
        title="Signals"
        items={signals}
        selected={signal?.id ?? null}
        select={(id) => select(store.id, 'signals', id)}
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
                <div class="flex items-end gap-3">
                    <div class="flex flex-1 flex-col gap-1">
                        <span class="text-muted text-xs">Name</span>
                        <TextCell
                            boxed
                            label="Signal name"
                            value={target.name}
                            commit={(name) =>
                                api.updateSignal(store.id, target.id, { name: name.trim() })} />
                    </div>
                    <label class="flex flex-col gap-1">
                        <span class="text-muted text-xs">Type</span>
                        <select
                            class="border-line bg-raised focus:border-accent rounded border px-2 py-1 outline-none disabled:opacity-60"
                            disabled={target.builtin}
                            value={kind.type}
                            onchange={(event) =>
                                run(() =>
                                    api.updateSignal(store.id, target.id, {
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
                        class="text-danger hover:bg-danger-soft rounded px-2.5 py-1 disabled:opacity-40"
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

                {#if kind.type === 'gaussian'}
                    <p class="text-muted">
                        A Gaussian pulse whose spectrum covers the project's frequency range,
                        falling to −20 dB at its ends. It follows the range when that changes.
                        {#if target.builtin}The built-in signal is always this kind.{/if}
                    </p>
                {:else if kind.type === 'modulated_gaussian'}
                    <p class="text-muted">
                        A Gaussian pulse covering center ± bandwidth/2, falling to −20 dB at its
                        edges.
                    </p>
                    <div class="grid grid-cols-2 gap-3">
                        <ExprInput
                            label="Center"
                            unit={frequency}
                            info={kind.center}
                            commit={(value) => patchKind(target, 'center', value)} />
                        <ExprInput
                            label="Bandwidth"
                            unit={frequency}
                            info={kind.bandwidth}
                            commit={(value) => patchKind(target, 'bandwidth', value)} />
                    </div>
                {:else}
                    <p class="text-muted">
                        Any expression of <code class="font-mono">$t</code>
                        (in {time}), zero after the duration. Signals are unit-free: excitations
                        scale them.
                    </p>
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
                    <h3 class="text-muted text-xs font-medium tracking-wide uppercase">Preview</h3>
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
                            The shaded band is the project's frequency range.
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
