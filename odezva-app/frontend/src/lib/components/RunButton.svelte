<script lang="ts">
    import Icon from '@iconify/svelte';
    import DragNumber from './DragNumber.svelte';
    import play from '@iconify-icons/lucide/play';
    import chevronDown from '@iconify-icons/lucide/chevron-down';
    import { goto } from '$app/navigation';
    import { RunRefused, runSetup, splitSetup } from '$lib/state/jobs.svelte';
    import { errorMessage } from '$lib/api/fetch';
    import { ask } from '$lib/state/dialog.svelte';
    import { ui } from '$lib/state/ui.svelte';
    import { describeTarget } from '$lib/issues';
    import {
        describeLoad,
        jobServices,
        pickJobService,
        pickMode,
        serviceLabel
    } from '$lib/state/jobServices.svelte';
    import { hostsSolver } from '$lib/state/solvers.svelte';
    import type { ProjectStore } from '$lib/state/project.svelte';
    import type { SplitBy } from '$lib/generated/runtime/models';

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

    const solver = $derived(setups.find((s) => s.id === target)?.setup.solver);
    const services = $derived(jobServices());
    /** Whether a run can go to the service at `url`. */
    const usable = (url: string) =>
        services.find((service) => service.url === url)?.connection.status === 'online' &&
        solver != null &&
        hostsSolver(url, solver);
    const choices = $derived(services.filter((service) => usable(service.url)));
    const automatic = $derived(pickJobService(usable));

    let menuOpen = $state(false);
    let root: HTMLElement | undefined = $state();

    function onWindowClick(event: MouseEvent) {
        if (menuOpen && root && !root.contains(event.target as Node)) menuOpen = false;
    }

    /** Runs on the least busy service, or asks first where the settings say so. */
    function runDefault() {
        if (pickMode() === 'ask' && choices.length > 1) menuOpen = !menuOpen;
        else void run();
    }

    /** Workers of the services a split job's parts would go to. */
    const workers = $derived(
        choices.reduce((sum, service) => sum + (service.status?.workers ?? 1), 0)
    );

    /** Where runs from here go in their service's queue: higher first. */
    let priority = $state(0);

    async function run(service?: string, split?: SplitBy) {
        menuOpen = false;
        if (target == null) return;
        busy = true;
        try {
            const job = split
                ? await splitSetup(
                      store.id,
                      target,
                      choices.map((choice) => choice.url),
                      split,
                      priority
                  )
                : await runSetup(store.id, target, service, priority);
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

<svelte:window
    onclick={onWindowClick}
    onkeydown={(event) => event.key === 'Escape' && (menuOpen = false)} />

<span class="relative inline-flex items-center gap-1" bind:this={root}>
    {#if setup == null && setups.length > 1}
        <select
            class="control max-w-40 text-xs"
            aria-label="Setup to run"
            value={target}
            onchange={(event) => (chosen = Number(event.currentTarget.value))}>
            {#each setups as option (option.id)}
                <option value={option.id}>{option.name}</option>
            {/each}
        </select>
    {/if}
    <span class="inline-flex">
        <button
            type="button"
            class={['btn rounded-r-none', primary ? 'btn-primary' : 'btn-secondary']}
            disabled={busy || target == null}
            title={target == null
                ? 'Add a setup to run'
                : `Run ${setups.find((s) => s.id === target)?.name ?? 'the setup'}${
                      pickMode() === 'auto' && automatic && services.length > 1
                          ? ` on ${serviceLabel(automatic.url)}, the least busy`
                          : ''
                  }${priority ? `, at priority ${priority}` : ''}`}
            onclick={runDefault}>
            <Icon icon={play} class="size-3.5" />
            {label}
        </button>
        <button
            type="button"
            class={[
                'btn rounded-l-none border-l-0 px-1.5',
                primary ? 'btn-primary' : 'btn-secondary'
            ]}
            disabled={busy || target == null}
            aria-label="Choose where and how to run"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            onclick={() => (menuOpen = !menuOpen)}>
            <Icon icon={chevronDown} class="size-3.5" />
        </button>
    </span>
    {#if menuOpen}
        <div
            class="border-line bg-panel absolute top-full right-0 z-30 mt-1 grid w-80 gap-0.5 rounded-md border p-1 shadow-lg"
            role="menu"
            aria-label="Job service to run on">
            <button
                type="button"
                role="menuitem"
                class="hover:bg-hover grid rounded px-2 py-1.5 text-left disabled:opacity-50"
                disabled={!automatic}
                onclick={() => run()}>
                <span class="text-sm">Least busy</span>
                <span class="text-muted text-xs">
                    {automatic ? serviceLabel(automatic.url) : 'no connected service runs it'}
                </span>
            </button>
            <button
                type="button"
                role="menuitem"
                class="hover:bg-hover grid rounded px-2 py-1.5 text-left disabled:opacity-50"
                disabled={choices.length === 0}
                title="Divides the setup's excitations between the workers of every service that runs it, and joins their results into one job"
                onclick={() => run(undefined, 'runs')}>
                <span class="text-sm">Split across services</span>
                <span class="text-muted text-xs">
                    {choices.length === 0
                        ? 'no connected service runs it'
                        : `${choices.length} ${choices.length === 1 ? 'service' : 'services'}, ${workers} ${workers === 1 ? 'worker' : 'workers'}`}
                </span>
            </button>
            <button
                type="button"
                role="menuitem"
                class="hover:bg-hover grid rounded px-2 py-1.5 text-left disabled:opacity-50"
                disabled={choices.length === 0}
                title="Divides the frequency points between the workers of every service that runs the setup, each running every excitation over its slice with the slice's own pulse, so that an oblique wave across periodic faces keeps its angle per slice; joins the spectra into one job"
                onclick={() => run(undefined, 'band')}>
                <span class="text-sm">Split by frequency</span>
                <span class="text-muted text-xs">
                    {choices.length === 0
                        ? 'no connected service runs it'
                        : `${workers} ${workers === 1 ? 'slice' : 'slices'} of the band`}
                </span>
            </button>
            <div class="border-line my-0.5 border-t"></div>
            {#each services as service (service.url)}
                {@const ready = usable(service.url)}
                <button
                    type="button"
                    role="menuitem"
                    class="hover:bg-hover grid rounded px-2 py-1.5 text-left disabled:opacity-50"
                    disabled={!ready}
                    onclick={() => run(service.url)}>
                    <span class="text-sm">{serviceLabel(service.url)}</span>
                    <span class="text-muted text-xs">
                        {service.connection.status !== 'online'
                            ? 'unreachable'
                            : solver != null && !hostsSolver(service.url, solver)
                              ? `has no ${solver}`
                              : describeLoad(service.status)}
                    </span>
                </button>
            {/each}
            <div class="border-line my-0.5 border-t"></div>
            <div
                class="flex items-center justify-between gap-2 px-2 py-1"
                title="Where runs from here go in their job service's queue: higher first, and among equal priorities in the order submitted. A queued job's priority can still change in its details.">
                <span class="text-sm">Priority</span>
                <DragNumber
                    label="Priority of runs from here"
                    min={-100}
                    max={100}
                    narrow
                    value={priority}
                    onchange={(next) => (priority = next)} />
            </div>
        </div>
    {/if}
</span>
