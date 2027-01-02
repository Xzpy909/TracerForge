<script lang="ts">
  /* All templates, with what each of them does. */
  import { app } from '../lib/app.svelte.ts';
  import { type Template, describe } from '../lib/presets.ts';

  interface Props {
    chosen: number | null;
    /** What to offer besides the templates. */
    other?: [name: string, text: string];
    onchoose: (template: Template | null) => void;
  }
  let { chosen, other, onchoose }: Props = $props();

  const groups = $derived([...new Set(app.templates.map(({ group }) => group))]);

  function key(event: KeyboardEvent) {
    const by = { ArrowUp: -1, ArrowDown: 1 }[event.key];
    if (!by) return;
    event.preventDefault();
    const buttons = [...(event.currentTarget as HTMLElement).querySelectorAll('button')];
    const next = buttons[buttons.indexOf(document.activeElement as HTMLButtonElement) + by];
    next?.focus();
    next?.click();
  }
</script>

<div class="list" role="radiogroup" aria-label="Template" tabindex="-1" onkeydown={key}>
  {#if other}
    <button role="radio" aria-checked={chosen === null} onclick={() => onchoose(null)}>
      <b>{other[0]}</b>
      <span class="muted">{other[1]}</span>
    </button>
  {/if}
  {#each groups as group (group)}
    {#if group}<div class="muted group">{group}</div>{/if}
    {#each app.templates.filter((template) => template.group === group) as template (template.id)}
      {const [video, tracks] = $derived(describe(template))}
      <button role="radio" aria-checked={chosen === template.id} onclick={() => onchoose(template)}>
        <b class="cut">{template.name}</b>
        <span class="muted cut">{video}</span>
        <span class="muted cut">{tracks}</span>
      </button>
    {/each}
  {/each}
</div>

<style>
  .list {
    display: flex;
    overflow: auto;
    min-height: 0;
    flex: 1;
    flex-direction: column;
    padding: 8px;
    gap: 2px;
  }

  .group {
    padding: 8px 10px 2px;
    font-size: 12px;
  }

  button {
    display: grid;
    padding: 7px 10px 8px;
    border-color: transparent;
    background: none;
    line-height: 17px;
    text-align: left;
  }

  button span {
    font-size: 12px;
  }

  button:hover {
    border-color: transparent;
    background: var(--card);
  }

  button[aria-checked='true'] {
    border-color: #6b6b72;
    background: #38383d;
  }
</style>
