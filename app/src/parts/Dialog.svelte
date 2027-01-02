<script lang="ts">
  import type { Snippet } from 'svelte';
  import { app } from '../lib/app.svelte.ts';

  let {
    title,
    note = '',
    width = '620px',
    height = 'auto',
    head,
    hasDone = true,
    onclose = () => (app.dialog = null),
    children,
  }: {
    title: string;
    note?: string;
    width?: string;
    height?: string;
    head?: Snippet;
    /** Whether it is closed at the top. If not, it has its own buttons. */
    hasDone?: boolean;
    onclose?: () => void;
    children: Snippet;
  } = $props();
</script>

<div class="shade">
  <div
    class="dialog"
    role="dialog"
    aria-label={title}
    style:width="min({width}, 100%)"
    style:height={height === 'auto' ? 'auto' : `min(${height}, 100%)`}
  >
    <header>
      <b>{title}</b>
      <span class={['muted cut', { grow: !head }]}>{note}</span>
      {@render head?.()}
      {#if hasDone}<button class="main" onclick={onclose}>Done</button>{/if}
    </header>
    {@render children()}
  </div>
</div>

<style>
  .shade {
    position: fixed;
    z-index: 40;
    display: grid;
    padding: 24px;
    background: rgb(14 14 17 / 60%);
    inset: 0;
    place-items: center;
  }

  .dialog {
    display: flex;
    overflow: hidden;
    max-height: 100%;
    flex-direction: column;
    border: 1px solid #4a4a50;
    border-radius: 12px;
    background: var(--panel);
  }

  header {
    display: flex;
    flex: none;
    align-items: center;
    padding: 11px 14px;
    border-bottom: 1px solid var(--line);
    gap: 12px;
  }
</style>
