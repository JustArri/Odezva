<script lang="ts">
    import Icon from '@iconify/svelte';
    import check from '@iconify-icons/lucide/check';
    import chevronRight from '@iconify-icons/lucide/chevron-right';
    import minus from '@iconify-icons/lucide/minus';
    import {
        Boundary,
        Dimension,
        ExcitationType,
        OutputType,
        ShapeKind,
        SignalType,
        type Capabilities,
        type MesherInfo,
        type SettingSpec,
        type SolverInfo
    } from '$lib/generated/runtime/models';
    import { jobServices, serviceLabel } from '$lib/state/jobServices.svelte';
    import {
        mesherById,
        meshers,
        solverHosts,
        solvers,
        solversLoaded
    } from '$lib/state/solvers.svelte';
    import { describeKind, describeSiDefault } from '$lib/settings';
    import { onMount } from 'svelte';

    type Row = { label: string; has: (capabilities: Capabilities) => boolean };
    type Group = { title: string; rows: Row[] };

    const among = <T,>(
        values: Record<string, T>,
        labels: Record<string, string>,
        pick: (capabilities: Capabilities) => T[]
    ): Row[] =>
        Object.values(values).map((value) => ({
            label: labels[value as string] ?? String(value),
            has: (capabilities) => pick(capabilities).includes(value)
        }));

    // Built from the generated enums, so new values show up as rows.
    const groups: Group[] = [
        {
            title: 'Dimensions',
            rows: among(Dimension, { one: '1D', two: '2D', three: '3D' }, (c) => c.dimensions)
        },
        {
            title: 'Shapes',
            rows: among(
                ShapeKind,
                {
                    box: 'Box (rectangle in 2D)',
                    polygon: 'Polygon',
                    circle: 'Circle',
                    ellipse: 'Ellipse',
                    ring: 'Ring and arc'
                },
                (c) => c.shapes ?? ['box']
            )
        },
        {
            title: 'Geometry',
            rows: [
                { label: 'Booleans', has: (c) => !!c.booleans },
                { label: 'Sheets', has: (c) => !!c.sheets },
                { label: 'Thin wires', has: (c) => !!c.wires }
            ]
        },
        {
            title: 'Boundaries',
            rows: among(
                Boundary,
                { electric: 'Electric', magnetic: 'Magnetic', open: 'Open', periodic: 'Periodic' },
                (c) => c.boundaries
            )
        },
        {
            title: 'Materials',
            rows: [
                { label: 'Varying in time ($t)', has: (c) => c.time_varying_materials },
                { label: 'Varying in space ($x, $y, $z)', has: (c) => c.space_varying_materials },
                { label: 'Dispersion (Debye, Lorentz, Drude)', has: (c) => c.dispersion },
                { label: 'Loss tangent', has: (c) => c.loss_tangent },
                { label: 'Anisotropic', has: (c) => !!c.anisotropic_materials },
                { label: 'Lossy metal', has: (c) => !!c.lossy_metal },
                { label: 'Nonlinear (χ⁽²⁾, χ⁽³⁾)', has: (c) => !!c.nonlinear_materials },
                { label: 'Dispersion table', has: (c) => !!c.dispersion_tables }
            ]
        },
        {
            title: 'Elements',
            rows: [
                { label: 'Lumped RLC', has: (c) => !!c.lumped_elements },
                { label: 'Diode', has: (c) => !!c.diodes },
                { label: 'Touchstone block', has: (c) => !!c.touchstone_blocks },
                { label: 'Circuit (netlist)', has: (c) => !!c.circuits }
            ]
        },
        {
            title: 'Excitations',
            rows: [
                ...among(
                    ExcitationType,
                    {
                        plane_wave: 'Plane wave',
                        waveguide_port: 'Waveguide port',
                        discrete_port: 'Discrete port',
                        voltage_source: 'Voltage source',
                        current_source: 'Current source',
                        current_density: 'Current density',
                        field_source: 'Field source'
                    },
                    (c) => c.excitations
                ),
                { label: 'Several solved together', has: (c) => c.simultaneous ?? false }
            ]
        },
        {
            title: 'Signals',
            rows: among(
                SignalType,
                {
                    gaussian: 'Gaussian',
                    modulated_gaussian: 'Modulated Gaussian',
                    gaussian_pulse: 'Gaussian pulse',
                    ricker: 'Ricker wavelet',
                    tone_burst: 'Tone burst',
                    sine: 'Sine',
                    expression: 'Expression'
                },
                (c) => c.signals
            )
        },
        {
            title: 'Outputs',
            rows: among(
                OutputType,
                {
                    field_probe: 'Field probe',
                    field_monitor_frequency: 'Field monitor at a frequency',
                    field_monitor_times: 'Field monitor at times',
                    surface_monitor: 'Surface current and charge',
                    voltage: 'Voltage',
                    current: 'Current',
                    s_parameters: 'S-parameters',
                    energy_balance: 'Energy balance',
                    port_signals: 'Port signals',
                    far_field: 'Far field'
                },
                (c) => c.outputs
            )
        }
    ];

    const list = $derived(solvers());
    const services = $derived(jobServices());
    const allOffline = $derived(
        services.every((service) => service.connection.status === 'offline')
    );
    const mesherList = $derived(meshers());

    const dimensionLabels: Record<string, string> = { one: '1D', two: '2D', three: '3D' };
    const cellLabels: Record<string, string> = {
        rectilinear: 'Rectilinear cells',
        tetrahedral: 'Tetrahedral cells'
    };

    /** What a mesher can do, as short phrases. */
    function mesherTraits(mesher: MesherInfo): string[] {
        const { capabilities } = mesher;
        return [
            capabilities.dimensions.map((d) => dimensionLabels[d] ?? d).join(', '),
            cellLabels[capabilities.cells] ?? capabilities.cells,
            capabilities.graded ? 'Graded: each region as fine as its material needs' : 'Uniform',
            capabilities.conforming
                ? 'Geometry edges on mesh nodes'
                : 'Geometry edges may fall inside cells'
        ];
    }

    /** Which cards are open, by their element id; all start closed. */
    let open = $state<Record<string, boolean>>({});
    const cardIds = $derived([
        ...list.map((solver) => `solver-${solver.id}`),
        ...mesherList.map((mesher) => `mesher-${mesher.id}`)
    ]);
    const allOpen = $derived(cardIds.length > 0 && cardIds.every((id) => open[id]));

    function setAll(value: boolean) {
        open = Object.fromEntries(cardIds.map((id) => [id, value]));
    }

    /** Opens the card a link points at, such as `#mesher-rectilinear_1d`. */
    function openTarget(hash: string) {
        const id = decodeURIComponent(hash.replace(/^#/, ''));
        if (id) open[id] = true;
    }

    onMount(() => openTarget(location.hash));

    /** A one-line summary of what a solver handles, for its closed card. */
    function summary(capabilities: Capabilities): string {
        const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
        return [
            capabilities.dimensions.map((d) => dimensionLabels[d] ?? d).join(', '),
            count(capabilities.excitations.length, 'excitation', 'excitations'),
            count(capabilities.outputs.length, 'output', 'outputs')
        ].join(' · ');
    }

    /** A group's rows the solver supports, and those it does not. */
    function split(group: Group, capabilities: Capabilities): [string[], string[]] {
        const rows = group.rows;
        return [
            rows.filter((row) => row.has(capabilities)).map((row) => row.label),
            rows.filter((row) => !row.has(capabilities)).map((row) => row.label)
        ];
    }
</script>

<svelte:head>
    <title>Solvers · Odezva</title>
</svelte:head>

{#snippet settingsTable(settings: SettingSpec[])}
    <table class="mt-2 w-full text-xs">
        <caption class="eyebrow mb-1 text-left">Settings</caption>
        <tbody>
            {#each settings as spec (spec.key)}
                <tr class="border-line border-t" title={spec.description}>
                    <td class="py-1 pr-2 align-top">
                        <div>{spec.label}</div>
                        <code class="text-faint">{spec.key}</code>
                    </td>
                    <td class="text-muted py-1 pr-2 align-top">
                        {describeKind(spec)}
                        {#if spec.when}
                            <div class="text-faint">
                                when {spec.when.key} is {spec.when.values.join(' or ')}
                            </div>
                        {/if}
                    </td>
                    <td class="py-1 text-right align-top tabular-nums">
                        {describeSiDefault(spec)}
                    </td>
                </tr>
            {/each}
        </tbody>
    </table>
{/snippet}

{#snippet capabilityList(solver: SolverInfo)}
    <section class="grid content-start gap-2" aria-label="{solver.name} capabilities">
        <h3 class="eyebrow">Capabilities</h3>
        {#each groups as group (group.title)}
            {@const [has, lacks] = split(group, solver.capabilities)}
            <div class="grid gap-0.5 text-xs">
                <div class="text-faint text-[11px] font-medium tracking-wide uppercase">
                    {group.title}
                </div>
                <ul class="grid gap-0.5">
                    {#each has as label (label)}
                        <li class="flex items-center gap-1.5">
                            <Icon icon={check} class="text-ok size-3.5 shrink-0" />
                            {label}
                        </li>
                    {/each}
                    {#if lacks.length}
                        <li class="text-faint flex items-start gap-1.5">
                            <Icon icon={minus} class="mt-px size-3.5 shrink-0" />
                            <span>
                                <span class="sr-only">Not supported:</span>
                                {lacks.join(', ')}
                            </span>
                        </li>
                    {/if}
                </ul>
            </div>
        {/each}
    </section>
{/snippet}

<div class="relative [scrollbar-gutter:stable] overflow-auto">
    <div class="mx-auto grid max-w-5xl gap-8 px-6 py-8">
        <div class="flex items-start gap-4">
            <div class="flex-1">
                <h1 class="text-lg font-semibold">Solvers</h1>
                <p class="text-muted mt-1 text-xs">
                    Run by {services.length === 1
                        ? `the job service ${serviceLabel(services[0].url)}`
                        : `${services.length} job services`}
                    (see
                    <a class="hover:text-fg underline" href="/settings#job-services">Settings</a>
                    ). Each solver reports what it supports on its own card; a job that uses anything
                    else is refused.
                </p>
            </div>
            {#if list.length}
                <button type="button" class="btn shrink-0" onclick={() => setAll(!allOpen)}>
                    {allOpen ? 'Collapse all' : 'Expand all'}
                </button>
            {/if}
        </div>

        {#if !services.length}
            <p class="text-warn text-sm">No job service is configured.</p>
        {:else if allOffline && !solversLoaded()}
            <p class="text-warn text-sm">No job service is reachable.</p>
        {:else if !solversLoaded()}
            <p class="text-muted text-sm">Loading…</p>
        {:else if !list.length}
            <p class="text-muted text-sm">The job services have no solvers.</p>
        {:else}
            <section class="grid gap-3" aria-label="Solvers">
                {#each list as solver (solver.id)}
                    {@const id = `solver-${solver.id}`}
                    <details
                        {id}
                        bind:open={open[id]}
                        class="border-line bg-panel group rounded-md border">
                        <summary
                            class="hover:bg-hover grid cursor-pointer list-none gap-1 rounded-md p-4 [&::-webkit-details-marker]:hidden">
                            <div class="flex items-baseline gap-2">
                                <Icon
                                    icon={chevronRight}
                                    class="text-faint size-4 shrink-0 self-center transition-transform group-open:rotate-90" />
                                <h2 class="font-medium">{solver.name}</h2>
                                <span class="text-faint text-xs">v{solver.version}</span>
                                <code class="text-muted text-xs">{solver.id}</code>
                                <span class="text-muted ml-auto text-xs">
                                    {summary(solver.capabilities)}
                                </span>
                            </div>
                            <p class="pl-6 text-sm">{solver.description}</p>
                            {#if services.length > 1}
                                <p class="text-muted pl-6 text-xs">
                                    On {solverHosts(solver.id).map(serviceLabel).join(', ')}
                                </p>
                            {/if}
                        </summary>
                        <div class="grid gap-1 px-4 pb-4 pl-10">
                            {#if solver.mesher}
                                {@const mesher = mesherById(solver.mesher)}
                                <p class="text-muted text-xs">
                                    Its first settings are those of its mesher,
                                    <a
                                        class="hover:text-fg underline"
                                        href="#mesher-{solver.mesher}"
                                        onclick={() => openTarget(`#mesher-${solver.mesher}`)}>
                                        {mesher?.name ?? solver.mesher}
                                    </a>
                                </p>
                            {/if}
                            <div class="mt-2 grid gap-6 md:grid-cols-[minmax(12rem,1fr)_2fr]">
                                {@render capabilityList(solver)}
                                {#if solver.settings.length}
                                    <div>{@render settingsTable(solver.settings)}</div>
                                {/if}
                            </div>
                        </div>
                    </details>
                {/each}
            </section>

            {#if mesherList.length}
                <section class="grid gap-2" aria-label="Meshers">
                    <h2 class="eyebrow">Meshers</h2>
                    <div class="grid gap-3 sm:grid-cols-2">
                        {#each mesherList as mesher (mesher.id)}
                            {@const id = `mesher-${mesher.id}`}
                            <details
                                {id}
                                bind:open={open[id]}
                                class="border-line bg-panel group rounded-md border">
                                <summary
                                    class="hover:bg-hover grid cursor-pointer list-none gap-1 rounded-md p-4 [&::-webkit-details-marker]:hidden">
                                    <div class="flex items-baseline gap-2">
                                        <Icon
                                            icon={chevronRight}
                                            class="text-faint size-4 shrink-0 self-center transition-transform group-open:rotate-90" />
                                        <h3 class="font-medium">{mesher.name}</h3>
                                        <span class="text-faint text-xs">v{mesher.version}</span>
                                    </div>
                                    <div class="text-muted pl-6 text-xs">
                                        <code>{mesher.id}</code>
                                        · used by {list
                                            .filter((solver) => solver.mesher === mesher.id)
                                            .map((solver) => solver.name)
                                            .join(', ')}
                                    </div>
                                    <p class="pl-6 text-sm">{mesher.description}</p>
                                </summary>
                                <div class="grid gap-1 px-4 pb-4 pl-10">
                                    <ul class="grid gap-0.5 text-xs">
                                        {#each mesherTraits(mesher) as trait (trait)}
                                            <li class="flex items-center gap-1.5">
                                                <Icon icon={check} class="text-ok size-3.5" />
                                                {trait}
                                            </li>
                                        {/each}
                                    </ul>
                                    {#if mesher.settings.length}
                                        {@render settingsTable(mesher.settings)}
                                    {/if}
                                </div>
                            </details>
                        {/each}
                    </div>
                </section>
            {/if}
        {/if}
    </div>
</div>
