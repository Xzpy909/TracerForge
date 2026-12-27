<script lang="ts">
  import { actions } from '../lib/container.ts';
  import type { Project } from '../lib/project.svelte.ts';

  let { project }: { project: Project } = $props();

  const RATES = [64, 96, 128, 160, 192, 256, 320, 448];
</script>

{#if project.tracks.length}
  <section>
    {#each project.tracks as track, place (place)}
      {const info = $derived(project.file.tracks[place])}
      <div class={{ off: track.action === 'Remove' }}>
        <span>{info.kind === 'audio' ? 'Audio' : 'Subtitle'}</span>
        <span class="mono muted">{track.language}</span>
        <span class="cut">{track.name} <span class="mono muted">{info.codec}</span></span>
        <select aria-label="What to do with this track" bind:value={track.action}>
          {#each actions(info) as action (action)}<option>{action}</option>{/each}
        </select>
        {#if track.action === 'Opus'}
          <select class="mono" aria-label="Opus bitrate" bind:value={track.kbps}>
            {#each RATES as rate (rate)}<option value={rate}>{rate}k</option>{/each}
          </select>
        {/if}
      </div>
    {/each}
  </section>
{/if}

<style>
  section {
    overflow: auto;
    max-height: 168px;
    padding: 7px 12px 8px;
    border-top: 1px solid var(--line);
    background: var(--panel);
  }

  div {
    display: grid;
    min-height: 32px;
    grid-template-columns: 58px 34px minmax(0, 1fr) 130px 84px;
    align-items: center;
    gap: 10px;
  }

  .off > span {
    opacity: 0.5;
  }

  .cut .mono {
    margin-left: 6px;
  }
</style>
