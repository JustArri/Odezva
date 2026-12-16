<script lang="ts">
    import Icon from '@iconify/svelte';
    import check from '@iconify-icons/lucide/check';
    import play from '@iconify-icons/lucide/play';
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
                    <span class="bg-accent-soft rounded-md px-2.5 py-1">A selected entry</span>
                    <span class="text-faint ml-auto text-xs">Preview</span>
                </div>
            </div>
        </section>
    </div>
</div>
