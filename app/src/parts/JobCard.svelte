<script lang="ts">
  import type { JobState } from '../lib/api.ts';
  import { app, isOver, progress, secondsLeft } from '../lib/app.svelte.ts';
  import { duration } from '../lib/format.ts';
  import Icon from './Icon.svelte';

  let { job, isShown = false }: { job: JobState; isShown?: boolean } = $props();

  const percent = $derived(`${(progress(job) * 100).toFixed(1)}%`);
  const isActive = $derived(!isOver(job) && job.phase !== 'waiting');
  const text = $derived.by(() => {
    switch (job.phase) {
      case 'waiting':
        return 'Waiting';
      case 'reading':
        return 'Reading the source';
      case 'writing':
        return 'Writing the file';
      case 'done':
        return 'Done';
      case 'failed':
        return 'Failed';
      case 'cancelled':
        return 'Cancelled';
    }
    const pass = job.passes > 1 ? `Pass ${job.pass} of ${job.passes} · ` : '';
    if (!app.isRunning) return `${pass}Paused at ${percent}`;
    if (job.pass < job.passes) return `${pass}${percent}`;
    return pass + (job.speed ? `${percent} · ${duration(secondsLeft(job))} left` : percent);
  });

  function show() {
    app.shownJob = job.id;
    app.page = 'jobs';
  }
</script>

<div class={['job', { shown: isShown }]}>
  <button class="open" title={job.target} onclick={show}>
    <span class="cut name">{job.name}</span>
    <span class="bar"><i style:width={percent}></i></span>
    <span class={['mono cut status', { failed: job.phase === 'failed' }]}>{text}</span>
  </button>
  <button
    class="quiet remove"
    title={isActive ? 'Cancel job' : 'Remove job'}
    onclick={() => app.removeJob(job.id)}
  >
    <Icon name="close" size={12} />
  </button>
</div>

<style>
  .job {
    position: relative;
    flex: none;
  }

  .open {
    display: grid;
    width: 100%;
    padding: 7px 9px;
    border-color: var(--line);
    border-radius: 9px;
    background: var(--card);
    text-align: left;
  }

  .shown .open {
    border-color: #6b6b72;
    background: #38383d;
  }

  .name {
    padding-right: 22px;
    font-size: 12px;
  }

  .bar {
    overflow: hidden;
    height: 3px;
    margin: 5px 0;
    border-radius: 2px;
    background: #151517;
  }

  .bar i {
    display: block;
    height: 3px;
    background: #d4d4d8;
  }

  .status {
    color: var(--muted);
    font-size: 11px;
  }

  .failed {
    color: #ff8f8f;
  }

  .remove {
    position: absolute;
    top: 6px;
    right: 6px;
    padding: 4px;
    color: var(--muted);
  }
</style>
