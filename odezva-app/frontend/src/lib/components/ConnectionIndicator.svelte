<script lang="ts">
    import { editor, type ConnectionStatus } from '$lib/state/connection.svelte';
    import { jobServices, serviceLabel } from '$lib/state/jobServices.svelte';
    import { licenseInfo } from '$lib/state/license.svelte';

    const connections = $derived([editor, ...jobServices().map((service) => service.connection)]);

    type Shown = {
        service: string;
        url: string;
        status: ConnectionStatus;
        serverVersion: string | null;
    };

    function label(connection: Shown): string {
        const title =
            connection.service === 'editor'
                ? 'Project editor'
                : `Job service ${serviceLabel(connection.url)}`;
        return {
            connecting: `${title}: connecting…`,
            online: `${title}: connected${connection.serverVersion ? ` · v${connection.serverVersion}` : ''} · ${connection.url}`,
            offline: `${title} unreachable at ${connection.url}, retrying`
        }[connection.status];
    }

    const online = $derived(connections.filter((c) => c.status === 'online').length);
    const offline = $derived(connections.filter((c) => c.status === 'offline').length);
    const overall = $derived(
        online === connections.length
            ? 'online'
            : offline === connections.length
              ? 'offline'
              : offline > 0
                ? 'partial'
                : 'connecting'
    );
    const summary = $derived(
        {
            online: 'Connected',
            offline: 'No service reachable',
            partial: `${offline} of ${connections.length} services unreachable`,
            connecting: 'Connecting…'
        }[overall]
    );
</script>

<div
    class="text-muted flex items-center gap-2 text-xs"
    title={[
        ...connections.map(label),
        ...(licenseInfo()
            ? [`Licensed under the ${licenseInfo()!.name}: noncommercial use only`]
            : [])
    ].join('\n')}
    aria-live="polite">
    <span
        class={[
            'size-2 rounded-full',
            overall === 'online' && 'bg-ok',
            overall === 'partial' && 'bg-warn',
            overall === 'connecting' && 'bg-warn animate-pulse',
            overall === 'offline' && 'bg-danger'
        ]}>
    </span>
    <span class="hidden md:inline">{summary}</span>
</div>
