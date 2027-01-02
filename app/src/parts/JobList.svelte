<script lang="ts">
  /* The jobs: the one that runs, those that wait in their order, and the finished ones. */
  import type { JobState } from '../lib/api.ts';
  import { showInFolder } from '../lib/api.ts';
  import { app, isOver } from '../lib/app.svelte.ts';
  import { type Move, dropped, moved } from '../lib/moves.ts';
  import type { MenuItem } from '../lib/menu.ts';
  import { splitNames } from '../lib/names.ts';
  import Icon from './Icon.svelte';
  import JobCard from './JobCard.svelte';

  let list: HTMLElement;
  /** The place where the jobs go that are dragged. */
  let gap = $state<number | null>(null);

  const ids = $derived(app.waiting.map((job) => job.id));
  const waitingPicked = $derived(ids.filter((id) => app.picked.includes(id)));
  const on = $derived(app.waiting.filter((job) => job.isOn));
  const isFirst = $derived(waitingPicked.every((id, place) => ids[place] === id));
  const isLast = $derived(
    waitingPicked.every((id, place) => ids.at(place - waitingPicked.length) === id),
  );

  // As text, so that nothing is worked out again while jobs only go on.
  const names = $derived(app.jobs.map(({ name }) => name).join('\n'));
  const parts = $derived(splitNames(names.split('\n')));

  const reading = $derived(app.coming.find(({ opening }) => opening.isReading));

  const templateOf = ({ id }: JobState) => app.jobSources.get(id)?.template ?? app.jobSources.get(id)?.summary ?? '';
  /** The template of all jobs, if it is the same one. Then it need not stand in each line. */
  const common = $derived.by(() => {
    const all = new Set([...app.waiting, ...(app.activeJob ? [app.activeJob] : [])].map(templateOf));
    return all.size === 1 ? [...all][0] : null;
  });

  const move = (where: Move) => void app.orderJobs(moved(ids, waitingPicked, where));

  /** Those of the chosen jobs that do not run. */
  const removable = () => app.picked.filter((id) => id !== app.activeJob?.id);

  function toggle() {
    const isOff = app.waiting.some((job) => waitingPicked.includes(job.id) && !job.isOn);
    void app.switchJobs(waitingPicked, isOff);
  }

  function step(by: number, event: KeyboardEvent) {
    const jobs = [app.activeJob, ...app.waiting, ...app.finished].filter((job) => job !== null);
    const at = jobs.findIndex((job) => job.id === app.shownJob);
    const next = jobs[Math.min(jobs.length - 1, Math.max(0, at + by))];
    if (!next) return;
    app.pick(next.id, { shiftKey: event.shiftKey, ctrlKey: false, metaKey: false });
    list.querySelector(`[data-id="${next.id}"]`)?.scrollIntoView({ block: 'nearest' });
  }

  function key(event: KeyboardEvent) {
    // Buttons above the jobs have their own use for these.
    if (event.target !== list && [' ', 'Enter'].includes(event.key)) return;
    const isMore = event.ctrlKey || event.metaKey;
    const acts: Record<string, () => void> = isMore
      ? {
          ArrowUp: () => move('up'),
          ArrowDown: () => move('down'),
          Home: () => move('top'),
          End: () => move('bottom'),
          a: () => (app.picked = [...ids]),
        }
      : {
          ArrowUp: () => step(-1, event),
          ArrowDown: () => step(1, event),
          Delete: () => void (removable().length && app.removeJobs(removable())),
          Enter: () => void (waitingPicked.length === 1 && app.editJob(waitingPicked[0])),
          ' ': toggle,
        };
    const act = acts[event.key];
    if (!act) return;
    event.preventDefault();
    act();
  }

  const stopItems = (job: JobState) => (): MenuItem[] => [
    { text: 'Stop it', run: () => void app.stopJob(job.id, false) },
    { text: 'Stop, try again later', run: () => void app.stopJob(job.id, true) },
  ];

  function menuItems(job: JobState): MenuItem[] {
    const show = { text: 'Show in folder', run: () => void showInFolder(job.target) };
    if (job.id === app.activeJob?.id) {
      return [
        { text: app.isRunning ? 'Pause' : 'Continue', run: () => void app.runJobs(!app.isRunning) },
        { text: 'Stop', hasLine: true, items: stopItems(job)() },
      ];
    }
    if (job.phase !== 'waiting') {
      const over = app.finished.filter(({ id }) => app.picked.includes(id)).map(({ id }) => id);
      return [
        { text: 'Run again', run: () => void app.runAgain(over) },
        ...(job.phase === 'done' ? [show] : []),
        { text: 'Remove', note: 'Del', hasLine: true, run: () => void app.removeJobs(over) },
      ];
    }
    return [
      { text: 'Edit', note: 'Enter', isDisabled: waitingPicked.length > 1, run: () => void app.editJob(job.id) },
      { text: 'Run', note: 'Space', isTicked: job.isOn, run: () => void app.switchJobs(waitingPicked, !job.isOn) },
      { text: 'To top', note: 'Ctrl+Home', hasLine: true, isDisabled: isFirst, run: () => move('top') },
      { text: 'Move up', note: 'Ctrl+↑', isDisabled: isFirst, run: () => move('up') },
      { text: 'Move down', note: 'Ctrl+↓', isDisabled: isLast, run: () => move('down') },
      { text: 'To bottom', note: 'Ctrl+End', isDisabled: isLast, run: () => move('bottom') },
      { text: 'Remove', note: 'Del', hasLine: true, run: () => void app.removeJobs(waitingPicked) },
    ];
  }

  function openMenu(event: MouseEvent, job: JobState) {
    event.preventDefault();
    if (!app.picked.includes(job.id)) app.pick(job.id);
    app.menu = { items: () => menuItems(job), x: event.clientX, y: event.clientY };
  }

  /* Windows keeps the dragging of the web page for files, so this follows the pointer itself. */
  function press(event: PointerEvent, job: JobState) {
    if (event.button !== 0 || (event.target as Element).closest('button, input')) return;
    const { clientY: start, currentTarget } = event;
    const card = currentTarget as HTMLElement;
    const follow = ({ clientY }: PointerEvent) => {
      if (job.phase !== 'waiting' || (gap === null && Math.abs(clientY - start) < 5)) return;
      if (!app.picked.includes(job.id)) app.pick(job.id);
      const cards = [...list.querySelectorAll('.waiting')];
      const under = cards.findIndex((other) => {
        const { top, height } = other.getBoundingClientRect();
        return clientY < top + height / 2;
      });
      gap = under < 0 ? cards.length : under;
    };
    const end = (last: PointerEvent) => {
      card.removeEventListener('pointermove', follow);
      card.removeEventListener('pointerup', end);
      card.removeEventListener('pointercancel', end);
      const place = gap;
      gap = null;
      if (last.type === 'pointercancel') return;
      if (place !== null) return void app.orderJobs(dropped(ids, waitingPicked, place));
      app.pick(job.id, last);
    };
    card.setPointerCapture(event.pointerId);
    card.addEventListener('pointermove', follow);
    card.addEventListener('pointerup', end);
    card.addEventListener('pointercancel', end);
  }
</script>

{#snippet card(job: JobState, place = 0)}
  <div
    class={['job', {
      waiting: job.phase === 'waiting',
      active: job === app.activeJob,
      picked: app.picked.includes(job.id) || (!app.picked.length && job === app.job),
      dragged: gap !== null && waitingPicked.includes(job.id),
    }]}
    id="job-{job.id}"
    data-id={job.id}
    role="option"
    tabindex="-1"
    aria-selected={app.picked.includes(job.id)}
    onpointerdown={(event) => press(event, job)}
    oncontextmenu={(event) => openMenu(event, job)}
    ondblclick={() => job.phase === 'waiting' && app.editJob(job.id)}
  >
    <JobCard {job} {place} parts={parts.get(job.name)} hasTemplate={common === null && !isOver(job)} onstop={(event) => app.showMenu(event, stopItems(job))} />
  </div>
{/snippet}

<!-- The list keeps the focus, so that keys still work after a job has moved. -->
<div
  class="list"
  bind:this={list}
  role="listbox"
  tabindex="0"
  aria-label="Jobs"
  aria-multiselectable="true"
  aria-activedescendant={app.shownJob === null ? undefined : `job-${app.shownJob}`}
  onkeydown={key}
  onfocusin={({ target }) => (target as Element).closest('.job') && list.focus({ preventScroll: true })}
>
  {#if app.activeJob}{@render card(app.activeJob)}{/if}
  {#if app.waiting.length}
    <div class="title tools">
      <input
        type="checkbox"
        title={on.length === ids.length ? 'Skip all' : 'Let all run'}
        aria-label="Run all"
        checked={on.length === ids.length}
        indeterminate={on.length > 0 && on.length < ids.length}
        onchange={() => app.switchJobs(ids, on.length < ids.length)}
      />
      <span class="grow">
        Waiting <b>{on.length === ids.length ? ids.length : `${on.length} of ${ids.length}`}</b>
        {#if common}<span class="common">{common}</span>{/if}
      </span>
      <button class="quiet icon" title="Move up (Ctrl+↑)" disabled={isFirst} onclick={() => move('up')}>
        <Icon name="up" />
      </button>
      <button class="quiet icon" title="Move down (Ctrl+↓)" disabled={isLast} onclick={() => move('down')}>
        <Icon name="down" />
      </button>
      <button
        class="quiet icon"
        title="Edit (Enter)"
        disabled={waitingPicked.length !== 1}
        onclick={() => app.editJob(waitingPicked[0])}
      >
        <Icon name="edit" />
      </button>
      <button
        class="quiet icon"
        title="Remove (Del)"
        disabled={!waitingPicked.length}
        onclick={() => app.removeJobs(waitingPicked)}
      >
        <Icon name="trash" />
      </button>
    </div>
  {/if}
  {#each app.waiting as job, i (job.id)}
    {#if gap === i}<hr />{/if}
    {@render card(job, on.indexOf(job) + 1)}
  {/each}
  {#if gap === ids.length}<hr />{/if}
  {#if app.coming.length}
    <div class="coming">
      <span class="mono">+{app.coming.length}</span>
      <span class="grow muted cut">{reading ? `Reading ${reading.opening.name}` : 'Waiting to be read'}</span>
      <button class="link" title="Do not add them" onclick={() => app.stopComing()}>Cancel</button>
    </div>
  {/if}
  {#if app.finished.length}
    <div class="title">
      <span class="grow">Finished <b>{app.finished.length}</b></span>
      <button class="link" onclick={() => app.removeJobs(app.finished.map(({ id }) => id))}>Clear</button>
    </div>
    {#each app.finished as job (job.id)}{@render card(job)}{/each}
  {/if}
  {#if !app.jobs.length && !app.coming.length}
    <p class="muted">No jobs yet. Drop videos here, or open them.</p>
  {/if}
</div>

<style>
  .list {
    position: relative;
    display: flex;
    overflow: auto;
    min-height: 0;
    flex: 1;
    flex-direction: column;
    padding: 1px 8px 10px;
    outline: none;
  }

  .job {
    position: relative;
    display: flex;
    min-height: 31px;
    flex: none;
    align-items: center;
    padding: 0 4px 0 10px;
    border-radius: 6px;
    cursor: default;
    gap: 12px;
    outline: none;
    touch-action: none;
  }

  .job:hover {
    background: var(--card);
  }

  .job.picked {
    background: #38383d;
  }

  .job.active {
    min-height: 42px;
    padding-bottom: 6px;
  }

  .list:focus-visible .picked {
    box-shadow: inset 0 0 0 1px #6b6b72;
  }

  .dragged {
    opacity: 0.5;
  }

  hr {
    width: 100%;
    height: 2px;
    flex: none;
    border: 0;
    margin: -1px 0;
    border-radius: 1px;
    background: #d4d4d8;
  }

  .title,
  .coming {
    display: flex;
    flex: none;
    align-items: center;
    padding: 12px 8px 4px 10px;
    color: var(--muted);
    font-size: 12px;
  }

  .coming {
    min-height: 31px;
    padding-block: 0;
    gap: 12px;
  }

  .coming .mono {
    width: 46px;
  }

  .title b {
    color: #e6e6e6;
  }

  .common {
    margin-left: 12px;
  }

  /* Stays in reach when there are many jobs. */
  .tools {
    position: sticky;
    z-index: 1;
    top: -1px;
    padding: 6px 0 4px 10px;
    background: var(--panel);
    gap: 8px;
  }

  .tools .icon {
    width: 28px;
    margin-left: -6px;
  }

  p {
    margin: 12px 10px;
  }
</style>
