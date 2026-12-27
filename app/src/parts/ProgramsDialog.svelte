<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import { app } from '../lib/app.svelte.ts';
  import Dialog from './Dialog.svelte';

  const ROWS = [
    ['av1enc', 'av1enc, for AV1'],
    ['x264', 'x264'],
    ['x265', 'x265'],
  ] as const;

  type Program = (typeof ROWS)[number][0];

  async function choose(program: Program) {
    const path = await open({ title: `Where is ${program}?` });
    if (path) await app.choosePrograms({ ...app.ownPrograms, [program]: path });
  }

  async function forget(program: Program) {
    const { [program]: _, ...others } = app.ownPrograms;
    await app.choosePrograms(others);
  }
</script>

<Dialog title="Programs">
  <div class="list">
    {#each ROWS as [program, label] (program)}
      <div class="row">
        <span>{label}</span>
        <span class={['mono cut', { missing: !app.programs?.[program] }]}>
          {app.programs?.[program] || 'Not found'}
        </span>
        {#if app.ownPrograms[program]}
          <button class="link" onclick={() => forget(program)}>Reset</button>
        {/if}
        <button onclick={() => choose(program)}>Browse</button>
      </div>
    {/each}
  </div>
</Dialog>

<style>
  .list {
    padding: 6px 16px 12px;
  }

  .row {
    display: flex;
    min-height: 40px;
  }

  .row span:first-child {
    width: 110px;
    color: var(--soft);
  }

  .mono {
    flex: 1;
  }

  .missing {
    color: var(--warm);
  }
</style>
