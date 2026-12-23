<script lang="ts">
    import Icon from '@iconify/svelte';
    import check from '@iconify-icons/lucide/check';
    import play from '@iconify-icons/lucide/play';
    import trash from '@iconify-icons/lucide/trash-2';
    import { errorMessage } from '$lib/api/fetch';
    import { licenseInfo } from '$lib/state/license.svelte';
    import {
        addJobService,
        describeLoad,
        givenName,
        jobServices,
        pickMode,
        removeJobService,
        renameJobService,
        setPickMode,
        type PickMode
    } from '$lib/state/jobServices.svelte';
    import {
        accent,
        accentHex,
        accentPresets,
        DEFAULT_ACCENT,
        setAccent,
        setAccentHex,
        setTheme,
        theme,
        themeLabels,
        type Accent,
        type Theme
    } from '$lib/state/theme.svelte';

    const shown = $derived(accent() ?? DEFAULT_ACCENT);
    const same = (a: Accent | null, b: Accent | null) =>
        a === b || (a != null && b != null && a.r === b.r && a.g === b.g && a.b === b.b);

    let hexDraft = $state<string | null>(null);

    let newService = $state('');
    let addError = $state<string | null>(null);

    function add(event: SubmitEvent) {
        event.preventDefault();
        try {
            addJobService(newService);
            newService = '';
            addError = null;
        } catch (error) {
            addError = errorMessage(error);
        }
    }

    const pickLabels: Record<PickMode, string> = {
        auto: 'Least busy',
        ask: 'Ask each run'
    };

    const memory = (bytes: number | null | undefined) =>
        bytes == null ? null : `${(bytes / 2 ** 30).toFixed(1)} GiB`;

    function setChannel(channel: keyof Accent, raw: string) {
        const value = Math.round(Number(raw));
        if (!Number.isFinite(value)) return;
        setAccent({ ...shown, [channel]: Math.max(0, Math.min(255, value)) });
    }
</script>

<svelte:head>
    <title>Settings · Odezva</title>
</svelte:head>

<div class="relative [scrollbar-gutter:stable] overflow-auto">
    <div class="mx-auto grid max-w-2xl gap-8 px-6 py-8">
        <h1 class="text-lg font-semibold">Settings</h1>

        <section class="grid gap-5">
            <div>
                <h2 class="eyebrow">Appearance</h2>
                <p class="text-muted mt-1 text-xs">Remembered in this browser.</p>
            </div>

            <div class="grid gap-2">
                <span class="label">Theme</span>
                <div
                    class="border-line bg-raised inline-flex w-fit rounded-md border p-0.5"
                    role="radiogroup"
                    aria-label="Theme">
                    {#each Object.entries(themeLabels) as [value, label] (value)}
                        <button
                            type="button"
                            role="radio"
                            aria-checked={theme() === value}
                            class={[
                                'rounded px-3 py-1 transition-colors',
                                theme() === value
                                    ? 'bg-accent-soft text-accent font-medium'
                                    : 'text-muted hover:text-fg'
                            ]}
                            onclick={() => setTheme(value as Theme)}>
                            {label}
                        </button>
                    {/each}
                </div>
                <p class="text-faint text-xs">Auto follows the system.</p>
            </div>

            <div class="grid gap-3">
                <span class="label">Accent color</span>
                <div class="flex flex-wrap items-center gap-2" aria-label="Accent presets">
                    {#each accentPresets as preset (preset.label)}
                        {@const selected = same(accent(), preset.value)}
                        <button
                            type="button"
                            class={[
                                'flex size-8 items-center justify-center rounded-full border-2 transition-transform hover:scale-110',
                                selected ? 'border-fg' : 'border-transparent'
                            ]}
                            style:background={accentHex(preset.value ?? DEFAULT_ACCENT)}
                            title={preset.label}
                            aria-label="Use the {preset.label.toLowerCase()} accent"
                            aria-pressed={selected}
                            onclick={() => setAccent(preset.value)}>
                            {#if selected}<Icon icon={check} class="size-4 text-black/70" />{/if}
                        </button>
                    {/each}
                </div>

                <div class="flex flex-wrap items-end gap-3">
                    <label class="control-box flex h-8 items-center gap-2 pr-2 pl-1">
                        <input
                            type="color"
                            class="h-6 w-8 cursor-pointer border-0 bg-transparent p-0"
                            aria-label="Pick the accent color"
                            value={accentHex(shown)}
                            oninput={(event) => setAccentHex(event.currentTarget.value)} />
                        <input
                            class="w-20 bg-transparent font-mono text-[13px] uppercase outline-none"
                            aria-label="Accent color as hex"
                            spellcheck="false"
                            value={hexDraft ?? accentHex(shown)}
                            oninput={(event) => (hexDraft = event.currentTarget.value)}
                            onblur={() => {
                                if (hexDraft != null) setAccentHex(hexDraft);
                                hexDraft = null;
                            }}
                            onkeydown={(event) => {
                                if (event.key === 'Enter') event.currentTarget.blur();
                            }} />
                    </label>
                    {#each ['r', 'g', 'b'] as const as channel (channel)}
                        <label class="grid gap-1">
                            <span class="label">{channel.toUpperCase()}</span>
                            <input
                                class="control w-20 tabular-nums"
                                type="number"
                                min="0"
                                max="255"
                                value={shown[channel]}
                                onchange={(event) =>
                                    setChannel(channel, event.currentTarget.value)} />
                        </label>
                    {/each}
                </div>
                <p class="text-faint text-xs">
                    The light theme uses a darker shade of it, so text in it stays readable.
                </p>

                <div
                    class="border-line bg-panel flex flex-wrap items-center gap-4 rounded-lg border p-4">
                    <button type="button" class="btn btn-primary" tabindex="-1">
                        <Icon icon={play} class="size-3.5" /> Run
                    </button>
                    <span class="text-accent">A link</span>
                    <span class="selected-row rounded-md px-2.5 py-1">A selected entry</span>
                    <span class="text-faint ml-auto text-xs">Preview</span>
                </div>
            </div>
        </section>

        <section class="grid gap-5" id="job-services">
            <div>
                <h2 class="eyebrow">Job services</h2>
                <p class="text-muted mt-1 text-xs">
                    Each runs jobs on its own machine and keeps their results there. The app's
                    <code>--runtime</code>
                    options give the defaults; what is added, removed or renamed here is remembered in
                    this browser.
                </p>
            </div>

            <div class="grid gap-2">
                <span class="label">A run goes to</span>
                <div
                    class="border-line bg-raised inline-flex w-fit rounded-md border p-0.5"
                    role="radiogroup"
                    aria-label="How a run picks its job service">
                    {#each Object.entries(pickLabels) as [value, label] (value)}
                        <button
                            type="button"
                            role="radio"
                            aria-checked={pickMode() === value}
                            class={[
                                'rounded px-3 py-1 transition-colors',
                                pickMode() === value
                                    ? 'bg-accent-soft text-accent font-medium'
                                    : 'text-muted hover:text-fg'
                            ]}
                            onclick={() => setPickMode(value as PickMode)}>
                            {label}
                        </button>
                    {/each}
                </div>
                <p class="text-faint text-xs">
                    Least busy is the connected service hosting the setup's solver with the fewest
                    jobs per worker, then the lowest machine load. The Run button's menu picks one
                    by hand either way.
                </p>
            </div>

            <ul class="grid gap-2" aria-label="Job services">
                {#each jobServices() as service (service.url)}
                    {@const status = service.status}
                    <li class="border-line bg-panel grid gap-2 rounded-lg border p-3">
                        <div class="flex items-center gap-2">
                            <span
                                class={[
                                    'size-2 shrink-0 rounded-full',
                                    service.connection.status === 'online' && 'bg-ok',
                                    service.connection.status === 'connecting' &&
                                        'bg-warn animate-pulse',
                                    service.connection.status === 'offline' && 'bg-danger'
                                ]}
                                title={service.connection.status}>
                            </span>
                            <input
                                class="control min-w-0 flex-1"
                                aria-label="Name of the job service at {service.url}"
                                placeholder={status?.name ?? service.url}
                                value={givenName(service.url)}
                                onchange={(event) =>
                                    renameJobService(service.url, event.currentTarget.value)} />
                            <button
                                type="button"
                                class="btn btn-ghost px-1.5"
                                title="Remove this job service from the list"
                                aria-label="Remove the job service at {service.url}"
                                onclick={() => removeJobService(service.url)}>
                                <Icon icon={trash} class="size-3.5" />
                            </button>
                        </div>
                        <div class="text-muted grid gap-0.5 pl-4 text-xs">
                            <span class="font-mono">
                                {service.url}{service.connection.serverVersion
                                    ? ` · v${service.connection.serverVersion}`
                                    : ''}{service.fromApp ? ' · from the app' : ''}
                            </span>
                            {#if service.connection.status === 'offline'}
                                <span class="text-warn">Unreachable, retrying</span>
                            {:else if status}
                                <span>
                                    {describeLoad(status)}{memory(status.machine.memory_available)
                                        ? ` · ${memory(status.machine.memory_available)} of ${memory(status.machine.memory_total)} memory free`
                                        : ''}
                                </span>
                            {/if}
                        </div>
                    </li>
                {:else}
                    <li class="text-warn text-sm">No job service; add one to run jobs.</li>
                {/each}
            </ul>

            <form class="grid gap-1" onsubmit={add}>
                <div class="flex gap-2">
                    <input
                        class="control flex-1 font-mono"
                        aria-label="Address of a job service to add"
                        placeholder="http://host:8082"
                        bind:value={newService} />
                    <button type="submit" class="btn btn-secondary" disabled={!newService.trim()}>
                        Add
                    </button>
                </div>
                {#if addError}<p class="text-danger text-xs">{addError}</p>{/if}
            </form>
        </section>

        <section class="grid gap-3" id="license">
            <div>
                <h2 class="eyebrow">License</h2>
                <p class="text-muted mt-1 text-xs">
                    What this copy of Odezva may be used for, as the project editor gives it.
                </p>
            </div>
            {#if licenseInfo()}
                {@const info = licenseInfo()!}
                <p class="text-sm">
                    Odezva is licensed under the
                    <a
                        href={info.url}
                        target="_blank"
                        rel="noreferrer"
                        class="text-accent hover:underline">
                        {info.name}
                    </a>
                    : free for noncommercial purposes, such as personal study, research, hobby
                    projects and use by schools, charities, public research and government. Any
                    commercial use needs a separate license from the licensor.
                </p>
                <p class="text-muted text-xs">{info.notice}</p>
                <p class="text-muted text-xs">
                    This copy: version {info.version}, commit {info.commit}.
                </p>
                <details class="text-xs">
                    <summary class="text-muted hover:text-fg cursor-pointer">
                        The full terms
                    </summary>
                    <pre
                        class="bg-panel border-line mt-2 max-h-96 overflow-auto rounded border p-3 whitespace-pre-wrap">{info.text}</pre>
                </details>
            {:else}
                <p class="text-muted text-xs">Shown once the project editor is reachable.</p>
            {/if}
        </section>
    </div>
</div>
