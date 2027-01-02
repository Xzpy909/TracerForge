<script lang="ts">
  import { app, progress } from '../lib/app.svelte.ts';
  import { splitNames } from '../lib/names.ts';
  import Icon from './Icon.svelte';
  import Name from './Name.svelte';
  import UpdateCard from './UpdateCard.svelte';
  import type { Opening } from '../lib/opening.svelte.ts';
  import type { Project } from '../lib/project.svelte.ts';

  /** Those that are not open yet. What becomes a job does not belong here. */
  const coming = $derived.by(() => {
    const isJob = (opening: Opening) =>
      app.batches.some(({ goal, rows }) => goal !== 'edit' && rows.some((row) => row.opening === opening));
    const waiting = app.batches
      .filter(({ goal }) => goal === 'edit')
      .flatMap(({ rows }) => rows.filter(({ isOpen }) => isOpen).map(({ opening }) => opening))
      .filter((opening) => !app.openings.includes(opening));
    return [...app.openings, ...waiting].filter(
      (opening) =>
        (opening.isPending || opening.phase === 'failed') &&
        !isJob(opening) &&
        !app.projects.some(({ file }) => file.path === opening.path),
    );
  });

  const names = $derived(app.projects.map(({ file }) => file.name).join('\n'));
  const parts = $derived(splitNames(names.split('\n')));
  const jobNames = $derived(app.jobs.map(({ name }) => name).join('\n'));
  const jobParts = $derived(splitNames(jobNames.split('\n')));

  function stateOf({ phase, done }: Opening): string {
    if (phase === 'waiting') return 'Waiting';
    if (phase === 'failed') return 'Not opened';
    return phase === 'frames' ? `Reading ${Math.floor(done * 100)}%` : 'Opening';
  }

  function checksOf({ file }: Project): string {
    const opening = app.openings.find(({ path }) => path === file.path);
    if (opening?.phase !== 'checks') return '';
    return opening.places ? `Checking ${opening.checked}/${opening.places}` : 'Not checked yet';
  }
</script>

<aside>
  <div class="title">
    Files <b class="grow">{app.projects.length}</b>
    {#if app.projects.length > 1}
      <button class="link" title="Make jobs of all files, with one template" onclick={() => app.batchOpen()}>
        Add all
      </button>
    {/if}
  </div>
  <div class="files">
    {#each app.projects as project (project.id)}
      <div class={['file', { open: project === app.current }]}>
        <button title={project.file.path} onclick={() => app.select(project)}>
          <span class="picture" style:background-image={project.thumbnail && `url(${project.thumbnail})`}
          ></span>
          <span class="text">
            <Name name={project.file.name} parts={parts.get(project.file.name)} />
            <span class="mono muted cut">
              {checksOf(project) || (project.jobId === null ? project.file.video.codec : 'Changing a job')}
            </span>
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
    Jobs <b class="grow">{app.waiting.length + (app.activeJob ? 1 : 0)}</b>
    {#if app.hasWork}
      <button class="link" onclick={() => app.runJobs(!app.isRunning)}>
        {app.isRunning ? 'Pause' : 'Start'}
      </button>
    {/if}
  </div>
  <button class="quiet now" onclick={() => (app.page = 'jobs')}>
    {#if app.activeJob}
      {const job = $derived(app.activeJob)}
      <Name name={job.name} parts={jobParts.get(job.name)} title={job.target} />
      <span class="bar"><i style:width="{progress(job) * 100}%"></i></span>
    {/if}
    <span class="muted">
      {[
        ...(app.waiting.length ? [`${app.waiting.length} waiting`] : []),
        ...(app.coming.length ? [`${app.coming.length} to read`] : []),
        ...(app.finished.length ? [`${app.finished.length} finished`] : []),
      ].join(', ') || 'None yet'}
    </span>
  </button>
  <span class="grow"></span>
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
    min-height: 0;
    flex: 0 1 auto;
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

  .now {
    display: grid;
    flex: none;
    padding: 6px 8px;
    margin: 0 4px;
    font-size: 12px;
    text-align: left;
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
</style>
