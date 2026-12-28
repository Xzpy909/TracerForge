<script lang="ts">
  import { app } from '../lib/app.svelte.ts';
  import Dialog from './Dialog.svelte';

  const { updater, releases } = app;

  const WHEN = [
    ['ask', 'Download, then ask'],
    ['close', 'Install when closing'],
    ['tell', 'Only tell me'],
  ] as const;

  const about = $derived.by(() => {
    if (!releases.canLook) return 'This copy cannot look for updates.';
    if (releases.isLooking) return 'Looking for updates…';
    if (releases.hasNew) return `Version ${releases.release?.version} is out.`;
    if (releases.answer) return releases.answer;
    const { looked } = releases.choices;
    if (!looked) return 'It has not looked for updates yet.';
    const days = Math.floor((Date.now() - looked) / 86_400_000);
    return `Last looked for updates ${days < 1 ? 'today' : days < 2 ? 'yesterday' : `${days} days ago`}.`;
  });
  const isBusy = $derived(updater.doing !== 'nothing' || updater.isRebuilding);

  const state = $derived.by(() => {
    const { doing, error, fresh, latest, isUpdated, canUpdate, rebuildError } = updater;
    if (updater.isRebuilding) return `Building your ${Object.keys(updater.rebuilding).join(' and ')} again for ${releases.version}. New jobs use those of the release until then.`;
    if (doing === 'checking') return 'Looking for new versions…';
    if (doing === 'building') return 'Building. The first time takes a few minutes.';
    if (isUpdated) return 'Updated. The preview and new jobs use these versions now.';
    if (!canUpdate) return 'The code of the tracers is not in the folder of TracerForge.';
    if (rebuildError && !error) return 'Your tracers could not be built again for this version, so those of the release are in use.';
    if (!latest) return '';
    if (error) return 'Nothing was replaced. To leave one tracer out, enter the commit in use as its source.';
    if (!fresh.length) return 'All tracers are up to date.';
    return fresh.length === 1 ? '1 tracer to update' : `${fresh.length} tracers to update`;
  });

  void updater.open();
</script>

<Dialog title="Updates" width="720px">
  <section>
    <div class="app">
      <div class="grow">
        <b>TracerForge {releases.version}</b>
        <div class="muted" role="status">{about}</div>
      </div>
      {#if releases.hasNew}
        <button class="main" onclick={() => (app.dialog = { name: 'news' })}>Show the update</button>
      {:else}
        <button disabled={releases.isLooking || !releases.canLook} onclick={() => releases.look(true)}>Look now</button>
      {/if}
    </div>
    <div class="choices">
      <label>
        <input
          type="checkbox"
          checked={releases.choices.looks}
          onchange={(event) => releases.choose({ looks: event.currentTarget.checked })}
        />
        Look for updates once a day
      </label>
      {#if releases.isInstalled}
        <div class="segments">
          {#each WHEN as [when, label] (when)}
            <button
              aria-pressed={releases.choices.when === when}
              onclick={() => releases.choose({ when })}>{label}</button
            >
          {/each}
        </div>
      {:else}
        <span class="muted">This copy was unpacked by hand, so it only tells you.</span>
      {/if}
    </div>
  </section>
  <div class="about">
    <b>Tracers</b>
    <span class="muted">
      Every TracerForge comes with tracers. Here you get newer ones before the next release. They
      are built on this computer.
    </span>
  </div>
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
          class={['mono cut', { muted: !updater.isRebuilding && !updater.fresh.includes(name) }]}
          title={updater.latest?.[name]}
        >
          {updater.isRebuilding ? updater.rebuilding[name] : (updater.latest?.[name] ?? '…')}
        </span>
      </div>
    {/each}
    {#if app.ownPrograms.av1enc}
      <p class="muted">
        AV1 is encoded with the av1enc that you chose under Programs. An update does not change it.
      </p>
    {/if}
  </div>
  {#if updater.error || updater.rebuildError}
    <pre class="mono selectable">{updater.error || updater.rebuildError}</pre>
  {/if}
  <footer>
    <span class="muted grow" role="status">{state}</span>
    {#if updater.canUpdate}
      <button disabled={isBusy} onclick={() => updater.check()}>Check again</button>
      <button class="main" disabled={isBusy || !updater.fresh.length} onclick={() => updater.update()}>
        {updater.doing === 'building' ? 'Updating…' : 'Update tracers'}
      </button>
    {/if}
  </footer>
</Dialog>

<style>
  section {
    padding: 12px 16px 14px;
    border-bottom: 1px solid var(--line);
  }

  .app {
    display: flex;
    align-items: center;
    gap: 14px;
  }

  .choices {
    display: flex;
    min-height: 30px;
    align-items: center;
    justify-content: space-between;
    margin-top: 10px;
    gap: 14px;
  }

  label {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .about {
    display: grid;
    padding: 12px 16px 0;
  }

  .list {
    overflow: auto;
    padding: 8px 16px 12px;
  }

  .line {
    display: grid;
    align-items: center;
    gap: 14px;
    grid-template-columns: 150px minmax(0, 1fr) 165px 165px;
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
