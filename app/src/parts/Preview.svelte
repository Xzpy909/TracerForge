<script lang="ts">
  import { untrack } from 'svelte';
  import { app } from '../lib/app.svelte.ts';
  import type { Project } from '../lib/project.svelte.ts';
  import CropBar from './CropBar.svelte';
  import Picture from './Picture.svelte';

  let { project }: { project: Project } = $props();

  let width = $state(0);
  let height = $state(0);
  let stage = $state<HTMLElement>();

  const { previewer } = app;
  const showsSource = $derived(app.view === 'source' || app.isCropping);
  const isSplit = $derived(app.view === 'split' && !app.isCropping);

  $effect(() => {
    const request = {
      path: project.file.path,
      script: project.previewScript,
      frame: project.frame,
      filteredFrame: project.frame * project.factor,
      needs: { source: showsSource || isSplit, filtered: !showsSource },
    };
    untrack(() => previewer.show(request));
  });

  const isLoaded = $derived(previewer.path === project.file.path);
  const source = $derived(isLoaded ? previewer.source : null);
  const filtered = $derived(isLoaded ? previewer.filtered : null);

  /** The part of the source that stays after cropping. */
  const area = $derived.by(() => {
    const { width, height } = project.file.video;
    const { isOn, left, top, right, bottom } = project.crop;
    if (showsSource || !isOn) return { left: 0, top: 0, width, height };
    return { left, top, width: width - left - right, height: height - top - bottom };
  });

  const shown = $derived(showsSource ? area : project.size);
  const scale = $derived(
    app.isFit
      ? Math.min(width / shown.width, height / shown.height)
      : 1 / (globalThis.devicePixelRatio || 1),
  );

  function drag(event: PointerEvent) {
    if (!isSplit || !stage || event.button !== 0) return;
    const move = ({ clientX }: PointerEvent) => {
      if (!stage) return;
      const { left, width } = stage.getBoundingClientRect();
      app.split = Math.min(1, Math.max(0, (clientX - left) / width));
    };
    const end = () => {
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', end);
      removeEventListener('pointercancel', end);
    };
    move(event);
    addEventListener('pointermove', move);
    addEventListener('pointerup', end);
    addEventListener('pointercancel', end);
  }

  // A small picture for the list of files.
  $effect(() => {
    const image = source ?? filtered;
    if (!image || project.thumbnail) return;
    const large = new OffscreenCanvas(image.width, image.height);
    large.getContext('2d')?.putImageData(image, 0, 0);
    const small = document.createElement('canvas');
    small.width = 108;
    small.height = 68;
    const zoom = Math.max(small.width / image.width, small.height / image.height);
    const [wide, high] = [image.width * zoom, image.height * zoom];
    const context = small.getContext('2d');
    context?.drawImage(large, (small.width - wide) / 2, (small.height - high) / 2, wide, high);
    project.thumbnail = small.toDataURL('image/jpeg', 0.8);
  });
</script>

<div class="bar">
  <div class="segments">
    <button aria-pressed={app.isFit} onclick={() => (app.isFit = true)}>Fit</button>
    <button aria-pressed={!app.isFit} onclick={() => (app.isFit = false)}>100%</button>
  </div>
  <div class="segments">
    <button aria-pressed={app.view === 'source'} onclick={() => (app.view = 'source')}>
      Source
    </button>
    <button aria-pressed={app.view === 'filtered'} onclick={() => (app.view = 'filtered')}>
      Filtered
    </button>
    <button
      aria-pressed={app.view === 'split'}
      title="Source on the left, filtered on the right"
      onclick={() => (app.view = 'split')}
    >
      A/B
    </button>
  </div>
</div>

<div class={['view', { scrolls: !app.isFit }]} bind:clientWidth={width} bind:clientHeight={height}>
  {#if width && height}
    <div
      class={['stage', { split: isSplit }]}
     
      role="presentation"
      bind:this={stage}
      onpointerdown={drag}
      style:width="{shown.width * scale}px"
      style:height="{shown.height * scale}px"
    >
      {#if source && (showsSource || isSplit)}
        <div class="layer"><Picture image={source} {area} /></div>
      {/if}
      {#if filtered && !showsSource}
        <div class="layer" style:clip-path={isSplit ? `inset(0 0 0 ${app.split * 100}%)` : ''}>
          <Picture image={filtered} />
        </div>
      {/if}
      {#if isSplit}
        <div class="line" style:left="{app.split * 100}%"><i></i></div>
      {/if}
      {#if app.isCropping}
        {const { left, top, right, bottom } = $derived(project.crop)}
        <div
          class="crop"
          style:inset="{top * scale}px {right * scale}px {bottom * scale}px {left * scale}px"
        ></div>
      {/if}
    </div>
  {/if}
  {#if previewer.error}
    <p class="error selectable">{previewer.error}</p>
  {/if}
</div>

{#if app.isCropping}<CropBar {project} />{/if}

<style>
  .bar {
    display: flex;
    justify-content: space-between;
    padding: 6px 12px;
    border-bottom: 1px solid var(--line);
    background: var(--panel);
  }

  .view {
    position: relative;
    display: grid;
    overflow: hidden;
    min-height: 0;
    flex: 1;
    align-content: safe center;
    justify-content: safe center;
  }

  .scrolls {
    overflow: auto;
  }

  .stage {
    position: relative;
    overflow: hidden;
  }

  .split {
    cursor: ew-resize;
    touch-action: none;
  }

  .layer {
    position: absolute;
    inset: 0;
  }

  .line {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    margin-left: -1px;
    background: #fff;
  }

  .line i {
    position: absolute;
    top: 50%;
    left: 50%;
    width: 24px;
    height: 24px;
    border: 2px solid #fff;
    border-radius: 50%;
    background: var(--panel);
    transform: translate(-50%, -50%);
  }

  .crop {
    position: absolute;
    outline: 2000px solid rgb(255 138 128 / 32%);
    box-shadow: 0 0 0 1px #fff;
  }

  .error {
    position: absolute;
    right: 16px;
    bottom: 16px;
    left: 16px;
    margin: 0;
    padding: 9px 12px;
    border: 1px solid #6b4a48;
    border-radius: 8px;
    background: #2f2526;
    color: #ffc2bc;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
</style>
