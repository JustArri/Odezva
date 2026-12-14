/** Which tab the bottom panel shows; shared so actions can switch it. */
const state = $state({ bottomTab: 'jobs' as 'issues' | 'jobs' });

export const ui = {
    get bottomTab() {
        return state.bottomTab;
    },
    set bottomTab(tab: 'issues' | 'jobs') {
        state.bottomTab = tab;
    }
};
