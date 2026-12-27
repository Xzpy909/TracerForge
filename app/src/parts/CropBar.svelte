<script lang="ts">
  import { app } from '../lib/app.svelte.ts';
  import type { Project } from '../lib/project.svelte.ts';

  let { project }: { project: Project } = $props();

  const SIDES = ['left', 'top', 'right', 'bottom'] as const;
  const SMALLEST = 16;

  const { width, height } = $derived(project.file.video);

  function set(side: (typeof SIDES)[number], typed: number) {
    const { crop } = project;
    const isWide = side === 'left' || side === 'right';
    const other = { left: crop.right, right: crop.left, top: crop.bottom, bottom: crop.top }[side];
    const most = (isWide ? width : height) - other - SMALLEST;
    // Colors are stored for two pixels at once.
    crop[side] = Math.floor(Math.min(most, Math.max(0, typed || 0)) / 2) * 2;
    crop.isOn = true;
  }

  function reset() {
    project.crop = { isOn: false, left: 0, top: 0, right: 0, bottom: 0 };
  }

  function done() {
    const { crop } = project;
    crop.isOn = crop.left + crop.top + crop.right + crop.bottom > 0;
    app.isCropping = false;
  }
</script>

<div>
  <b>Crop</b>
  {#each SIDES as side (side)}
    <label>
      {side[0].toUpperCase() + side.slice(1)}
      <input
        class="mono"
        type="number"
        min="0"
        step="2"
        value={project.crop[side]}
        onchange={(event) => {
          set(side, event.currentTarget.valueAsNumber);
          event.currentTarget.value = String(project.crop[side]);
        }}
      />
    </label>
  {/each}
  <button
    disabled={!project.bars}
    title="Cut off the black bars"
    onclick={() => (project.crop = { isOn: true, ...project.bars! })}
  >
    Auto
  </button>
  <span class="mono muted grow">
    {width - project.crop.left - project.crop.right}×{height -
      project.crop.top -
      project.crop.bottom}
  </span>
  <button onclick={reset}>Reset</button>
  <button class="main" onclick={done}>Done</button>
</div>

<style>
  div {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    padding: 9px 12px;
    border-top: 1px solid var(--line);
    background: var(--card);
    gap: 8px;
  }

  b {
    margin-right: 4px;
  }

  label {
    display: flex;
    align-items: center;
    color: var(--soft);
    gap: 5px;
  }

  input {
    width: 58px !important;
  }
</style>
