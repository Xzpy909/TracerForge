<script lang="ts">
  /* One of several videos that are added at once. */
  import { exists } from '../lib/api.ts';
  import { app } from '../lib/app.svelte.ts';
  import type { Batch, Row } from '../lib/batch.svelte.ts';
  import { keptLanguages } from '../lib/container.ts';
  import type { NameParts } from '../lib/names.ts';
  import Name from './Name.svelte';

  let { batch, row, parts }: { batch: Batch; row: Row; parts?: NameParts } = $props();

  const { opening, project, problem, notes, extras } = $derived(row);

  const kept = (kind: 'audio' | 'subtitle') =>
    project ? keptLanguages(project.file, project.tracks, kind).join(' ') || '–' : '';

  const target = $derived(project?.targetFile);
  $effect(() => {
    if (!target) return;
    let isWanted = true;
    void exists(target).then((isThere) => {
      if (isWanted) row.isThere = isThere;
    });
    return () => (isWanted = false);
  });

  const state = $derived.by(() => {
    if (opening.phase === 'waiting') return '';
    return opening.phase === 'frames' ? `Reading ${Math.floor(opening.done * 100)}%` : 'Reading';
  });
</script>

<label class={{ off: !row.isOn || problem || row.isSkipped }}>
  <input
    type="checkbox"
    bind:checked={
      () => row.isOn,
      (isOn) => {
        row.isOn = isOn;
        void app.readBatch(batch);
      }
    }
  />
  <span class="what">
    <Name name={opening.name} {parts} title={opening.path} />
    {#if problem}<span class="problem">{problem}</span>
    {:else if notes.length || row.isThere || extras.length}
      <span class="notes">
        {#each notes as note (note)}<span>{note}</span>{/each}
        {#if row.isThere}
          <span>{row.isSkipped ? 'Encoded already, skipped' : 'Replaces the encoded file'}</span>
        {/if}
        {#if extras.length}
          <span class="muted" title={extras.join('\n')}>
            + {extras.length} {extras.length === 1 ? 'file' : 'files'} with the same name
          </span>
        {/if}
      </span>
    {/if}
  </span>
  {#if project}
    <span class="mono cut" title={kept('audio')}>{kept('audio')}</span>
    <span class="mono cut" title={kept('subtitle')}>{kept('subtitle')}</span>
  {:else if !problem && row.isOn}<span class="mono muted state">{state}</span>{/if}
</label>

<style>
  /* The same columns as the line above all rows. */
  label {
    display: grid;
    min-height: 31px;
    align-items: center;
    padding: 0 16px;
    cursor: pointer;
    gap: 12px;
    grid-template-columns: var(--columns);
  }

  label:hover {
    background: var(--card);
  }

  .what {
    display: grid;
    padding: 5px 0;
  }

  .off > :not(input) {
    opacity: 0.55;
  }

  .notes {
    display: flex;
    flex-wrap: wrap;
    color: var(--warm);
    font-size: 12px;
    gap: 0 14px;
  }

  .problem {
    color: #ff8f8f;
    font-size: 12px;
  }

  .state {
    grid-column: span 2;
  }
</style>
