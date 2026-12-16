<script lang="ts">
    import Icon from '@iconify/svelte';
    import check from '@iconify-icons/lucide/check';
    import minus from '@iconify-icons/lucide/minus';
    import {
        Boundary,
        Dimension,
        ExcitationType,
        OutputType,
        SignalType,
        type Capabilities,
        type SolverInfo
    } from '$lib/generated/runtime/models';
    import { runtime } from '$lib/state/connection.svelte';
    import { solvers, solversLoaded } from '$lib/state/solvers.svelte';
    import { describeKind, describeSiDefault } from '$lib/settings';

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
                    s_parameters: 'S-parameters',
                    energy_balance: 'Energy balance'
                },
                (c) => c.outputs
            )
        }
    ];

    const list = $derived(solvers());
    const columns = $derived(`minmax(14rem, 1fr) repeat(${list.length}, minmax(8rem, 12rem))`);
</script>

<svelte:head>
    <title>Solvers · Odezva</title>
</svelte:head>

{#snippet mark(on: boolean, solver: SolverInfo, row: string)}
    <span
        class={['flex justify-center', on ? 'text-ok' : 'text-faint']}
        title="{solver.name} {on ? 'supports' : 'does not support'} {row.toLowerCase()}">
        <Icon icon={on ? check : minus} class="size-4" />
        <span class="sr-only">{on ? 'yes' : 'no'}</span>
    </span>
{/snippet}

<div class="overflow-auto">
    <div class="mx-auto grid max-w-5xl gap-8 px-6 py-8">
        <div>
            <h1 class="text-lg font-semibold">Solvers</h1>
            <p class="text-muted mt-1 text-xs">
                Run by the job service at {runtime.url}{runtime.serverVersion
                    ? ` · v${runtime.serverVersion}`
                    : ''}. Each solver reports what it supports; a job that uses anything else is
                refused.
            </p>
        </div>

        {#if runtime.status === 'offline' && !solversLoaded()}
            <p class="text-warn text-sm">The job service is unreachable.</p>
        {:else if !solversLoaded()}
            <p class="text-muted text-sm">Loading…</p>
        {:else if !list.length}
            <p class="text-muted text-sm">The job service has no solvers.</p>
        {:else}
            <section class="grid gap-3 sm:grid-cols-2">
                {#each list as solver (solver.id)}
                    <article
                        class="border-line bg-panel grid content-start gap-1 rounded-md border p-4">
                        <div class="flex items-baseline gap-2">
                            <h2 class="font-medium">{solver.name}</h2>
                            <span class="text-faint text-xs">v{solver.version}</span>
                        </div>
                        <div class="text-muted text-xs">
                            <code>{solver.id}</code>
                        </div>
                        <p class="mt-1 text-sm">{solver.description}</p>
                        {#if solver.settings.length}
                            <table class="mt-2 w-full text-xs">
                                <caption class="eyebrow mb-1 text-left">Settings</caption>
                                <tbody>
                                    {#each solver.settings as spec (spec.key)}
                                        <tr class="border-line border-t" title={spec.description}>
                                            <td class="py-1 pr-2 align-top">
                                                <div>{spec.label}</div>
                                                <code class="text-faint">{spec.key}</code>
                                            </td>
                                            <td class="text-muted py-1 pr-2 align-top">
                                                {describeKind(spec)}
                                                {#if spec.when}
                                                    <div class="text-faint">
                                                        when {spec.when.key} is {spec.when.values.join(
                                                            ' or '
                                                        )}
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
                        {/if}
                    </article>
                {/each}
            </section>

            <section class="grid gap-2" aria-label="Capabilities">
                <h2 class="eyebrow">Capabilities</h2>
                <div class="border-line overflow-x-auto rounded-md border" role="table">
                    <div
                        class="bg-raised border-line grid items-end border-b px-3 py-2 text-xs font-medium"
                        style:grid-template-columns={columns}
                        role="row">
                        <span role="columnheader"></span>
                        {#each list as solver (solver.id)}
                            <span class="text-center" role="columnheader">{solver.name}</span>
                        {/each}
                    </div>
                    {#each groups as group (group.title)}
                        <div
                            class="text-faint border-line border-b px-3 pt-3 pb-1 text-[11px] font-medium tracking-wide uppercase"
                            role="row">
                            <span role="rowheader">{group.title}</span>
                        </div>
                        {#each group.rows as row (row.label)}
                            <div
                                class="hover:bg-hover grid items-center px-3 py-1.5 text-sm"
                                style:grid-template-columns={columns}
                                role="row">
                                <span role="rowheader">{row.label}</span>
                                {#each list as solver (solver.id)}
                                    <span role="cell">
                                        {@render mark(
                                            row.has(solver.capabilities),
                                            solver,
                                            row.label
                                        )}
                                    </span>
                                {/each}
                            </div>
                        {/each}
                    {/each}
                </div>
            </section>
        {/if}
    </div>
</div>
