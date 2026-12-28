<script lang="ts">
  import { app } from '../lib/app.svelte.ts';
  import { countChanges } from '../lib/container.ts';
  import type { Project } from '../lib/project.svelte.ts';

  let { project }: { project: Project } = $props();

  const { container } = $derived(project);
  const changes = $derived(countChanges(project.file, container, project.tracks));
</script>

<section class="card">
  <header>
    <b class="grow">Container</b>
    <div class="segments">
      <button aria-pressed={!container.isMp4} onclick={() => (container.isMp4 = false)}>MKV</button>
      <button aria-pressed={container.isMp4} onclick={() => (container.isMp4 = true)}>MP4</button>
    </div>
  </header>
  <div class="row">
    <span>Title</span>
    <input type="text" aria-label="Title" bind:value={container.title} />
  </div>
  <div class="row">
    <span>Chapters</span>
    <select
      aria-label="Chapters"
      bind:value={container.chapters}
      onchange={() => {
        if (container.chapters === 'file') app.dialog = { name: 'container' };
      }}
    >
      <option value="source">From source</option>
      <option value="file">From file</option>
      <option value="none">None</option>
    </select>
  </div>
  <label class="row">
    <span>Metadata</span>
    <span class="keep">
      <input type="checkbox" bind:checked={container.keepsOrigin} />
      Keep from source
    </span>
  </label>
  <footer>
    <button class="link" onclick={() => (app.dialog = { name: 'container' })}>Options</button>
    {#if changes}
      <span class="muted">{changes} {changes === 1 ? 'setting' : 'settings'} changed</span>
    {/if}
  </footer>
</section>

<style>
  header {
    display: flex;
    align-items: center;
    margin-bottom: 5px;
  }

  .row span {
    color: var(--soft);
  }

  .row .keep {
    display: flex;
    align-items: center;
    gap: 8px;
    color: inherit;
  }

  footer {
    display: flex;
    justify-content: space-between;
    margin-top: 5px;
    font-size: 12px;
  }
</style>
