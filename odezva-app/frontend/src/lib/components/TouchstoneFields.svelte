<script lang="ts">
    import type { BlockFit, CircuitExprInfo, CircuitString } from '$lib/generated/editor/models';
    import { parseTouchstone } from '$lib/touchstoneImport';
    import { formatNumber } from '$lib/units';

    type Block = Extract<CircuitExprInfo, { type: 'touchstone' }>;

    let {
        block,
        frequency,
        fit = null,
        fitNote = null,
        waiting,
        commit
    }: {
        /** The block as the server last reported it; null until a file is loaded. */
        block: Block | null;
        /** The project's frequency unit, as its scale in Hz and its symbol. */
        frequency: { scale: number; unit: string };
        /** The fit of the block, where the model reports one. */
        fit?: BlockFit | null;
        /** What stands for the fit until it shows; none hides the line. */
        fitNote?: string | null;
        /** What is said before a file is loaded. */
        waiting: string;
        /** Sends the whole new block; throws with the server's message. */
        commit: (block: CircuitString) => Promise<unknown>;
    } = $props();

    /** The one-port in `file`, keeping the fit's settings. */
    async function load(file: File) {
        const port = parseTouchstone(await file.text());
        await commit({
            type: 'touchstone',
            ...port,
            max_order: block?.max_order ?? 10,
            error_limit: block?.error_limit ?? 0.01,
            source: file.name
        });
    }

    function change(settings: { max_order?: number; error_limit?: number }) {
        if (block) return commit({ ...block, ...settings });
    }

    /** A multiport block's ports; files load here as one-ports only. */
    let ports = $derived(block?.ports ?? 1);
</script>

<section class="grid gap-2">
    <h3 class="font-semibold">Touchstone block</h3>
    <div class="flex flex-wrap items-center gap-3">
        {#if ports === 1}
            <label class="btn btn-secondary cursor-pointer">
                {block ? 'Load another file…' : 'Load file…'}
                <input
                    type="file"
                    accept=".s1p,.y1p,.z1p,.ts,.txt"
                    class="hidden"
                    onchange={(event) => {
                        const file = event.currentTarget.files?.[0];
                        event.currentTarget.value = '';
                        if (file) load(file);
                    }} />
            </label>
        {/if}
        {#if block}
            <span class="text-xs">
                {block.source ?? 'Data'}: {ports > 1
                    ? `${ports} ports, `
                    : ''}{block.parameter.toUpperCase()},
                {block.frequencies.length} points from
                {formatNumber(block.frequencies[0] / frequency.scale)} to
                {formatNumber(block.frequencies[block.frequencies.length - 1] / frequency.scale)}
                {frequency.unit}, {formatNumber(block.reference_impedance ?? 50)} Ω
            </span>
        {:else}
            <span class="text-muted text-xs">{waiting}</span>
        {/if}
    </div>
    {#if block}
        <div class="grid grid-cols-2 gap-3">
            <label class="flex flex-col gap-1">
                <span class="label">Maximum order</span>
                <input
                    type="number"
                    class="control"
                    min="1"
                    max="40"
                    step="1"
                    value={block.max_order ?? 10}
                    onchange={(event) =>
                        change({ max_order: Number(event.currentTarget.value) })} />
            </label>
            <label class="flex flex-col gap-1">
                <span class="label">Error limit (RMS of S)</span>
                <input
                    type="number"
                    class="control"
                    min="0"
                    step="any"
                    value={block.error_limit ?? 0.01}
                    onchange={(event) =>
                        change({ error_limit: Number(event.currentTarget.value) })} />
            </label>
        </div>
        {#if fit}
            <p class="text-muted text-xs">
                Fitted with order {fit.order}, RMS error in S {fit.error.toExponential(2)}:
                {#if fit.ports === 1}
                    G = {formatNumber(fit.conductance[0])} S, C = {formatNumber(fit.capacitance[0])}
                    F
                {:else}
                    G and C {fit.ports}×{fit.ports}
                {/if}
                and {fit.poles.length}
                {fit.poles.length === 1 ? 'pole' : 'poles'} (pairs counted once){fit.ports > 1
                    ? ', shared by every entry'
                    : ''}.
            </p>
        {:else if fitNote}
            <p class="text-muted text-xs">{fitNote}</p>
        {/if}
    {/if}
</section>
