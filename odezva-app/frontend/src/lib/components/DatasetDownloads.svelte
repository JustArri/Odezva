<script lang="ts">
    import Icon from '@iconify/svelte';
    import download from '@iconify-icons/lucide/download';
    import type { ArrayRef, JobId } from '$lib/generated/runtime/models';
    import { datasetUrl, downloadArray, vtkUrl, type Owner } from '$lib/results';
    import { errorMessage } from '$lib/api/fetch';

    let {
        job,
        output,
        arrays,
        fileName,
        vtk = null,
        copy = 0,
        point = null,
        bare = false
    }: {
        job: JobId;
        output: Owner;
        arrays: { name: string; ref: ArrayRef }[];
        /** The start of each file's name. */
        fileName: string;
        /** For a map: its whole field as VTK, a series' frames zipped. */
        vtk?: 'snapshot' | 'series' | null;
        /** The output's copy, in copy nodes. */
        copy?: number;
        /** In a sweep job, the result's point. */
        point?: number | null;
        /** Only the list, where something around it folds it, such as a side card. */
        bare?: boolean;
    } = $props();

    let error = $state<string | null>(null);

    async function save(name: string, ref: ArrayRef) {
        error = null;
        try {
            await downloadArray(job, output, ref, `${fileName}-${name}`);
        } catch (failure) {
            error = errorMessage(failure);
        }
    }
</script>

{#if bare}
    {@render list()}
{:else}
    <!-- Folded, so the downloads take no room until wanted. -->
    <details class="group">
        <summary class="eyebrow hover:text-fg w-fit cursor-pointer select-none">
            Data and downloads
            <span class="text-faint font-normal normal-case">
                · {arrays.length}
                {arrays.length === 1 ? 'array' : 'arrays'}{vtk && typeof output === 'number'
                    ? ' · VTK'
                    : ''}
            </span>
        </summary>
        <div class="mt-1">{@render list()}</div>
    </details>
{/if}

{#snippet list()}
    <div class="grid gap-1">
        <ul class="grid gap-0.5 text-xs">
            {#each arrays as { name, ref } (ref.dataset)}
                <li class="flex flex-wrap items-center gap-x-2">
                    <button
                        type="button"
                        class="text-accent inline-flex items-center gap-1 hover:underline"
                        title="Download {name} as a NumPy file"
                        onclick={() => save(name, ref)}>
                        <Icon icon={download} class="size-3.5" />{name}.npy
                    </button>
                    <span class="text-faint">
                        {ref.dtype} [{ref.shape.join(' × ')}]{ref.unit ? ` · ${ref.unit}` : ''}
                    </span>
                    <a
                        class="text-faint ml-auto font-mono hover:underline"
                        href={datasetUrl(job, output, ref.dataset)}
                        target="_blank"
                        rel="noreferrer"
                        title="The same array as JSON">
                        JSON
                    </a>
                </li>
            {/each}
        </ul>
        {#if vtk && typeof output === 'number'}
            <a
                class="text-accent inline-flex items-center gap-1 text-xs hover:underline"
                href={vtkUrl(job, output, copy, point)}
                download
                title={vtk === 'series'
                    ? 'Every frame as VTK rectilinear grids with a .pvd collection, zipped, for ParaView, VisIt or PyVista'
                    : 'The field as a VTK rectilinear grid, real and imaginary parts, for ParaView, VisIt or PyVista'}>
                <Icon icon={download} class="size-3.5" />{vtk === 'series'
                    ? 'VTK (.zip)'
                    : 'VTK (.vtr)'}
            </a>
        {/if}
        {#if error}<p class="text-danger text-xs">{error}</p>{/if}
    </div>
{/snippet}
