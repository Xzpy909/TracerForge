<script lang="ts">
  /* The name of a file. Where there is no room for all of it, the part stays that
     tells it from its neighbors. */
  import type { NameParts } from '../lib/names.ts';

  let { name, parts, title = name }: { name: string; parts?: NameParts; title?: string } = $props();

  const [before, own, after] = $derived(parts ?? ['', name, '']);
</script>

<span class="name" {title}>
  {#if before}<span class="same before">{before}</span>{/if}<span class={['own', { marked: before }]}>{own}</span
  >{#if after}<span class="same after">{after}</span>{/if}
</span>

<style>
  .name {
    display: flex;
    overflow: hidden;
    min-width: 0;
  }

  span > span {
    overflow: hidden;
    flex: none;
    text-overflow: ellipsis;
    white-space: pre;
  }

  .own {
    max-width: 100%;
  }

  .same {
    color: var(--muted);
  }

  .marked {
    max-width: calc(100% - 30px);
    font-weight: 600;
  }

  /* The end goes first, then the beginning. */
  .before {
    min-width: 30px;
    flex-shrink: 1;
  }

  .after {
    flex-shrink: 1000;
  }
</style>
