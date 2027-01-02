<script lang="ts">
  /* Asks once what to do with several videos. */
  import { open } from '@tauri-apps/plugin-dialog';
  import { app } from '../lib/app.svelte.ts';
  import type { Batch, Row, WhenThere } from '../lib/batch.svelte.ts';
  import { keptLanguages } from '../lib/container.ts';
  import { splitNames } from '../lib/names.ts';
  import Dialog from './Dialog.svelte';
  import Name from './Name.svelte';
  import TemplateList from './TemplateList.svelte';

  const props: { batch: Batch } = $props();
  // It stays the same one until the window is gone.
  // svelte-ignore state_referenced_locally
  const { batch } = props;

  const parts = $derived(splitNames(batch.rows.map(({ opening }) => opening.name)));
  const on = $derived(batch.rows.filter(({ isOn }) => isOn));
  const count = $derived(batch.chosen.length);
  const isReading = $derived(batch.read < batch.rows.length);
  const videos = (count: number) => `${count} ${count === 1 ? 'video' : 'videos'}`;

  const kept = ({ project }: Row, kind: 'audio' | 'subtitle') =>
    project ? keptLanguages(project.file, project.tracks, kind).join(' ') || '–' : '';

  function stateOf({ opening }: Row): string {
    if (opening.phase === 'waiting') return '';
    return opening.phase === 'frames' ? `Reading ${Math.floor(opening.done * 100)}%` : 'Reading';
  }

  const shownFolder = $derived(batch.folder || 'Next to each video');

  async function browse() {
    const folder = await open({ directory: true });
    if (folder) batch.setTarget(folder, batch.ending);
  }
</script>

<Dialog title="Add {videos(batch.rows.length)}" width="1060px" height="680px" hasDone={false}>
  {#snippet head()}
    <span class="muted grow" role="status">
      {isReading ? `${batch.read} of ${batch.rows.length} read. You need not wait for the others.` : ''}
    </span>
  {/snippet}
  <div class="body">
    <aside>
      <div class="muted title">Template for all of them</div>
      <TemplateList
        chosen={batch.template?.id ?? null}
        other={batch.isOpen ? ['As they are', 'Each file keeps what you have set for it'] : undefined}
        onchoose={(template) => batch.choose(template)}
      />
      <button
        class="quiet edit"
        onclick={() => (app.dialog = { name: 'templates', id: batch.template?.id ?? null })}
      >
        Edit templates
      </button>
    </aside>
    <div class="files">
      <div class="line top muted">
        <input
          type="checkbox"
          aria-label="Add all"
          checked={on.length === batch.rows.length}
          indeterminate={on.length > 0 && on.length < batch.rows.length}
          onchange={() => {
            const isOn = on.length < batch.rows.length;
            for (const row of batch.rows) row.isOn = isOn;
            void app.readBatch(batch);
          }}
        />
        <span>Video</span><span>Sound</span><span>Subtitles</span>
      </div>
      <div class="rows">
        {#each batch.rows as row (row.opening.path)}
          {const { opening, project, problem, notes } = $derived(row)}
          <label class={['line', { off: !row.isOn || problem || row.isSkipped }]}>
            <input
              type="checkbox"
              checked={row.isOn && !problem}
              disabled={Boolean(problem)}
              onchange={(event) => {
                row.isOn = event.currentTarget.checked;
                void app.readBatch(batch);
              }}
            />
            <span class="what">
              <Name name={opening.name} parts={parts.get(opening.name)} title={opening.path} />
              {#if problem}<span class="bad">{problem}</span>
              {:else if notes.length || row.isThere || row.extras}
                <span class="notes">
                  {#each notes as note (note)}<span>{note}</span>{/each}
                  {#if row.isThere}
                    <span>{row.isSkipped ? 'Encoded already, skipped' : 'Replaces the encoded file'}</span>
                  {/if}
                  {#if row.extras}<span class="muted">+ {row.extras} {row.extras === 1 ? 'file' : 'files'} with the same name</span>{/if}
                </span>
              {/if}
            </span>
            {#if project}
              <span class="mono cut" title={kept(row, 'audio')}>{kept(row, 'audio')}</span>
              <span class="mono cut" title={kept(row, 'subtitle')}>{kept(row, 'subtitle')}</span>
            {:else if !problem}<span class="mono muted reading">{stateOf(row)}</span>{/if}
          </label>
        {/each}
      </div>
      {#if batch.template}
        <div class="target">
          <span class="muted">Save in</span>
          <span class="folder">
            <span class="field cut" title={shownFolder}>{shownFolder}</span>
            <button onclick={browse}>Browse</button>
            {#if batch.folder}<button onclick={() => batch.setTarget('', batch.ending)}>Next to each video</button>{/if}
          </span>
          <span class="muted">Add to name</span>
          <input
            class="mono"
            type="text"
            aria-label="Add to name"
            value={batch.ending}
            onchange={(event) => batch.setTarget(batch.folder, event.currentTarget.value)}
          />
          {#if batch.there.length}
            <span class="muted">If it exists</span>
            <select bind:value={() => batch.whenThere, (value: WhenThere) => (batch.whenThere = value)}>
              <option value="skip">Skip the video</option>
              <option value="replace">Replace the file</option>
            </select>
          {/if}
        </div>
      {/if}
    </div>
  </div>
  <footer>
    <button onclick={() => app.leaveBatch(false)}>Cancel</button>
    {#if !batch.isOpen}
      <button class="quiet" title="Open them on the Edit page instead" onclick={() => app.leaveBatch(true)}>
        Open to edit
      </button>
    {/if}
    <span class="grow"></span>
    {#if app.isRunning}
      <span class="muted">They follow the jobs that wait.</span>
      <button class="main" disabled={!count} onclick={() => app.confirmBatch(false)}>Add {videos(count)}</button>
    {:else}
      <button disabled={!count} onclick={() => app.confirmBatch(false)}>Add to jobs</button>
      <button class="main" disabled={!count} onclick={() => app.confirmBatch(true)}>Encode {videos(count)}</button>
    {/if}
  </footer>
</Dialog>

<style>
  .body {
    display: grid;
    min-height: 0;
    flex: 1;
    grid-template-columns: 262px minmax(0, 1fr);
  }

  aside,
  .files {
    display: flex;
    min-height: 0;
    flex-direction: column;
  }

  aside {
    border-right: 1px solid var(--line);
  }

  .title {
    padding: 11px 18px 0;
    font-size: 12px;
  }

  .edit {
    margin: 0 8px 8px;
    color: var(--muted);
    text-align: left;
  }

  .line {
    display: grid;
    min-height: 31px;
    align-items: center;
    padding: 0 16px;
    gap: 12px;
    grid-template-columns: 15px minmax(0, 1fr) 82px 104px;
  }

  label.line {
    cursor: pointer;
  }

  label.line:hover {
    background: var(--card);
  }

  .top {
    min-height: 36px;
    font-size: 12px;
  }

  .rows {
    overflow: auto;
    min-height: 0;
    flex: 1;
    padding-bottom: 8px;
    scrollbar-gutter: stable;
  }

  .top {
    padding-right: 26px;
  }

  .what {
    display: grid;
    padding: 5px 0;
  }

  .off .what,
  .off .mono {
    opacity: 0.5;
  }

  .notes {
    display: flex;
    flex-wrap: wrap;
    color: var(--warm);
    font-size: 12px;
    gap: 0 14px;
  }

  .bad {
    color: #ff8f8f;
    font-size: 12px;
  }

  .reading {
    grid-column: span 2;
  }

  .target {
    display: grid;
    align-items: center;
    padding: 10px 16px;
    border-top: 1px solid var(--line);
    gap: 8px 12px;
    grid-template-columns: 82px minmax(0, 1fr);
  }

  .target > input,
  .target > select {
    width: 220px;
  }

  .folder {
    display: flex;
    gap: 8px;
  }

  .field {
    flex: 1;
    padding: 4px 8px;
    border: 1px solid var(--edge);
    border-radius: 5px;
    background: var(--field);
  }

  footer {
    display: flex;
    align-items: center;
    padding: 11px 14px;
    border-top: 1px solid var(--line);
    gap: 10px;
  }

  footer .main {
    padding-inline: 18px;
  }
</style>
