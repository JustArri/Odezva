<script lang="ts">
    import Icon from '@iconify/svelte';
    import sun from '@iconify-icons/lucide/sun';
    import moon from '@iconify-icons/lucide/moon';
    import monitor from '@iconify-icons/lucide/monitor';
    import { cycleTheme, theme } from '$lib/state/theme.svelte';

    const icon = $derived({ auto: monitor, light: sun, dark: moon }[theme()]);
</script>

<button
    type="button"
    class="text-muted hover:bg-hover hover:text-fg rounded p-1.5"
    title="Theme: {theme()} (click to change)"
    aria-label="Theme: {theme()}"
    onclick={cycleTheme}>
    <Icon {icon} class="size-4" />
</button>
