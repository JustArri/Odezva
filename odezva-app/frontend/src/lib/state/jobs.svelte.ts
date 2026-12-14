import * as api from '$lib/generated/api';
import type { JobId, JobView, Progress } from '$lib/generated/models';
import { onNotification, onResync } from './connection.svelte';

/** Every job the server keeps, newest first. */
const jobs = $state<JobView[]>([]);

export function allJobs(): JobView[] {
    return jobs;
}

export function activeJobs(): JobView[] {
    return jobs.filter((job) => job.state.type === 'queued' || job.state.type === 'running');
}

async function refresh() {
    const { data } = await api.listJobs();
    jobs.splice(0, jobs.length, ...data);
}

onResync(refresh);

function setProgress(id: JobId, progress: Progress) {
    const job = jobs.find((job) => job.id === id);
    if (job?.state.type === 'running') job.state.progress = progress;
}

onNotification((notification) => {
    if (notification.type === 'JobProgress') {
        setProgress(notification.data.job_id, notification.data.progress);
    } else if (notification.type === 'Job') {
        const job = notification.data;
        const index = jobs.findIndex((known) => known.id === job.id);
        if (index >= 0) {
            jobs[index] = { ...jobs[index], ...job };
        } else {
            jobs.unshift({ ...job, outdated: false });
        }
    }
});
