import type { IconifyIcon } from '@iconify/svelte';
import settings from '@iconify-icons/lucide/settings';
import variable from '@iconify-icons/lucide/variable';
import palette from '@iconify-icons/lucide/palette';
import ruler from '@iconify-icons/lucide/ruler-dimension-line';
import boxes from '@iconify-icons/lucide/boxes';
import activity from '@iconify-icons/lucide/activity';
import radio from '@iconify-icons/lucide/radio-tower';
import scan from '@iconify-icons/lucide/scan-line';
import sliders from '@iconify-icons/lucide/sliders-horizontal';
import play from '@iconify-icons/lucide/play';
import chart from '@iconify-icons/lucide/chart-line';

/** The editors of a project, in navigation order. */
export const sections = [
    { id: 'project', label: 'Project', icon: settings },
    { id: 'parameters', label: 'Parameters', icon: variable },
    { id: 'materials', label: 'Materials', icon: palette },
    { id: 'domain', label: 'Domain', icon: ruler },
    { id: 'objects', label: 'Objects', icon: boxes },
    { id: 'signals', label: 'Signals', icon: activity },
    { id: 'excitations', label: 'Excitations', icon: radio },
    { id: 'outputs', label: 'Outputs', icon: scan },
    { id: 'setups', label: 'Setups', icon: sliders },
    { id: 'jobs', label: 'Jobs', icon: play },
    { id: 'results', label: 'Results', icon: chart }
] as const satisfies readonly { id: string; label: string; icon: IconifyIcon }[];

export type SectionId = (typeof sections)[number]['id'];

export function isSection(id: string): id is SectionId {
    return sections.some((section) => section.id === id);
}
