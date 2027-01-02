<script lang="ts">
  /* One line of the list of jobs. */
  import type { JobState } from '../lib/api.ts';
  import { app, isOver, progress } from '../lib/app.svelte.ts';
  import { duration, fileSize } from '../lib/format.ts';
  import type { NameParts } from '../lib/names.ts';
  import Icon from './Icon.svelte';
  import Name from './Name.svelte';

  interface Props {
    job: JobState;
    parts?: NameParts;
    /** Its place among those that wait, from 1. */
    place?: number;
    /** Whether the template is shown, because it is not the same for all. */
    hasTemplate?: boolean;
    onstop: (event: MouseEvent) => void;
  }
  let { job, parts, place = 0, hasTemplate = false, onstop }: Props = $props();

  const source = $derived(app.jobSources.get(job.id));
  const percent = $derived(`${(progress(job) * 100).toFixed(1)}%`);
  const isWaiting = $derived(job.phase === 'waiting');
  const isActive = $derived(!isOver(job) && !isWaiting);
  const text = $derived.by(() => {
    switch (job.phase) {
      case 'waiting':
        return job.isOn ? '' : 'Off';
      case 'reading':
        return 'Reading the source';
      case 'writing':
        return 'Writing the file';
      case 'done':
        return `${fileSize(job.bytes)}   ${duration(job.seconds)}`;
      case 'failed':
        return 'Failed';
      case 'cancelled':
        return 'Stopped';
    }
    return app.isRunning ? percent : `Paused   ${percent}`;
  });
</script>

<span class="lead">
  {#if isWaiting}
    <input
      type="checkbox"
      tabindex="-1"
      title={job.isOn ? 'Skip this job' : 'Let this job run'}
      aria-label="Run {job.name}"
      checked={job.isOn}
      onchange={(event) => app.switchJobs(app.picked.includes(job.id) ? app.picked : [job.id], event.currentTarget.checked)}
    />
    <span class="mono place">{job.isOn ? place : ''}</span>
  {:else if isActive}<Icon name={app.isRunning ? 'play' : 'pause'} size={14} isFilled />
  {:else if job.phase === 'done'}<Icon name="tick" size={14} />
  {:else}<span class="failed"><Icon name="close" size={13} /></span>{/if}
</span>
<span class={['text', { off: isWaiting && !job.isOn }]}>
  <Name name={job.name} {parts} title={job.target} />
</span>
{#if hasTemplate}<span class="cut muted template">{source?.template ?? source?.summary ?? ''}</span>{/if}
{#if isWaiting && source?.notes?.length}
  <span class="cut warm" title={source.notes.join('\n')}>{source.notes.join(', ')}</span>
{/if}
<span class={['mono status', { failed: job.phase === 'failed', now: isActive }]}>{text}</span>
<span class="acts">
  {#if isActive}
    <button class="quiet act" tabindex="-1" title="Stop this job" onclick={onstop}>
      <Icon name="close" size={12} />
    </button>
  {:else}
    {#if !isWaiting}
      <button class="quiet act hidden" tabindex="-1" title="Run again" onclick={() => app.runAgain([job.id])}>
        <Icon name="again" size={13} />
      </button>
    {/if}
    <button class="quiet act hidden" tabindex="-1" title="Remove job" onclick={() => app.removeJobs([job.id])}>
      <Icon name="close" size={12} />
    </button>
  {/if}
</span>
{#if isActive}<span class="bar"><i style:width={percent}></i></span>{/if}

<style>
  .lead {
    display: flex;
    width: 46px;
    flex: none;
    align-items: center;
    gap: 8px;
  }

  .text {
    min-width: 120px;
    flex: 1;
  }

  .off {
    opacity: 0.45;
  }

  .template {
    flex: 0 1 auto;
    max-width: 150px;
  }

  .warm {
    flex: 0 1 auto;
    max-width: 210px;
    color: var(--warm);
    font-size: 12px;
  }

  .status,
  .place {
    flex: none;
    color: var(--muted);
    font-size: 11.5px;
    white-space: pre;
  }

  .now {
    color: #e6e6e6;
  }

  .bar {
    position: absolute;
    right: 10px;
    bottom: 4px;
    left: 10px;
    overflow: hidden;
    height: 3px;
    border-radius: 2px;
    background: #151517;
  }

  .bar i {
    display: block;
    height: 3px;
    background: #d4d4d8;
  }

  .failed {
    color: #ff8f8f;
  }

  .acts {
    display: flex;
    flex: none;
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
</style>
