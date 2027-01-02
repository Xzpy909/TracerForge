<script lang="ts">
  import type { JobState } from '../lib/api.ts';
  import { app, isOver, progress, secondsLeft } from '../lib/app.svelte.ts';
  import { duration, fileSize } from '../lib/format.ts';
  import Icon from './Icon.svelte';

  interface Props {
    job: JobState;
    isSmall: boolean;
    /** Its place among those that wait, from 1. */
    place?: number;
    onstop: (event: MouseEvent) => void;
  }
  let { job, isSmall, place = 0, onstop }: Props = $props();

  const percent = $derived(`${(progress(job) * 100).toFixed(1)}%`);
  const isWaiting = $derived(job.phase === 'waiting');
  const isActive = $derived(!isOver(job) && !isWaiting);
  const text = $derived.by(() => {
    switch (job.phase) {
      case 'waiting':
        return app.jobSources.get(job.id)?.summary ?? 'Waiting';
      case 'reading':
        return 'Reading the source';
      case 'writing':
        return 'Writing the file';
      case 'done':
        return `Done · ${fileSize(job.bytes)} · ${duration(job.seconds)}`;
      case 'failed':
        return 'Failed';
      case 'cancelled':
        return 'Stopped';
    }
    const pass = job.passes > 1 ? `Pass ${job.pass} of ${job.passes} · ` : '';
    if (!app.isRunning) return `${pass}Paused at ${percent}`;
    if (job.pass < job.passes) return `${pass}${percent}`;
    return pass + (job.speed ? `${percent} · ${duration(secondsLeft(job))} left` : percent);
  });
</script>

{#if isWaiting}
  <input
    type="checkbox"
    tabindex="-1"
    title={job.isOn ? 'Skip this job' : 'Let this job run'}
    aria-label="Run {job.name}"
    checked={job.isOn}
    onchange={(event) => app.switchJobs(app.picked.includes(job.id) ? app.picked : [job.id], event.currentTarget.checked)}
  />
{/if}
<span class={['text', { off: isWaiting && !job.isOn }]}>
  <span class="cut name">{job.name}</span>
  {#if isActive}<span class="bar"><i style:width={percent}></i></span>{/if}
  {#if !isSmall || !isWaiting}
    <span class={['mono cut status', { failed: job.phase === 'failed' }]}>{text}</span>
  {/if}
</span>
{#if isActive}
  <button class="quiet act" tabindex="-1" title="Stop this job" onclick={onstop}>
    <Icon name="close" size={12} />
  </button>
{:else}
  {#if isWaiting}
    <span class="mono place">{job.isOn ? place : 'Off'}</span>
  {:else}
    <button class="quiet act hidden" tabindex="-1" title="Run again" onclick={() => app.runAgain([job.id])}>
      <Icon name="again" size={13} />
    </button>
  {/if}
  <button class="quiet act hidden" tabindex="-1" title="Remove job" onclick={() => app.removeJobs([job.id])}>
    <Icon name="close" size={12} />
  </button>
{/if}

<style>
  .text {
    display: grid;
    min-width: 0;
    flex: 1;
  }

  .off {
    opacity: 0.45;
  }

  .name {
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

  .status,
  .place {
    color: var(--muted);
    font-size: 11px;
  }

  .failed {
    color: #ff8f8f;
  }

  .act {
    padding: 4px;
    color: var(--muted);
  }

  .hidden {
    display: none;
  }

  :global(.job:hover) .hidden {
    display: block;
  }

  :global(.job:hover) .place {
    display: none;
  }
</style>
