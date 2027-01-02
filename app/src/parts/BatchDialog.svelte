<script lang="ts">
  /* Asks once what to do with several videos. */
  import { open } from '@tauri-apps/plugin-dialog';
  import { app } from '../lib/app.svelte.ts';
  import type { Batch } from '../lib/batch.svelte.ts';
  import { PROGRAMS } from '../lib/encoders.ts';
  import { splitNames } from '../lib/names.ts';
  import BatchRow from './BatchRow.svelte';
  import Dialog from './Dialog.svelte';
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

  /** A program that the jobs need, but that is not there. */
  const missing = $derived.by(() => {
    const encoders = batch.template ? [batch.template.encoder] : batch.chosen.flatMap(({ project }) => project?.encoder ?? []);
    return encoders.map((encoder) => PROGRAMS[encoder]).find((program) => app.programs && !app.programs[program]);
  });
  const isBlocked = $derived(!count || missing !== undefined);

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
      <div class="muted title">{batch.rows.length > 1 ? 'Template for all of them' : 'Template'}</div>
      <TemplateList
        chosen={batch.template?.id ?? null}
        other={batch.wereOpen ? ['As they are', 'Each file keeps what you have set for it'] : undefined}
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
      <div class="top muted">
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
          <BatchRow {batch} {row} parts={parts.get(row.opening.name)} />
        {/each}
        {#if batch.unmatched}
          <p class="muted">
            {batch.unmatched === 1 ? 'One more file has' : `${batch.unmatched} more files have`} sound or subtitles, but not the
            name of a video here, so {batch.unmatched === 1 ? 'it is' : 'they are'} left out.
          </p>
        {/if}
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
        </div>
      {/if}
      {#if batch.hasThere}
        <div class="target">
          <span class="muted">If it exists</span>
          <select aria-label="If the new file exists" bind:value={batch.whenThere}>
            <option value="skip">Skip the video</option>
            <option value="replace">Replace the file</option>
          </select>
        </div>
      {/if}
    </div>
  </div>
  <footer>
    <button onclick={() => void app.leaveBatch(false)}>Cancel</button>
    {#if !batch.wereOpen}
      <button class="quiet" title="Open them on the Edit page instead" onclick={() => void app.leaveBatch(true)}>
        Open to edit
      </button>
    {/if}
    <span class="grow"></span>
    {#if missing}<span class="warm">{missing} was not found. Choose it in Tools, Programs.</span>{/if}
    {#if app.isRunning}
      <span class="muted">After the other jobs</span>
      <button class="main" disabled={isBlocked} onclick={() => void app.confirmBatch(false)}>Add {videos(count)}</button>
    {:else}
      <button disabled={isBlocked} onclick={() => void app.confirmBatch(false)}>Add to jobs</button>
      <button class="main" disabled={isBlocked} onclick={() => void app.confirmBatch(true)}>Encode {videos(count)}</button>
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

  .files {
    --columns: 15px minmax(0, 1fr) 82px 104px;
  }

  .top {
    display: grid;
    min-height: 36px;
    align-items: center;
    padding: 0 26px 0 16px;
    font-size: 12px;
    gap: 12px;
    grid-template-columns: var(--columns);
  }

  .rows {
    overflow: auto;
    min-height: 0;
    flex: 1;
    padding-bottom: 8px;
    scrollbar-gutter: stable;
  }

  .rows p {
    margin: 8px 16px 0;
  }

  .warm {
    color: var(--warm);
  }

  .target {
    display: grid;
    align-items: center;
    padding: 10px 16px;
    border-top: 1px solid var(--line);
    gap: 8px 12px;
    grid-template-columns: 82px minmax(0, 1fr);
  }

  .target + .target {
    padding-top: 0;
    border-top: 0;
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
