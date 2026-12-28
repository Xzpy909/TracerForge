<script lang="ts">
  /* A menu whose submenus open beside it. */
  import { app } from '../lib/app.svelte.ts';
  import type { MenuItem } from '../lib/menu.ts';
  import Icon from './Icon.svelte';

  const WIDTH = 200;
  const ROW = 28;
  const LINE = 11;
  const EDGE = 6;

  let { items, x, y }: { items: () => MenuItem[]; x: number; y: number } = $props();

  /** The number of the open item in each menu. */
  let path = $state<number[]>([]);

  const heightOf = (list: MenuItem[]) =>
    list.reduce((sum, item) => sum + ROW + (item.hasLine ? LINE : 0), 0);

  const columns = $derived.by(() => {
    const goesRight = x + WIDTH * 3 < innerWidth;
    const result: { items: MenuItem[]; left: number; top: number }[] = [];
    let list: MenuItem[] | undefined = items();
    let left = Math.max(EDGE, Math.min(x, innerWidth - WIDTH - EDGE));
    let top = y;
    for (let depth = 0; list; depth++) {
      top = Math.max(EDGE, Math.min(top, innerHeight - heightOf(list) - 12 - EDGE));
      result.push({ items: list, left, top });
      const place: number | undefined = path[depth];
      const next: MenuItem | undefined = place === undefined ? undefined : list[place];
      if (!next?.items) break;
      top += heightOf(list.slice(0, place)) + (next.hasLine ? LINE : 0);
      left = Math.max(EDGE, left + (goesRight ? WIDTH - 4 : 4 - WIDTH));
      list = next.items;
    }
    return result;
  });

  function enter(depth: number, place: number, item: MenuItem) {
    path = [...path.slice(0, depth), ...(item.items ? [place] : [])];
  }

  function choose(depth: number, place: number, item: MenuItem) {
    if (item.items) {
      enter(depth, place, item);
      return;
    }
    if (!item.staysOpen) app.menu = null;
    item.run?.();
  }
</script>

<div class="behind" role="presentation" onpointerdown={() => (app.menu = null)}></div>
{#each columns as column, depth (depth)}
  <div class="menu" role="menu" style:left="{column.left}px" style:top="{column.top}px">
    {#each column.items as item, place (place)}
      {#if item.hasLine}<hr />{/if}
      <button
        role="menuitem"
        disabled={item.isDisabled}
        aria-expanded={item.items ? path[depth] === place : undefined}
        onpointerenter={() => enter(depth, place, item)}
        onclick={() => choose(depth, place, item)}
      >
        <span class="tick">{item.isTicked ? '✓' : ''}</span>
        <span class="cut grow">{item.text}</span>
        {#if item.note}<span class="muted note">{item.note}</span>{/if}
        {#if item.items}<Icon name="next" size={12} />{/if}
      </button>
    {/each}
  </div>
{/each}

<style>
  .behind {
    position: fixed;
    z-index: 49;
    inset: 0;
  }

  .menu {
    position: fixed;
    z-index: 50;
    overflow: auto;
    width: 200px;
    max-height: calc(100vh - 12px);
    padding: 5px;
    border: 1px solid #4a4a50;
    border-radius: 8px;
    background: #2c2c2f;
    box-shadow: 0 18px 44px rgb(14 14 17 / 55%);
  }

  hr {
    margin: 5px 0;
    border: 0;
    border-top: 1px solid var(--edge);
  }

  button {
    display: flex;
    width: 100%;
    height: 28px;
    align-items: center;
    padding: 0 8px;
    border: 0;
    border-radius: 5px;
    background: none;
    gap: 8px;
    text-align: left;
  }

  button:not(:disabled):hover,
  button[aria-expanded='true'] {
    background: #3a3a3f;
  }

  .tick {
    width: 12px;
    flex: none;
  }

  .note {
    font-size: 12px;
  }
</style>
