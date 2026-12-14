<script lang="ts">
    import { connection } from '$lib/state/connection.svelte';

    const label = $derived(
        {
            connecting: 'Connecting…',
            online: `Connected${connection.version ? ` · v${connection.version}` : ''}`,
            offline: 'Server unreachable, retrying'
        }[connection.status]
    );
</script>

<div class="text-muted flex items-center gap-2 text-xs" title={label} aria-live="polite">
    <span
        class={[
            'size-2 rounded-full',
            connection.status === 'online' && 'bg-ok',
            connection.status === 'connecting' && 'bg-warn animate-pulse',
            connection.status === 'offline' && 'bg-danger'
        ]}>
    </span>
    <span class="hidden md:inline">{label}</span>
</div>
