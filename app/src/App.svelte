<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { ask } from '@tauri-apps/plugin-dialog';
  import { type OpeningNews, installUpdate } from './lib/api.ts';
  import { app, secondsLeft } from './lib/app.svelte.ts';
  import { ENCODER_NAMES } from './lib/encoders.ts';
  import { clock, duration, frameRate } from './lib/format.ts';
  import BatchDialog from './parts/BatchDialog.svelte';
  import ContainerCard from './parts/ContainerCard.svelte';
  import ContainerDialog from './parts/ContainerDialog.svelte';
  import EncoderCard from './parts/EncoderCard.svelte';
  import EntriesDialog from './parts/EntriesDialog.svelte';
  import Files from './parts/Files.svelte';
  import Filters from './parts/Filters.svelte';
  import Finish from './parts/Finish.svelte';
  import Jobs from './parts/Jobs.svelte';
  import Menu from './parts/Menu.svelte';
  import NewsDialog from './parts/NewsDialog.svelte';
  import OpeningDialog from './parts/OpeningDialog.svelte';
  import OptionsDialog from './parts/OptionsDialog.svelte';
  import Preview from './parts/Preview.svelte';
  import ProgramsDialog from './parts/ProgramsDialog.svelte';
  import ScriptDialog from './parts/ScriptDialog.svelte';
  import TemplatesDialog from './parts/TemplatesDialog.svelte';
  import Timeline from './parts/Timeline.svelte';
  import TopBar from './parts/TopBar.svelte';
  import UpdatesDialog from './parts/UpdatesDialog.svelte';
  import Tracks from './parts/Tracks.svelte';

  const project = $derived(app.current);
  let isDragging = $state(false);

  void app.start();

  $effect(() => {
    const waiting = [
      listen<OpeningNews & { path: string }>('opening', ({ payload }) => app.hearOpening(payload)),
      getCurrentWebview().onDragDropEvent(({ payload }) => {
        isDragging = payload.type === 'enter' || payload.type === 'over';
        if (payload.type === 'drop') void app.openFiles(payload.paths);
      }),
      getCurrentWindow().onCloseRequested(async (event) => {
        if (app.activeJob) {
          const question = `${app.activeJob.name} is not finished. It starts from the beginning next time. Close anyway?`;
          const isSure = await ask(question, { title: 'TracerForge', kind: 'warning' });
          if (!isSure) return event.preventDefault();
        } else if (app.coming.length) {
          const count = app.coming.length === 1 ? 'One video is' : `${app.coming.length} videos are`;
          const question = `${count} not in the list of jobs yet, and would be forgotten. Close anyway?`;
          const isSure = await ask(question, { title: 'TracerForge', kind: 'warning' });
          if (!isSure) return event.preventDefault();
        }
        if (!app.releases.installsAtEnd) return;
        try {
          // This also closes the window.
          await installUpdate(null);
        } catch {
          // Then the next start finds the update again.
        }
      }),
    ];
    return () => waiting.forEach((listener) => void listener.then((stop) => stop()));
  });

  // The jobs go on by themselves, so ask how they are.
  $effect(() => {
    const timer = setInterval(() => {
      if (app.hasWork || app.isBusy) void app.refresh();
    }, 500);
    return () => clearInterval(timer);
  });

  $effect(() => {
    const { settings, isLoaded } = app;
    if (!isLoaded) return;
    const timer = setTimeout(() => void app.save(settings), 500);
    return () => clearTimeout(timer);
  });

  // An update that waits for the jobs starts when the last one is finished.
  $effect(() => {
    if (app.releases.isAfterJobs && !app.isBusy && !app.ending) void app.releases.go();
  });

  let secondsToEnd = $state(0);
  $effect(() => {
    const { ending } = app;
    if (!ending) return;
    const count = () => {
      secondsToEnd = Math.max(0, Math.ceil((ending.at - Date.now()) / 1000));
      if (secondsToEnd) return;
      clearInterval(timer);
      void app.end();
    };
    const timer = setInterval(count, 250);
    count();
    return () => clearInterval(timer);
  });

  const ENDINGS = {
    nothing: '',
    close: 'TracerForge closes',
    sleep: 'The computer sleeps',
    hibernate: 'The computer hibernates',
    shutdown: 'The computer shuts down',
  };

  // The first picture is the end of reading, and the end of its window.
  $effect(() => {
    const { previewer, current } = app;
    for (const opening of app.openings) {
      if (opening.phase !== 'picture') continue;
      const isShown = previewer.path === opening.path || previewer.error;
      if (isShown || current?.file.path !== opening.path) opening.phase = 'checks';
    }
    const isOver = !app.openings.some(({ isPending, phase }) => isPending || phase === 'failed');
    if (isOver) app.showsOpening = false;
  });

  function key(event: KeyboardEvent) {
    if (event.key !== 'Escape') return;
    if (app.menu) app.menu = null;
    else if (app.dialog?.name === 'batch') void app.leaveBatch(false);
    else if (app.dialog?.name === 'templates' && app.dialog.showsOptions) {
      app.dialog = { ...app.dialog, showsOptions: false };
    } else if (app.dialog?.name === 'templates') app.closeTemplates();
    else if (app.dialog) app.dialog = null;
    else if (app.showsOpening) app.hideOpening();
    else app.selected = null;
  }

  const status = $derived.by(() => {
    const { opening } = app;
    if (opening?.isReading) {
      const { name, phase, done, secondsLeft } = opening;
      const left = secondsLeft ? ` · ${duration(secondsLeft)} left` : '';
      return `Opening ${name}${phase === 'frames' ? ` · ${Math.floor(done * 100)}%${left}` : ''}`;
    }
    const { activeJob: job } = app;
    const parts: string[] = [];
    if (app.page === 'jobs') {
      const on = app.waiting.filter((job) => job.isOn).length;
      const off = app.waiting.length - on;
      const all = on + app.finished.length + app.coming.length + (app.activeJob ? 1 : 0);
      if (all) parts.push(`${app.finished.length} of ${all} finished`, ...(off ? [`${off} off`] : []));
    } else if (project) {
      const { width, height } = project.size;
      parts.push(`Output ${width}×${height}`, `${frameRate(project.outputFps)} fps`);
      if (project.cuts.length) parts.push(clock(project.kept / project.fps));
      parts.push(project.container.isMp4 ? 'MP4' : 'MKV', ENCODER_NAMES[project.encoder]);
    }
    if (job && !app.isRunning) parts.push('Paused');
    else if (job?.speed && app.page !== 'jobs') {
      parts.push(`Encoding ${job.name}`, `${job.speed.toFixed(1)} fps`);
      if (job.pass < job.passes) parts.push(`Pass ${job.pass} of ${job.passes}`);
      else parts.push(`${duration(secondsLeft(job))} left`);
    }
    return parts.join(' · ');
  });
</script>

<svelte:window onkeydown={key} oncontextmenu={(event) => event.preventDefault()} />

<div class="app">
  <TopBar />
  {#if app.page === 'jobs'}
    <Jobs />
  {:else}
    <Files />
    {#if project}
      <main>
        {#key project}
          <Preview {project} />
          <Timeline {project} />
          <Tracks {project} />
        {/key}
      </main>
      <aside>
        <div class="cards">
          <Filters {project} />
          <EncoderCard {project} />
          <ContainerCard {project} />
        </div>
        <Finish {project} />
      </aside>
    {:else}
      <div class="empty">
        <p>{app.opening?.isPending ? `Opening ${app.opening.name}` : 'Drop videos here'}</p>
        {#if app.opening?.isPending}
          <button onclick={() => (app.showsOpening = true)}>Show details</button>
        {:else}<button onclick={() => app.browse()}>Open file</button>{/if}
      </div>
    {/if}
  {/if}
  <footer>
    <span class="mono cut">{status}</span>
    {#if app.ending}
      <span class="ending" role="status">
        All jobs are done. {ENDINGS[app.ending.how]} in {secondsToEnd} s.
      </span>
      <button class="link undo" onclick={() => app.stay()}>Cancel</button>
      <span class="grow"></span>
    {/if}
    {#if app.removed}
      <span>{app.removed === 1 ? 'Job removed' : `${app.removed} jobs removed`}</span>
      <button class="link undo" onclick={() => app.restoreJobs()}>Undo</button>
      <span class="grow"></span>
    {/if}
    {#if app.message}
      <span class="message cut" title={app.message}>{app.message}</span>
      <button class="link" onclick={() => (app.message = '')}>Close</button>
    {/if}
  </footer>
</div>

{#if isDragging}<div class="drop">Drop to add</div>{/if}

{#if app.dialog?.name === 'programs'}
  <ProgramsDialog />
{:else if app.dialog?.name === 'updates'}
  <UpdatesDialog />
{:else if app.dialog?.name === 'news'}
  <NewsDialog />
{:else if app.dialog?.name === 'templates'}
  <TemplatesDialog id={app.dialog.id} showsOptions={app.dialog.showsOptions ?? false} />
{:else if app.dialog?.name === 'batch' && app.batch}
  {#key app.batch}<BatchDialog batch={app.batch} />{/key}
{:else if app.dialog?.name === 'entries'}
  <EntriesDialog list={app.dialog.list} />
{:else if app.dialog && project}
  {#if app.dialog.name === 'options'}
    <OptionsDialog {project} startsWithChanged={app.dialog.onlyChanged} category={app.dialog.category} />
  {:else if app.dialog.name === 'container'}
    <ContainerDialog {project} />
  {:else if app.dialog.name === 'script'}
    <ScriptDialog {project} />
  {/if}
{/if}
{#if app.showsOpening && app.opening && !app.dialog}<OpeningDialog opening={app.opening} />{/if}
{#if app.menu}<Menu {...app.menu} />{/if}

<style>
  .app {
    display: grid;
    height: 100%;
    grid-template: 46px minmax(0, 1fr) 28px / 236px minmax(0, 1fr) 384px;
  }

  main,
  aside {
    display: flex;
    min-width: 0;
    min-height: 0;
    flex-direction: column;
  }

  main {
    background: #161618;
  }

  aside {
    border-left: 1px solid var(--line);
    background: var(--panel);
  }

  .cards {
    display: flex;
    overflow: auto;
    min-height: 0;
    flex: 1;
    flex-direction: column;
    padding: 10px;
    gap: 10px;
  }

  .empty {
    display: grid;
    align-content: center;
    background: #161618;
    color: var(--muted);
    gap: 4px;
    grid-column: 2 / -1;
    justify-items: center;
  }

  footer {
    display: flex;
    align-items: center;
    padding: 0 12px;
    border-top: 1px solid var(--line);
    background: var(--panel);
    font-size: 12px;
    gap: 14px;
    grid-column: 1 / -1;
    justify-content: space-between;
  }

  .ending {
    color: var(--warm);
  }

  .undo {
    color: #fff;
    text-decoration: underline;
  }

  .message {
    flex: 1;
    color: var(--warm);
    text-align: right;
  }

  .drop {
    position: fixed;
    z-index: 60;
    display: grid;
    border: 2px solid #d4d4d8;
    margin: 8px;
    border-radius: 12px;
    background: rgb(14 14 17 / 70%);
    font-size: 16px;
    inset: 0;
    place-items: center;
    pointer-events: none;
  }
</style>
