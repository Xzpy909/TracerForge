<script lang="ts">
  import { app } from '../lib/app.svelte.ts';
  import Dialog from './Dialog.svelte';

  const { updater } = app;
  const isBusy = $derived(updater.doing !== 'nothing');

  const state = $derived.by(() => {
    const { doing, error, fresh, latest, isUpdated, canUpdate } = updater;
    if (doing === 'checking') return 'Looking for new versions…';
    if (doing === 'building') return 'Building. The first time takes a few minutes.';
    if (isUpdated) return 'Updated. The preview and new jobs use these versions now.';
    if (!canUpdate) return 'The code of the tracers is not in the folder of TracerForge.';
    if (!latest) return '';
    if (error) return 'Nothing was replaced. To leave one tracer out, enter the commit in use as its source.';
    if (!fresh.length) return 'All tracers are up to date.';
    return fresh.length === 1 ? '1 tracer to update' : `${fresh.length} tracers to update`;
  });

  void updater.open();
</script>

<Dialog title="Tracers" note="From a branch, a commit or a folder on this computer" width="720px">
  <div class="list">
    <div class="line muted head">
      <span>Tracer</span><span>Source</span><span>In use</span><span>Update gets</span>
    </div>
    {#each updater.sources as [name], i (name)}
      <div class="line">
        <span>{name}</span>
        <input
          type="text"
          class="mono"
          aria-label="Source of {name}"
          placeholder="main"
          spellcheck="false"
          disabled={isBusy || !updater.canUpdate}
          bind:value={updater.sources[i][1]}
          onchange={() => updater.check()}
        />
        <span class="mono cut" title={updater.versions[name]}>{updater.versions[name] ?? 'Unknown'}</span>
        <span
          class={['mono cut', { muted: !updater.fresh.includes(name) }]}
          title={updater.latest?.[name]}
        >
          {updater.latest?.[name] ?? '…'}
        </span>
      </div>
    {/each}
    {#if app.ownPrograms.av1enc}
      <p class="muted">
        AV1 is encoded with the av1enc that you chose under Programs. An update does not change it.
      </p>
    {/if}
  </div>
  {#if updater.error}
    <pre class="mono selectable">{updater.error}</pre>
  {/if}
  <footer>
    <span class="muted grow" role="status">{state}</span>
    {#if updater.canUpdate}
      <button disabled={isBusy} onclick={() => updater.check()}>Check again</button>
      <button class="main" disabled={isBusy || !updater.fresh.length} onclick={() => updater.update()}>
        {updater.doing === 'building' ? 'Updating…' : 'Update'}
      </button>
    {/if}
  </footer>
</Dialog>

<style>
  .list {
    overflow: auto;
    padding: 8px 16px 12px;
  }

  .line {
    display: grid;
    align-items: center;
    gap: 14px;
    grid-template-columns: 92px minmax(0, 1fr) 190px 190px;
    min-height: 34px;
  }

  .head {
    font-size: 12px;
    min-height: 26px;
  }

  p {
    margin: 10px 0 0;
  }

  pre {
    overflow: auto;
    min-height: 60px;
    max-height: 200px;
    flex: none;
    padding: 10px 16px;
    border-top: 1px solid var(--line);
    margin: 0;
    color: var(--warm);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  footer {
    display: flex;
    flex: none;
    align-items: center;
    padding: 11px 14px;
    border-top: 1px solid var(--line);
    gap: 10px;
  }
</style>
