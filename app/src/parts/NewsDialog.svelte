<script lang="ts">
  /* What is new in an update, and what to do about it. */
  import { openReleasePage } from '../lib/api.ts';
  import { app } from '../lib/app.svelte.ts';
  import { fileSize } from '../lib/format.ts';
  import Dialog from './Dialog.svelte';

  const { releases } = app;
  const release = $derived(releases.hasNew ? releases.release : null);
  const notes = $derived(release?.notes ?? releases.ownNotes);
  const day = $derived(
    release &&
      new Date(`${release.date}T12:00`).toLocaleDateString('en-GB', { day: 'numeric', month: 'long' }),
  );
  const close = () => (app.dialog = null);

  const how = $derived.by(() => {
    if (!release) return '';
    const { phase, isInstalled, error } = releases;
    if (phase === 'failed') return error;
    if (!isInstalled) {
      return 'This copy was unpacked by hand, so it cannot update itself. The installer is on the page of the release. It finds your settings and templates.';
    }
    const { activeJob } = app;
    if (activeJob) {
      return `${activeJob.name} is still being encoded. An update never stops a job: it can wait until the last one is finished.`;
    }
    if (phase === 'ready') {
      return 'TracerForge closes, installs the update and opens again. Open files with their cuts and settings come back, and so do waiting jobs.';
    }
    return `The download has ${fileSize(release.size)}. Then TracerForge closes and opens again.`;
  });

  const label = $derived.by(() => {
    if (!releases.isInstalled) return 'Download';
    if (releases.phase === 'downloading') return 'Downloading';
    if (releases.phase === 'failed') return 'Try again';
    if (app.activeJob) return 'Update after the jobs';
    return releases.phase === 'ready' ? 'Restart and update' : 'Update';
  });

  function names(list: string[]) {
    return list.length > 1 ? `${list.slice(0, -1).join(', ')} and ${list.at(-1)}` : list[0];
  }

  function choose(act: () => unknown) {
    act();
    close();
  }
</script>

<Dialog title={release ? 'Update' : 'Updated'} width="480px" hasDone={false}>
  <div class="body">
    {#if release}
      <b>TracerForge {release.version}, from {day}</b>
      <span class="muted">You have {releases.version}.</span>
    {:else}
      <b>What is new in TracerForge {releases.version}</b>
    {/if}
    <ul>
      {#each notes as note (note)}<li>{note}</li>{/each}
    </ul>
    <div><button class="small" onclick={() => openReleasePage()}>Show the release on GitHub</button></div>
    {#if release && releases.isInstalled && release.newerTracers.length}
      <p class="tracers">
        Your {names(release.newerTracers)}
        {release.newerTracers.length > 1 ? 'are' : 'is'} newer than in this release. You keep
        {release.newerTracers.length > 1 ? 'them' : 'it'}: TracerForge builds
        {release.newerTracers.length > 1 ? 'them' : 'it'} again for {release.version} after the restart.
      </p>
    {/if}
    {#if how}<p class="muted">{how}</p>{/if}
  </div>
  <footer>
    {#if release}
      <button class="quiet" onclick={() => choose(() => releases.skip())}>Skip this version</button>
      <span class="grow"></span>
      <button onclick={() => choose(() => releases.later())}>Later</button>
      <button
        class="main"
        disabled={releases.phase === 'downloading'}
        onclick={() => choose(() => releases.go())}
      >
        {label}
      </button>
    {:else}
      <span class="grow"></span>
      <button class="main" onclick={() => choose(() => releases.hide())}>Close</button>
    {/if}
  </footer>
</Dialog>

<style>
  .body {
    display: grid;
    overflow: auto;
    padding: 14px 16px;
  }

  ul {
    padding: 0 0 0 16px;
    margin: 12px 0;
  }

  li {
    padding-left: 2px;
    margin-bottom: 5px;
  }

  li::marker {
    color: var(--muted);
  }

  .small {
    padding: 3px 9px;
    font-size: 12px;
  }

  p {
    margin: 12px 0 0;
  }

  .tracers {
    padding: 9px 11px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--card);
  }

  footer {
    display: flex;
    flex: none;
    padding: 11px 14px;
    border-top: 1px solid var(--line);
    gap: 8px;
  }
</style>
