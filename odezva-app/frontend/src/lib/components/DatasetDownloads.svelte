<script lang="ts">
    import Icon from '@iconify/svelte';
    import download from '@iconify-icons/lucide/download';
    import type { ArrayRef, JobId, OutputId } from '$lib/generated/models';
    import { datasetUrl, downloadArray } from '$lib/results';
    import { errorMessage } from '$lib/api/fetch';

    let {
        job,
        output,
        arrays,
        fileName
    }: {
        job: JobId;
        output: OutputId;
        arrays: { name: string; ref: ArrayRef }[];
        /** The start of each file's name. */
        fileName: string;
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

<div class="grid gap-1">
    <h4 class="text-muted text-xs font-medium tracking-wide uppercase">Data</h4>
    <ul class="grid gap-0.5 text-xs">
        {#each arrays as { name, ref } (ref.dataset)}
            <li class="flex items-center gap-2">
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
    {#if error}<p class="text-danger text-xs">{error}</p>{/if}
</div>
