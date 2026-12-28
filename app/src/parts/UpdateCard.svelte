<script lang="ts">
  /* What stands at the bottom left: news about updates, or only the version. */
  import { app } from '../lib/app.svelte.ts';
  import Icon from './Icon.svelte';

  const { releases } = app;

  interface Card {
    title: string;
    text: string;
    button?: string;
    act?: () => void;
  }

  const show = () => (app.dialog = { name: 'news' });

  const card = $derived.by((): Card | null => {
    const { phase, isHidden, isInstalled, isAfterJobs, isForLater, error, version } = releases;
    if (phase === 'updated') {
      return { title: 'Updated', text: `This is TracerForge ${version} now.`, button: 'What is new', act: show };
    }
    if (isHidden || phase === 'nothing') return null;
    const name = `TracerForge ${releases.release?.version}`;
    if (phase === 'downloading') return { title: 'Downloading the update', text: name };
    if (phase === 'failed') {
      return { title: 'The update failed', text: error, button: 'Try again', act: () => void releases.go() };
    }
    if (phase === 'available') {
      const act = isInstalled ? () => void releases.go() : show;
      return { title: 'New version', text: name, button: isInstalled ? 'Update' : 'Show', act };
    }
    if (isAfterJobs) {
      const act = () => (releases.isAfterJobs = false);
      return { title: 'Update after the jobs', text: `${name} is installed when the last job is finished.`, button: 'Not now', act };
    }
    const text = isForLater ? `${name} is installed when you close the program.` : name;
    return { title: 'Update ready', text, button: 'Show', act: show };
  });
</script>

{#if card}
  <div class="card" role="status">
    <b>{card.title}</b>
    <span class="muted">{card.text}</span>
    {#if releases.phase === 'downloading'}
      <span class="bar"><i style:width="{releases.done * 100}%"></i></span>
    {:else}
      <button onclick={card.act}>{card.button}</button>
      <button class="quiet hide" title="Hide" onclick={() => releases.hide()}>
        <Icon name="close" size={12} />
      </button>
    {/if}
  </div>
{:else}
  <button
    class="quiet version"
    title="Version and updates"
    onclick={() => (app.dialog = { name: 'updates' })}
  >
    TracerForge {releases.version}
  </button>
{/if}

<style>
  .card {
    position: relative;
    display: grid;
    flex: none;
    padding: 8px 10px 9px;
    border: 1px solid var(--line);
    margin: 8px;
    border-radius: 9px;
    background: var(--card);
    font-size: 12px;
    gap: 1px;
  }

  b {
    padding-right: 20px;
  }

  .muted {
    overflow-wrap: anywhere;
  }

  .card > button:not(.hide) {
    padding: 3px;
    margin-top: 7px;
    font-size: 12px;
  }

  .hide {
    position: absolute;
    top: 5px;
    right: 5px;
    padding: 4px;
    color: var(--muted);
  }

  .bar {
    overflow: hidden;
    height: 3px;
    margin: 8px 0 3px;
    border-radius: 2px;
    background: #151517;
  }

  .bar i {
    display: block;
    height: 3px;
    background: #d4d4d8;
  }

  .version {
    padding: 4px 8px;
    margin: 6px 8px;
    color: var(--muted);
    font-size: 12px;
    text-align: left;
  }
</style>
