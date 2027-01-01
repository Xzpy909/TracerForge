<script lang="ts">
  import { app } from '../lib/app.svelte.ts';
  import Icon from './Icon.svelte';
  import JobCard from './JobCard.svelte';
  import UpdateCard from './UpdateCard.svelte';
  import type { Opening } from '../lib/opening.svelte.ts';
  import type { Project } from '../lib/project.svelte.ts';

  /** Those that are not open yet. */
  const coming = $derived(
    app.openings.filter(
      ({ path, isPending, phase }) =>
        (isPending || phase === 'failed') && !app.projects.some(({ file }) => file.path === path),
    ),
  );

  function stateOf({ phase, done }: Opening): string {
    if (phase === 'waiting') return 'Waiting';
    if (phase === 'failed') return 'Not opened';
    return phase === 'frames' ? `Reading ${Math.floor(done * 100)}%` : 'Opening';
  }

  function checksOf({ file }: Project): string {
    const opening = app.openings.find(({ path }) => path === file.path);
    return opening?.phase === 'checks' ? `Checking ${opening.checked}/${opening.places}` : '';
  }
</script>

<aside>
  <div class="title">Files <b>{app.projects.length}</b></div>
  <div class="files">
    {#each app.projects as project (project.id)}
      <div class={['file', { open: project === app.current }]}>
        <button title={project.file.path} onclick={() => app.select(project)}>
          <span class="picture" style:background-image={project.thumbnail && `url(${project.thumbnail})`}
          ></span>
          <span class="text">
            <span class="cut">{project.file.name}</span>
            <span class="mono muted cut">{checksOf(project) || project.file.video.codec}</span>
          </span>
        </button>
        <button class="quiet close" title="Close" onclick={() => app.close(project)}>
          <Icon name="close" size={12} />
        </button>
      </div>
    {/each}
    {#each coming as opening (opening.path)}
      <div class="file">
        <button title={opening.path} onclick={() => (app.showsOpening = true)}>
          <span class="text coming">
            <span class="cut">{opening.name}</span>
            <span class={['mono muted cut', { failed: opening.phase === 'failed' }]}>{stateOf(opening)}</span>
            {#if opening.isReading}
              <span class="bar"><i style:width="{opening.isPast('frames') ? 100 : opening.done * 100}%"></i></span>
            {/if}
          </span>
        </button>
      </div>
    {/each}
  </div>
  <div class="title jobs">
    Jobs <b class="grow">{app.jobs.length}</b>
    {#if app.hasWork}
      <button class="link" onclick={() => app.runJobs(!app.isRunning)}>
        {app.isRunning ? 'Pause' : 'Start'}
      </button>
    {/if}
  </div>
  <div class="list">
    {#each app.jobs as job (job.id)}<JobCard {job} />{/each}
  </div>
  <UpdateCard />
</aside>

<style>
  aside {
    display: flex;
    min-height: 0;
    flex-direction: column;
    border-right: 1px solid var(--line);
    background: var(--panel);
  }

  .title {
    display: flex;
    align-items: center;
    padding: 12px 12px 8px;
    color: var(--muted);
    font-size: 12px;
    gap: 8px;
  }

  .title b {
    color: #e6e6e6;
  }

  .jobs {
    padding-top: 16px;
  }

  .files {
    display: flex;
    overflow: auto;
    max-height: 60%;
    flex: none;
    flex-direction: column;
    padding: 0 8px;
    gap: 5px;
  }

  .file {
    position: relative;
    flex: none;
  }

  .file > button:first-child {
    display: flex;
    width: 100%;
    align-items: center;
    padding: 5px;
    border-color: var(--line);
    border-radius: 9px;
    background: var(--card);
    gap: 9px;
    text-align: left;
  }

  .open > button:first-child {
    border-color: #6b6b72;
    background: #38383d;
  }

  .picture {
    width: 54px;
    height: 34px;
    flex: none;
    border-radius: 5px;
    background: #161618 center / cover;
  }

  .text {
    min-width: 0;
  }

  .text .cut {
    display: block;
    font-size: 12px;
  }

  .text .mono {
    font-size: 11px;
  }

  .coming {
    flex: 1;
    padding: 1px 4px;
  }

  .failed {
    color: var(--warm);
  }

  .bar {
    display: block;
    overflow: hidden;
    height: 3px;
    margin: 5px 0 2px;
    border-radius: 2px;
    background: #151517;
  }

  .bar i {
    display: block;
    height: 3px;
    background: #d4d4d8;
  }

  .close {
    position: absolute;
    top: 4px;
    right: 4px;
    display: none;
    padding: 4px;
    background: #38383d;
  }

  .file:hover .close,
  .close:focus-visible {
    display: block;
  }

  .list {
    display: flex;
    overflow: auto;
    min-height: 0;
    flex: 1;
    flex-direction: column;
    padding: 0 8px 10px;
    gap: 5px;
  }
</style>
