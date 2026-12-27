<script lang="ts">
  /* Edits the names and the order in the menus of profiles and presets. */
  import { type EntryList, app } from '../lib/app.svelte.ts';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';

  let { list }: { list: EntryList } = $props();

  const TITLES = {
    profiles: 'Encoder profiles',
    filterPresets: 'Filter presets',
    templates: 'Templates',
  };

  const entries = $derived(app.entries(list));

  function swap(place: number, other: number) {
    [entries[place], entries[other]] = [entries[other], entries[place]];
  }

  function clone(place: number) {
    const copy = $state.snapshot(entries[place]);
    entries.splice(place + 1, 0, { ...copy, id: Date.now(), name: `${copy.name} copy` });
  }
</script>

<Dialog title={TITLES[list]}>
  {#snippet head()}
    <span class="grow"></span>
    <button disabled={!app.current} onclick={() => app.keep(list)}>Save current</button>
  {/snippet}
  <div class="list">
    <div class="entry muted"><span>Submenu</span><span>Name</span></div>
    {#each entries as entry, place (entry.id)}
      <div class="entry">
        <input type="text" aria-label="Submenu" bind:value={entry.group} />
        <input type="text" aria-label="Name" bind:value={entry.name} />
        <span class="tools">
          <button
            class="quiet icon"
            title="Move up"
            disabled={place === 0}
            onclick={() => swap(place, place - 1)}
          >
            <Icon name="up" />
          </button>
          <button
            class="quiet icon"
            title="Move down"
            disabled={place === entries.length - 1}
            onclick={() => swap(place, place + 1)}
          >
            <Icon name="down" />
          </button>
          <button class="link" onclick={() => clone(place)}>Clone</button>
          <button class="link" onclick={() => entries.splice(place, 1)}>Remove</button>
        </span>
      </div>
    {/each}
  </div>
</Dialog>

<style>
  .list {
    overflow: auto;
    padding: 8px 14px 14px;
  }

  .entry {
    display: grid;
    min-height: 35px;
    align-items: center;
    gap: 8px;
    grid-template-columns: 130px minmax(0, 1fr) 176px;
  }

  .entry.muted {
    min-height: 24px;
    padding: 0 8px;
    font-size: 12px;
  }

  .tools {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .link {
    margin-left: 8px;
  }
</style>
