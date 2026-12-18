<script lang="ts">
    import type { NpyArray } from '$lib/api/npy';
    import type { FarFieldArrayRef, FrequencyUnit } from '$lib/generated/runtime/models';
    import { colormapGradient, colormapsOf, type ColormapId } from '$lib/colormaps';
    import {
        availableQuantities,
        beamwidth,
        decibels,
        farQuantities,
        linearValues,
        patternPeak,
        phiCut,
        planeCut,
        thetaCut,
        type Cut,
        type FarQuantity
    } from '$lib/farField';
    import { ui } from '$lib/state/ui.svelte';
    import { formatNumber, frequencyScale, frequencyUnits, formatValue } from '$lib/units';
    import FarFieldPattern3D from './FarFieldPattern3D.svelte';
    import PolarPlot from './PolarPlot.svelte';

    /** A far field's pattern: a 3D view with polar cuts in 3D, one polar plot in 2D. */
    let {
        data,
        arrays,
        twoD,
        frequencyUnit
    }: {
        data: FarFieldArrayRef;
        arrays: Record<string, NpyArray>;
        twoD: boolean;
        frequencyUnit: FrequencyUnit;
    } = $props();

    const quantities = $derived(availableQuantities(arrays));
    let chosen = $state<FarQuantity | null>(null);
    const quantity = $derived<FarQuantity>(
        chosen && quantities.includes(chosen) ? chosen : quantities[0]
    );
    const info = $derived(farQuantities[quantity]);
    let scale = $state<'db' | 'linear'>('db');
    let range = $state(40);
    let cutKind = $state<'phi' | 'theta'>('phi');
    let cutAngle = $state(0);

    const theta = $derived(arrays.theta.data);
    const phi = $derived(arrays.phi.data);
    const linear = $derived(linearValues(arrays, quantity));
    const shown = $derived(scale === 'db' ? decibels(linear, info.power) : linear);
    const unit = $derived(scale === 'db' ? info.db(twoD) : info.linear(twoD) || '1');
    const peak = $derived(patternPeak(theta, phi, linear));
    const largest = $derived.by(() => {
        const finite = Array.from(shown).filter(Number.isFinite);
        return finite.length ? Math.max(...finite) : 0;
    });
    // The polar plot's rim is the next 5 dB up, so its rings fall on round numbers; the 3D
    // pattern's colors run up to the peak itself.
    const top = $derived(scale === 'linear' ? largest || 1 : Math.ceil(largest / 5) * 5);
    const bottom = $derived(scale === 'db' ? top - range : 0);
    const solidTop = $derived(scale === 'linear' ? top : largest);
    const solidBottom = $derived(scale === 'db' ? largest - range : 0);

    const angles = $derived(
        cutKind === 'phi'
            ? Array.from(phi, (value) => (value * 180) / Math.PI).filter((angle) => angle < 180)
            : Array.from(theta, (value) => (value * 180) / Math.PI)
    );
    const cut = $derived<Cut>(
        twoD
            ? planeCut(theta, shown)
            : cutKind === 'phi'
              ? phiCut(theta, phi, shown, cutAngle)
              : thetaCut(theta, phi, shown, cutAngle)
    );
    const width = $derived.by(() => {
        if (scale === 'db') return beamwidth(cut);
        return beamwidth({
            ...cut,
            values: Array.from(decibels(Float64Array.from(cut.values), info.power))
        });
    });

    let dark = $state(false);
    $effect(() => {
        const root = document.documentElement;
        dark = root.classList.contains('dark');
        const observer = new MutationObserver(() => (dark = root.classList.contains('dark')));
        observer.observe(root, { attributes: true, attributeFilter: ['class'] });
        return () => observer.disconnect();
    });
    const colormap = $derived(ui.fieldColormap('sequential'));

    const power = (watts: number) => `${formatValue(watts)} ${twoD ? 'W/m' : 'W'}`;
    const ratio = (a: number, b: number | null | undefined) =>
        b && b > 0 ? `${formatValue((100 * a) / b)} %` : null;
    const peakText = $derived(
        `${Number.isFinite(peak.value) ? formatValue(scale === 'db' ? (info.power ? 10 : 20) * Math.log10(peak.value) : peak.value) : '−∞'} ${unit} at θ ${formatValue(peak.theta)}°` +
            (twoD ? '' : `, φ ${formatValue(peak.phi)}°`)
    );
    const rows = $derived(
        [
            {
                label: 'Frequency',
                value: `${formatNumber(data.frequency / frequencyScale[frequencyUnit])} ${frequencyUnits[frequencyUnit]}`
            },
            { label: `Peak ${info.label.toLowerCase()}`, value: peakText },
            { label: 'Radiated power', value: power(data.radiated_power) },
            data.accepted_power != null
                ? { label: 'Accepted power', value: power(data.accepted_power) }
                : null,
            data.stimulated_power != null
                ? { label: 'Stimulated power', value: power(data.stimulated_power) }
                : null,
            data.accepted_power != null
                ? {
                      label: 'Radiation efficiency',
                      value: ratio(data.radiated_power, data.accepted_power)
                  }
                : null,
            data.stimulated_power != null
                ? {
                      label: 'Total efficiency',
                      value: ratio(data.radiated_power, data.stimulated_power)
                  }
                : null,
            width != null
                ? { label: '3 dB beamwidth of the cut', value: `${formatValue(width)}°` }
                : null
        ].filter((row): row is { label: string; value: string } => row != null && row.value != null)
    );
</script>

<div class="grid gap-4">
    <div class="flex flex-wrap items-end gap-3 text-xs">
        <label class="flex flex-col gap-1">
            <span class="label">Quantity</span>
            <select
                class="control"
                value={quantity}
                onchange={(event) => (chosen = event.currentTarget.value as FarQuantity)}>
                {#each quantities as value (value)}
                    <option {value}>{farQuantities[value].label}</option>
                {/each}
            </select>
        </label>
        <label class="flex flex-col gap-1">
            <span class="label">Scale</span>
            <select
                class="control"
                value={scale}
                onchange={(event) => (scale = event.currentTarget.value as 'db' | 'linear')}>
                <option value="db">dB</option>
                <option value="linear">Linear</option>
            </select>
        </label>
        {#if scale === 'db'}
            <label class="flex flex-col gap-1">
                <span class="label">Range, dB</span>
                <input
                    type="number"
                    min="5"
                    max="200"
                    step="5"
                    class="control w-20"
                    value={range}
                    onchange={(event) => {
                        const value = Number(event.currentTarget.value);
                        if (value > 0) range = value;
                    }} />
            </label>
        {/if}
        {#if !twoD}
            <label class="flex flex-col gap-1">
                <span class="label">Colors</span>
                <select
                    class="control"
                    value={colormap}
                    onchange={(event) =>
                        ui.setFieldColormap('sequential', event.currentTarget.value as ColormapId)}>
                    {#each colormapsOf('sequential') as [id, name] (id)}
                        <option value={id}>{name}</option>
                    {/each}
                </select>
            </label>
        {/if}
    </div>

    <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-0.5 text-xs" aria-label="Summary">
        {#each rows as { label, value } (label)}
            <dt class="text-muted">{label}</dt>
            <dd>{value}</dd>
        {/each}
    </dl>

    <div class="grid items-start gap-4 lg:grid-cols-2">
        {#if !twoD}
            <div class="grid gap-1">
                <h4 class="eyebrow">3D pattern</h4>
                <FarFieldPattern3D
                    {theta}
                    {phi}
                    values={shown}
                    bottom={solidBottom}
                    top={solidTop}
                    {colormap}
                    {dark} />
                <div class="flex items-center gap-2 text-xs">
                    <span class="text-muted">{formatValue(solidBottom)}</span>
                    <span
                        class="h-2 flex-1 rounded"
                        style:background={colormapGradient(colormap, dark, 'to right')}>
                    </span>
                    <span class="text-muted">{formatValue(solidTop)} {unit}</span>
                </div>
            </div>
        {/if}
        <div class="grid gap-2">
            <h4 class="eyebrow">{twoD ? 'Pattern in the x–z plane' : 'Polar cut'}</h4>
            {#if !twoD}
                <div class="flex flex-wrap items-end gap-3 text-xs">
                    <label class="flex flex-col gap-1">
                        <span class="label">Cut</span>
                        <select
                            class="control"
                            value={cutKind}
                            onchange={(event) => {
                                cutKind = event.currentTarget.value as 'phi' | 'theta';
                                cutAngle = cutKind === 'phi' ? 0 : 90;
                            }}>
                            <option value="phi">At a φ, over θ</option>
                            <option value="theta">At a θ, over φ</option>
                        </select>
                    </label>
                    <label class="flex flex-col gap-1">
                        <span class="label">{cutKind === 'phi' ? 'φ' : 'θ'}</span>
                        <select
                            class="control"
                            value={angles.reduce((best, angle) =>
                                Math.abs(angle - cutAngle) < Math.abs(best - cutAngle)
                                    ? angle
                                    : best
                            )}
                            onchange={(event) => (cutAngle = Number(event.currentTarget.value))}>
                            {#each angles as angle (angle)}
                                <option value={angle}>{formatNumber(angle)}°</option>
                            {/each}
                        </select>
                    </label>
                </div>
            {/if}
            <PolarPlot
                cuts={[
                    {
                        label: twoD
                            ? info.label
                            : cutKind === 'phi'
                              ? `${info.label}, φ = ${formatNumber(cutAngle)}°`
                              : `${info.label}, θ = ${formatNumber(cutAngle)}°`,
                        cut,
                        color: 'var(--c-accent)'
                    }
                ]}
                {top}
                {bottom}
                {unit}
                angleLabel={twoD || cutKind === 'phi' ? 'θ' : 'φ'} />
        </div>
    </div>
</div>
