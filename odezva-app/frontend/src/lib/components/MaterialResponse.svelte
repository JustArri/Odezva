<script lang="ts">
    import * as editor from '$lib/generated/editor/api';
    import type { Complex, MaterialResponse, Property, Units } from '$lib/generated/editor/models';
    import { errorMessage, ok } from '$lib/api/fetch';
    import { formatNumber, frequencyScale, frequencyUnits } from '$lib/units';
    import Plot, { type PlotSeries } from './Plot.svelte';
    import { isFitWarning } from '$lib/state/warnings.svelte';
    import Help from './Help.svelte';

    let {
        projectId,
        materialId,
        revision,
        units
    }: {
        projectId: string;
        materialId: number;
        /** The project's revision: a new one fetches the response again. */
        revision: number;
        units: Units;
    } = $props();

    let response = $state<MaterialResponse | null>(null);
    let error = $state<string | null>(null);

    $effect(() => {
        const [project, material] = [projectId, materialId];
        void revision;
        let current = true;
        editor
            .materialResponse(project, material)
            .then((result) => {
                if (!current) return;
                response = ok(result).data;
                error = null;
            })
            .catch((reason) => {
                if (!current) return;
                response = null;
                error = errorMessage(reason);
            });
        return () => {
            current = false;
        };
    });

    const scale = $derived(frequencyScale[units.frequency]);
    const unit = $derived(frequencyUnits[units.frequency]);
    const x = $derived(response ? response.frequencies.map((f) => f / scale) : []);

    const sides = [
        { property: 'epsilon_r', run: 'epsilon_r', model: 'epsilon_r_model', symbol: 'εr' },
        { property: 'mu_r', run: 'mu_r', model: 'mu_r_model', symbol: 'μr' }
    ] as const;

    /** Whether a curve differs from 1 − 0j anywhere: μr of most materials does not. */
    function trivial(values: Complex[]): boolean {
        return values.every((v) => v.re === 1 && v.im === 0);
    }

    function lossTangent(value: Complex): number {
        return -value.im / value.re;
    }

    /** Markers at the targets of `property`, `NaN` elsewhere. */
    function markers(property: Property, pick: (real: number, tan: number) => number) {
        const values = new Array<number>(x.length).fill(NaN);
        for (const target of response?.targets ?? []) {
            if (target.property !== property) continue;
            const index = response!.frequencies.indexOf(target.frequency);
            if (index >= 0) values[index] = pick(target.real, target.tan_delta);
        }
        return values;
    }

    function curves(
        part: (value: Complex) => number,
        target: (real: number, tan: number) => number
    ) {
        const series: PlotSeries[] = [];
        if (!response) return series;
        for (const side of sides) {
            const run = response[side.run];
            if (!run || (side.property === 'mu_r' && trivial(run))) continue;
            series.push({ label: `${side.symbol} (as solved)`, values: run.map(part) });
            const model = response[side.model];
            if (model) {
                series.push({
                    label: `${side.symbol} (model)`,
                    values: model.map(part),
                    dash: true
                });
            }
            if (response.targets.some((entry) => entry.property === side.property)) {
                series.push({
                    label: `${side.symbol} (given)`,
                    values: markers(side.property, target),
                    markers: true
                });
            }
            const table = response.tables?.find((entry) => entry.property === side.property);
            if (table) {
                const values = new Array<number>(x.length).fill(NaN);
                table.frequencies.forEach((frequency, k) => {
                    const index = response!.frequencies.indexOf(frequency);
                    if (index >= 0) values[index] = part(table.values[k]);
                });
                series.push({ label: `${side.symbol} (table)`, values, markers: true });
            }
        }
        return series;
    }

    const real = $derived(
        curves(
            (value) => value.re,
            (value) => value
        )
    );
    /** tan δ, as datasheets give loss, or −Im, which stays finite where the real part is 0. */
    let lossView = $state<'tan_delta' | 'imaginary' | null>(null);
    const view = $derived(lossView ?? (response?.targets.length ? 'tan_delta' : 'imaginary'));
    const loss = $derived(
        view === 'tan_delta'
            ? curves(lossTangent, (_, tan) => tan)
            : curves(
                  (value) => -value.im,
                  (real, tan) => real * tan
              )
    );
    const logX = $derived(x.length > 1 && x[0] > 0 && x[x.length - 1] >= 10 * x[0]);
</script>

<section class="grid gap-3">
    <div class="flex items-center gap-1.5">
        <h3 class="eyebrow">Response</h3>
        <Help title="Response">
            <p>
                The relative permittivity and permeability over the frequencies of interest, as
                solvers run them, conductivity included.
            </p>
            <ul>
                <li>
                    A loss tangent shows its Debye fit beside the model it stands for and the values
                    given at its frequency.
                </li>
                <li>A dispersion table shows its fit beside its points.</li>
                <li>
                    Loss shows as tan δ or as the imaginary part, which stays finite where a
                    resonance takes the real part through 0.
                </li>
            </ul>
            <p>Edits show at once, before the model is updated.</p>
        </Help>
    </div>
    {#if error}
        <p class="text-danger">{error}</p>
    {:else if response}
        <!-- A table's poor fit is listed under Issues; the rest say why a curve is missing. -->
        {#each response.warnings.filter((warning) => !isFitWarning(warning)) as note (note)}
            <p class="text-muted">{note}</p>
        {/each}
        {#each response.tables ?? [] as table (table.property)}
            {#if table.order != null && table.error != null}
                <p class="text-muted">
                    {table.property === 'epsilon_r' ? 'εr' : 'μr'} table fitted with order {table.order},
                    RMS error {table.error.toExponential(2)} (limit {table.error_limit}).
                </p>
            {/if}
        {/each}
        {#if real.length}
            <Plot
                {x}
                series={real}
                xLabel="Frequency ({unit})"
                yLabel="Real part"
                {logX}
                height={200} />
            <label class="flex items-center gap-2">
                <span class="text-muted">Loss as</span>
                <select
                    class="control w-auto"
                    value={view}
                    onchange={(event) =>
                        (lossView = event.currentTarget.value as 'tan_delta' | 'imaginary')}>
                    <option value="tan_delta">tan δ</option>
                    <option value="imaginary">Imaginary part (ε″, μ″)</option>
                </select>
            </label>
            <Plot
                {x}
                series={loss}
                xLabel="Frequency ({unit})"
                yLabel={view === 'tan_delta' ? 'tan δ' : 'Imaginary part (−Im)'}
                {logX}
                height={200} />
            <p class="text-muted">
                From {formatNumber(x[0])} to {formatNumber(x[x.length - 1])}
                {unit}.
            </p>
        {/if}
    {/if}
</section>
