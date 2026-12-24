<script lang="ts">
    import type {
        BlockFit,
        BlockRead,
        CircuitExprInfo,
        CircuitString,
        Dimension
    } from '$lib/generated/editor/models';
    import * as api from '$lib/generated/editor/api';
    import { ok } from '$lib/api/fetch';
    import type { BlockFile } from '$lib/blockHandoff.svelte';
    import { formatNumber } from '$lib/units';

    type Block = Extract<CircuitExprInfo, { type: 'touchstone' }>;

    let {
        projectId,
        dimension,
        block,
        frequency,
        fit = null,
        fitNote = null,
        waiting,
        held = null,
        onePort = false,
        commit
    }: {
        projectId: string;
        dimension: Dimension;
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
        /** A file handed in to read first, as a result taken as a block. */
        held?: BlockFile | null;
        /** Takes one port, whatever the project: a discrete port's load. */
        onePort?: boolean;
        /** Sends the whole new block; throws with the server's message. */
        commit: (block: CircuitString) => Promise<unknown>;
    } = $props();

    /** A file read, its ports to choose before it becomes the block. */
    let preview = $state<{ file: BlockFile; read: BlockRead; keep: boolean[] } | null>(null);
    let error = $state<string | null>(null);

    const settings = () => ({
        max_order: block?.max_order ?? 10,
        error_limit: block?.error_limit ?? 0.01
    });

    /** Port `k`'s name in a read block, if it has one. */
    const nameOf = (read: BlockRead, k: number) =>
        read.circuit.type === 'touchstone' ? (read.circuit.port_names?.[k] ?? '') : '';

    /** A higher mode, which a lumped path does not stand for. */
    const higher = (name: string) => Number(/ mode (\d+)$/.exec(name)?.[1] ?? 1) >= 2;

    async function read(file: BlockFile, terminals?: number[]) {
        const { data } = ok(
            await api.readBlock(projectId, {
                file_name: file.name,
                content: file.content,
                terminals
            })
        );
        return data;
    }

    /** Reads `file`; a one-port with nothing to say becomes the block at once. */
    async function load(file: BlockFile) {
        error = null;
        preview = null;
        try {
            const all = await read(file);
            const ports = all.fit.ports;
            if (ports === 1 && !all.notes.length) return await use(all);
            // 1D and 2D take one port; higher modes start left out.
            const keep = Array.from({ length: ports }, (_, k) =>
                multi ? !higher(nameOf(all, k)) : k === 0
            );
            preview = { file, read: all, keep };
        } catch (failure) {
            error = failure instanceof Error ? failure.message : String(failure);
        }
    }

    async function use(found: BlockRead) {
        if (found.circuit.type !== 'touchstone') return;
        await commit({ ...found.circuit, ...settings() });
        preview = null;
    }

    async function useChosen() {
        if (!preview) return;
        error = null;
        const terminals = preview.keep.flatMap((on, k) => (on ? [k + 1] : []));
        try {
            const whole = terminals.length === preview.keep.length;
            await use(whole ? preview.read : await read(preview.file, terminals));
        } catch (failure) {
            error = failure instanceof Error ? failure.message : String(failure);
        }
    }

    function change(settings: { max_order?: number; error_limit?: number }) {
        if (block) return commit({ ...block, ...settings } as CircuitString);
    }

    let ports = $derived(block?.ports ?? 1);
    /** Whether the block may keep several ports. */
    const multi = $derived(dimension === 'three' && !onePort);
    const kept = $derived(preview?.keep.filter(Boolean).length ?? 0);
    const accept =
        '.ts,.txt,' + [1, 2, 3, 4, 5, 6, 7, 8].map((n) => `.s${n}p,.y${n}p,.z${n}p`).join(',');

    // A handed-in file is read once.
    let readHeld: BlockFile | null = null;
    $effect(() => {
        if (held && held !== readHeld) {
            readHeld = held;
            load(held);
        }
    });
</script>

<section class="grid gap-2">
    <h3 class="font-semibold">Touchstone block</h3>
    <div class="flex flex-wrap items-center gap-3">
        <label class="btn btn-secondary cursor-pointer">
            {block ? 'Load another file…' : 'Load file…'}
            <input
                type="file"
                {accept}
                class="hidden"
                onchange={async (event) => {
                    const file = event.currentTarget.files?.[0];
                    event.currentTarget.value = '';
                    if (file) load({ name: file.name, content: await file.text() });
                }} />
        </label>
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
    {#if preview}
        {@const found = preview.read}
        <div class="border-line grid gap-2 rounded-md border p-3 text-xs">
            <p>
                {preview.file.name}: {found.fit.ports}
                {found.fit.ports === 1 ? 'port' : 'ports'}, fitted with order {found.fit.order}, RMS
                error in S {found.fit.error.toExponential(2)}.
                {#if found.fit.ports > 1}Ports left out are taken as matched.{/if}
            </p>
            {#if found.fit.ports > 1}
                <div class="flex flex-wrap gap-x-4 gap-y-1">
                    {#each preview.keep as on, k (k)}
                        {@const name = nameOf(found, k)}
                        <label class="flex items-center gap-1.5">
                            <input
                                type="checkbox"
                                checked={on}
                                onchange={(event) => {
                                    if (!preview) return;
                                    const checked = event.currentTarget.checked;
                                    preview.keep = multi
                                        ? preview.keep.map((was, j) => (j === k ? checked : was))
                                        : preview.keep.map((_, j) => j === k);
                                }} />
                            <span>Port {k + 1}{name ? ` · ${name}` : ''}</span>
                            {#if higher(name)}
                                <span
                                    class="text-warning"
                                    title="A lumped path stands for one TEM-like wave">
                                    higher mode
                                </span>
                            {/if}
                        </label>
                    {/each}
                </div>
            {/if}
            {#each found.notes as note (note)}
                <p class="text-muted">{note}.</p>
            {/each}
            <div class="flex gap-2">
                <button
                    type="button"
                    class="btn btn-sm btn-primary"
                    disabled={!kept}
                    onclick={useChosen}>
                    Use {kept === 1 ? '1 port' : `${kept} ports`}
                </button>
                <button
                    type="button"
                    class="btn btn-sm hover:bg-hover"
                    onclick={() => (preview = null)}>
                    Cancel
                </button>
            </div>
        </div>
    {/if}
    {#if error}
        <p class="text-danger text-xs">{error}</p>
    {/if}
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
