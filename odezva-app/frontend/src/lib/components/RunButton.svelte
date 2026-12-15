<script lang="ts">
    import Icon from '@iconify/svelte';
    import play from '@iconify-icons/lucide/play';
    import { goto } from '$app/navigation';
    import { RunRefused, runSetup } from '$lib/state/jobs.svelte';
    import { errorMessage } from '$lib/api/fetch';
    import { ask } from '$lib/state/dialog.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import { describeTarget } from '$lib/issues';
    import type { ProjectStore } from '$lib/state/project.svelte';

    let {
        store,
        setup,
        label = 'Run',
        primary = false
    }: {
        store: ProjectStore;
        /** The setup to run; without one the project bar lets you choose. */
        setup?: number;
        label?: string;
        primary?: boolean;
    } = $props();

    const setups = $derived(store.details?.setups ?? []);
    let chosen = $state<number | null>(null);
    const target = $derived(
        setup ?? (setups.some((s) => s.id === chosen) ? chosen : (setups[0]?.id ?? null))
    );
    let busy = $state(false);

    async function run() {
        if (target == null) return;
        busy = true;
        try {
            const job = await runSetup(store.id, target);
            ui.bottomTab = 'jobs';
            await goto(`/projects/${store.id}/jobs?id=${job.id}`, { noScroll: true });
        } catch (error) {
            // List each issue under its entity, as the Issues panel does.
            const message =
                error instanceof RunRefused && error.issues.length
                    ? error.issues
                          .map(
                              (issue) =>
                                  `• ${describeTarget(issue.target, store.details)}: ${issue.message}`
                          )
                          .join('\n')
                    : errorMessage(error);
            await ask('The setup cannot run', message, []);
        } finally {
            busy = false;
        }
    }
</script>

<span class="inline-flex items-center gap-1">
    {#if setup == null && setups.length > 1}
        <select
            class="border-line bg-raised focus:border-accent max-w-40 rounded border px-1.5 py-1 text-xs outline-none"
            aria-label="Setup to run"
            value={target}
            onchange={(event) => (chosen = Number(event.currentTarget.value))}>
            {#each setups as option (option.id)}
                <option value={option.id}>{option.name}</option>
            {/each}
        </select>
    {/if}
    <button
        type="button"
        class={[
            'inline-flex items-center gap-1.5 rounded px-2.5 py-1 disabled:opacity-50',
            primary
                ? 'bg-accent text-on-accent hover:opacity-90'
                : 'border-line hover:bg-hover border'
        ]}
        disabled={busy || target == null}
        title={target == null
            ? 'Add a setup to run'
            : `Run ${setups.find((s) => s.id === target)?.name ?? 'the setup'}`}
        onclick={run}>
        <Icon icon={play} class="size-3.5" />
        {label}
    </button>
</span>
