<script lang="ts">
    import {
        acknowledgeLicense,
        licenseAcknowledged,
        licenseInfo
    } from '$lib/state/license.svelte';
</script>

<!-- Until this browser acknowledges it, the license's terms show above everything. -->
{#if licenseInfo() && !licenseAcknowledged()}
    {@const info = licenseInfo()!}
    <div
        class="border-line bg-panel flex items-center gap-3 border-b px-4 py-1.5 text-xs"
        role="note">
        <span class="text-fg/85 min-w-0 flex-1">
            Odezva is licensed under the
            <a href={info.url} target="_blank" rel="noreferrer" class="text-accent hover:underline">
                {info.name}
            </a>
            : free for noncommercial purposes only. Any commercial use needs a separate license from
            the licensor.
            <a href="/settings#license" class="text-muted hover:text-fg underline">Details</a>
        </span>
        <button
            type="button"
            class="border-line hover:bg-hover shrink-0 rounded border px-2 py-0.5"
            onclick={acknowledgeLicense}>
            I understand
        </button>
    </div>
{/if}
