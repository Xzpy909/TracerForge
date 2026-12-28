<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import { type Track, languages } from '../lib/container.ts';
  import { baseName, fileSize } from '../lib/format.ts';
  import type { Project } from '../lib/project.svelte.ts';
  import Dialog from './Dialog.svelte';

  let { project }: { project: Project } = $props();

  const { container, file } = $derived(project);
  const TABS = ['General', 'Audio', 'Subtitles', 'Attachments', 'Tags'] as const;
  let tab = $state<(typeof TABS)[number]>('General');

  // MP4 has no place for attachments.
  const tabs = $derived(TABS.filter((name) => name !== 'Attachments' || !container.isMp4));
  const tracks = $derived(
    file.tracks
      .map((info, place) => ({ info, track: project.tracks[place] }))
      .filter(
        ({ info, track }) => track.isKept && (info.kind === 'audio') === (tab === 'Audio'),
      ),
  );

  async function chooseChapters() {
    const path = await open({ filters: [{ name: 'Chapters', extensions: ['txt'] }] });
    if (path) container.chapterFile = path;
  }

  async function attach() {
    const paths = await open({ multiple: true });
    if (paths) container.added.push(...paths);
  }

  function toggleAttachment(place: number, isKept: boolean) {
    const others = container.dropped.filter((other) => other !== place);
    container.dropped = isKept ? others : [...others, place];
  }
</script>

{#snippet trackRows(track: Track, isAudio: boolean)}
  <div class="row"><span>Name</span><input type="text" bind:value={track.name} /></div>
  <div class="row">
    <span>Language</span>
    <select bind:value={track.language}>
      {#each languages(track.language) as [code, name] (code)}
        <option value={code}>{name}</option>
      {/each}
    </select>
  </div>
  <div class="row"><span>Default</span><input type="checkbox" bind:checked={track.isDefault} /></div>
  <div class="row"><span>Forced</span><input type="checkbox" bind:checked={track.isForced} /></div>
  {#if isAudio}
    <div class="row">
      <span>Delay, ms</span>
      <input class="mono number" type="number" step="10" bind:value={track.delay} />
    </div>
  {/if}
{/snippet}

<Dialog title="Container" note={baseName(project.targetFile)} width="820px" height="560px">
  <div class="body">
    <nav>
      {#each tabs as name (name)}
        <button class={['quiet', { open: name === tab }]} onclick={() => (tab = name)}>{name}</button>
      {/each}
    </nav>
    <div class="settings">
      {#if tab === 'General'}
        <h2>General</h2>
        <div class="row"><span>Title</span><input type="text" bind:value={container.title} /></div>
        <div class="row">
          <span>Video track name</span>
          <input type="text" bind:value={container.videoName} />
        </div>
        <div class="row">
          <span>Video language</span>
          <select bind:value={container.videoLanguage}>
            {#each languages(container.videoLanguage) as [code, name] (code)}
              <option value={code}>{name}</option>
            {/each}
          </select>
        </div>
        <div class="row">
          <span>Chapters</span>
          <select bind:value={container.chapters}>
            <option value="source">From source</option>
            <option value="file">From file</option>
            <option value="none">None</option>
          </select>
        </div>
        {#if container.chapters === 'file'}
          <div class="row">
            <span>Chapter file</span>
            <span class="path">
              <input type="text" bind:value={container.chapterFile} />
              <button onclick={chooseChapters}>Browse</button>
            </span>
          </div>
        {/if}
        <h2>Metadata of the source</h2>
        <label class="line">
          <input type="checkbox" bind:checked={container.keepsOrigin} />
          <span>Keep dates, place, device and other tags</span>
        </label>
        {#each file.origin as [name, value], place (place)}
          <div class={['row', { left: !container.keepsOrigin }]}>
            <span class="cut" title={name}>{name}</span>
            <span class="mono cut selectable" title={value}>{value}</span>
          </div>
        {:else}
          <p class="muted">There is none in this file.</p>
        {/each}
      {:else if tab === 'Attachments'}
        <h2>Attachments</h2>
        {#each file.attachments as attachment, place (place)}
          <label class="line">
            <input
              type="checkbox"
              checked={!container.dropped.includes(place)}
              onchange={(event) => toggleAttachment(place, event.currentTarget.checked)}
            />
            <span class="cut grow">{attachment.name}</span>
            <span class="mono muted">{fileSize(attachment.size)}</span>
          </label>
        {/each}
        {#each container.added as path, place (place)}
          <div class="line">
            <span class="cut grow" title={path}>{baseName(path)}</span>
            <button class="link" onclick={() => container.added.splice(place, 1)}>Remove</button>
          </div>
        {/each}
        <button class="add" onclick={attach}>Add file</button>
      {:else if tab === 'Tags'}
        <h2>Tags</h2>
        {#each container.tags as tag, place (place)}
          <div class="row tag">
            <input type="text" aria-label="Tag name" placeholder="Name" bind:value={tag[0]} />
            <input type="text" aria-label="Tag value" placeholder="Value" bind:value={tag[1]} />
            <button class="link" onclick={() => container.tags.splice(place, 1)}>Remove</button>
          </div>
        {/each}
        <button class="add" onclick={() => container.tags.push(['', ''])}>Add tag</button>
      {:else}
        {#each tracks as { info, track } (info.index)}
          <h2>
            {track.name || (info.kind === 'audio' ? 'Audio' : 'Subtitle')}
            <span class="mono muted">{track.action === 'Copy' ? info.codec : track.action}</span>
          </h2>
          {@render trackRows(track, info.kind === 'audio')}
        {:else}
          <p class="muted">
            {tab === 'Audio' ? 'No audio in the output.' : 'No subtitles in the output.'}
          </p>
        {/each}
      {/if}
    </div>
  </div>
</Dialog>

<style>
  .body {
    display: grid;
    min-height: 0;
    flex: 1;
    grid-template-columns: 160px minmax(0, 1fr);
  }

  nav {
    padding: 8px;
    border-right: 1px solid var(--line);
  }

  nav button {
    display: block;
    width: 100%;
    padding: 4px 9px;
    text-align: left;
  }

  .open {
    background: #38383d;
  }

  .settings {
    overflow: auto;
    padding: 6px 16px 16px;
  }

  h2 {
    margin: 0;
    padding: 10px 0 5px;
    font-size: 13px;
    font-weight: 600;
  }

  h2 span {
    margin-left: 6px;
  }

  .row,
  .line {
    min-height: 36px;
    border-top: 1px solid var(--card);
    color: var(--soft);
  }

  .row {
    grid-template-columns: 170px minmax(0, 1fr);
  }

  .left {
    opacity: 0.45;
  }

  .tag {
    grid-template-columns: 170px minmax(0, 1fr) 50px;
  }

  .line {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .path {
    display: flex;
    gap: 6px;
  }

  .number {
    width: 96px;
  }

  .add {
    margin-top: 10px;
  }
</style>
