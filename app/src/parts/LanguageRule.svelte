<script lang="ts">
  /* Which languages of one kind of track a template keeps. */
  import { isLanguage, languageName, languages } from '../lib/container.ts';
  import Icon from './Icon.svelte';

  interface Props {
    label: string;
    /** All, if this is not given. */
    codes?: string[];
    onchange: (codes: string[] | undefined) => void;
  }
  let { label, codes, onchange }: Props = $props();

  const mode = $derived(!codes ? 'all' : codes.length ? 'only' : 'none');
  /** Before the first language is chosen. */
  let isChoosing = $state(false);
  const shown = $derived(isChoosing && mode !== 'only' ? 'only' : mode);

  function choose(next: typeof mode) {
    isChoosing = next === 'only';
    if (next !== 'only') onchange(next === 'all' ? undefined : []);
  }
</script>

<div class="row">
  <span>{label}</span>
  <div class="segments" role="group" aria-label={label}>
    <button aria-pressed={shown === 'all'} onclick={() => choose('all')}>All</button>
    <button aria-pressed={shown === 'only'} onclick={() => choose('only')}>Only some languages</button>
    <button aria-pressed={shown === 'none'} onclick={() => choose('none')}>None</button>
  </div>
</div>
{#if shown === 'only'}
  <div class="chips">
    {#each codes ?? [] as code (code)}
      <button
        title="Leave out {languageName(code)}"
        onclick={() => {
          isChoosing = true;
          onchange(codes?.filter((other) => other !== code));
        }}
      >
        {languageName(code)} <Icon name="close" size={11} />
      </button>
    {/each}
    <select
      aria-label="Add a language"
      value=""
      onchange={(event) => {
        onchange([...(codes ?? []), event.currentTarget.value]);
        event.currentTarget.value = '';
      }}
    >
      <option value="" disabled>Add language</option>
      {#each languages('und').filter(([code]) => !codes?.some((other) => isLanguage(other, code))) as [code, name] (code)}
        <option value={code}>{name}</option>
      {/each}
    </select>
  </div>
{/if}

<style>
  .row > span {
    color: var(--soft);
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    padding: 3px 0 7px 96px;
    gap: 6px;
  }

  .chips button {
    display: flex;
    height: 28px;
    align-items: center;
    padding: 0 8px 0 10px;
    border-radius: 14px;
    gap: 6px;
  }

  select {
    width: 128px;
  }
</style>
