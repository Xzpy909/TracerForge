<script lang="ts">
  import { app } from '../lib/app.svelte.ts';
  import { valueOf, findOption } from '../lib/encoders.ts';
  import { clock } from '../lib/format.ts';
  import type { Lane, Part, Project } from '../lib/project.svelte.ts';
  import Icon from './Icon.svelte';

  let { project }: { project: Project } = $props();

  /** How near a chapter catches what is dragged, in pixels. */
  const NEAR = 8;

  let isSliding = false;
  let track = $state<HTMLElement>();

  const hasZones = $derived(project.encoder === 'av1');
  const lanes = $derived<Lane[]>(hasZones ? ['cuts', 'zones'] : ['cuts']);
  const lane = $derived(hasZones ? app.lane : 'cuts');
  const picked = $derived(
    lanes.flatMap((lane) => project[lane]).find((part) => part.id === app.selected),
  );
  const chapters = $derived(project.file.chapters);
  const chapter = $derived(chapters.findLast(({ frame }) => frame <= project.frame));

  function snap(frame: number, width: number): number {
    const reach = (NEAR / width) * project.last;
    const distance = (other: number) => Math.abs(other - frame);
    const nearest = chapters
      .map((chapter) => chapter.frame)
      .reduce((best, other) => (distance(other) < distance(best) ? other : best), Infinity);
    return distance(nearest) <= reach ? nearest : frame;
  }

  function seek(event: Event & { currentTarget: HTMLInputElement }) {
    const { valueAsNumber, clientWidth } = event.currentTarget;
    app.isPlaying = false;
    // The arrow keys must be able to leave a chapter.
    project.goto(isSliding ? snap(valueAsNumber, clientWidth) : valueAsNumber);
    event.currentTarget.value = String(project.frame);
  }

  function step(count: number) {
    app.isPlaying = false;
    project.goto(project.frame + count);
  }

  const usualQuality = () => Number(valueOf('av1', project.values, findOption('av1', 'quant')));

  function mark(side: 'first' | 'last') {
    app.selected = project.mark(lane, side, usualQuality());
  }

  /** Gives a zone a quality of its own, or more or less data. */
  function setKind(zone: Part, isShare: boolean) {
    zone.quality = isShare ? undefined : usualQuality();
    zone.share = isShare ? 150 : undefined;
  }

  function setZone(zone: Part, input: HTMLInputElement) {
    const typed = Math.max(1, Math.round(input.valueAsNumber) || 1);
    if (zone.share === undefined) zone.quality = Math.min(255, typed);
    else zone.share = Math.min(10000, typed);
    input.value = String(zone.share ?? zone.quality);
  }

  const zoneText = ({ quality, share }: Part) => (share === undefined ? (quality ?? '') : `${share}%`);

  function remove() {
    if (app.selected !== null) project.removePart(app.selected);
    app.selected = null;
  }

  function drag(event: PointerEvent, lane: Lane, part: Part, side: 'first' | 'last') {
    event.stopPropagation();
    if (!track) return;
    app.selected = part.id;
    app.lane = lane;
    app.isPlaying = false;
    const { left, width } = track.getBoundingClientRect();
    const move = ({ clientX }: PointerEvent) => {
      const frame = Math.round(((clientX - left) / width) * project.last);
      const snapped = snap(frame, width);
      // A part ends right before the chapter that follows it.
      const isBefore = side === 'last' && snapped !== frame;
      project.move(lane, part.id, side, isBefore ? snapped - 1 : snapped);
    };
    const end = () => {
      removeEventListener('pointermove', move);
      removeEventListener('pointerup', end);
      removeEventListener('pointercancel', end);
    };
    addEventListener('pointermove', move);
    addEventListener('pointerup', end);
    addEventListener('pointercancel', end);
  }

  // Shows as many frames as the filters allow, at the right speed.
  $effect(() => {
    if (!app.isPlaying) return;
    const { frame, fps, last } = project;
    const start = performance.now();
    const timer = setInterval(() => {
      if (app.previewer.isBusy) return;
      const next = frame + Math.round(((performance.now() - start) / 1000) * fps);
      project.goto(next);
      if (next >= last) app.isPlaying = false;
    }, 10);
    return () => clearInterval(timer);
  });

  function key(event: KeyboardEvent) {
    const { target } = event;
    const isTyping =
      target instanceof HTMLSelectElement ||
      (target instanceof HTMLInputElement && !['range', 'checkbox'].includes(target.type));
    if (isTyping || app.dialog || app.menu || event.ctrlKey || event.metaKey || event.altKey) return;
    const pressed = event.key.toLowerCase();
    if (pressed === 'i') mark('first');
    else if (pressed === 'o') mark('last');
    else if (pressed === 'delete' && picked) remove();
    else if (pressed === ' ' && !(target instanceof HTMLButtonElement)) {
      app.isPlaying = !app.isPlaying;
    } else if (target instanceof HTMLInputElement && target.type === 'range') return;
    else if (pressed === 'arrowleft') step(event.shiftKey ? -100 : -1);
    else if (pressed === 'arrowright') step(event.shiftKey ? 100 : 1);
    else return;
    event.preventDefault();
  }
</script>

<svelte:window onkeydown={key} onpointerup={() => (isSliding = false)} />

<section>
  <div class="slider">
    {#each chapters as mark, place (place)}
      <i class={{ now: mark === chapter }}
       
        style:left="calc(6px + (100% - 12px) * {mark.frame / Math.max(1, project.last)})"
      ></i>
    {/each}
    <input
      type="range"
      aria-label="Position"
      min="0"
      max={project.last}
      value={project.frame}
      onpointerdown={() => (isSliding = true)}
      oninput={seek}
    />
  </div>

  {#each lanes as lane (lane)}
    <div class="lane" role="presentation" bind:this={track} onpointerdown={() => (app.selected = null)}>
      {#each project[lane] as part (part.id)}
        <div
          class={['part', lane, { picked: part.id === app.selected }]}
         
          role="presentation"
          title="{part.first}–{part.last}"
          style:left="{(part.first / Math.max(1, project.last)) * 100}%"
          style:width="{((part.last - part.first) / Math.max(1, project.last)) * 100}%"
          onpointerdown={(event) => {
            event.stopPropagation();
            app.selected = part.id;
            app.lane = lane;
          }}
        >
          <span class="mono">{zoneText(part)}</span>
          <i style:left="-6px" role="presentation" onpointerdown={(event) => drag(event, lane, part, 'first')}></i>
          <i style:right="-6px" role="presentation" onpointerdown={(event) => drag(event, lane, part, 'last')}></i>
        </div>
      {/each}
    </div>
  {/each}

  <div class="tools">
    <button class="quiet icon" title="Back 100 frames (Shift+Left)" onclick={() => step(-100)}>
      <Icon name="first" />
    </button>
    <button class="quiet icon" title="Back 1 frame (Left)" onclick={() => step(-1)}>
      <Icon name="back" />
    </button>
    <button
      class="quiet icon"
      title="{app.isPlaying ? 'Pause' : 'Play'} (Space)"
      onclick={() => (app.isPlaying = !app.isPlaying)}
    >
      <Icon name={app.isPlaying ? 'pause' : 'play'} />
    </button>
    <button class="quiet icon" title="Forward 1 frame (Right)" onclick={() => step(1)}>
      <Icon name="next" />
    </button>
    <button class="quiet icon" title="Forward 100 frames (Shift+Right)" onclick={() => step(100)}>
      <Icon name="last" />
    </button>
    <input
      class="mono frame"
      type="number"
      aria-label="Frame"
      min="0"
      max={project.last}
      value={project.frame}
      onchange={(event) => {
        app.isPlaying = false;
        project.goto(event.currentTarget.valueAsNumber || 0);
        event.currentTarget.value = String(project.frame);
      }}
    />
    <span class="mono muted">{clock(project.frame / project.fps, true)}</span>
    <span class="chapter cut">{chapter?.name ?? ''}</span>
    {#if hasZones}
      <div class="segments">
        <button
          aria-pressed={lane === 'cuts'}
          title="Keep only these parts"
          onclick={() => (app.lane = 'cuts')}
        >
          Cut
        </button>
        <button
          aria-pressed={lane === 'zones'}
          title="Better or worse quality for these parts"
          onclick={() => (app.lane = 'zones')}
        >
          Zone
        </button>
      </div>
    {/if}
    <button class="icon" title="Start here (I)" onclick={() => mark('first')}>
      <Icon name="start" />
    </button>
    <button class="icon" title="End here (O)" onclick={() => mark('last')}>
      <Icon name="end" />
    </button>
    <span class="grow"></span>
    {#if picked}
      <div class="picked-tools">
        <span class="mono">{clock((picked.last - picked.first + 1) / project.fps)}</span>
        {#if picked.quality !== undefined || picked.share !== undefined}
          <div class="zone">
            <select
              aria-label="What the zone changes"
              title="Quality: a quantizer for this part. Data %: about how much data it gets, compared with no zone"
              value={picked.share === undefined ? 'quality' : 'share'}
              onchange={(event) => setKind(picked, event.currentTarget.value === 'share')}
            >
              <option value="quality">Quality</option>
              <option value="share">Data %</option>
            </select>
            <input
              class="mono"
              type="number"
              aria-label="Value of the zone"
              min="1"
              max={picked.share === undefined ? 255 : 10000}
              value={picked.share ?? picked.quality}
              onchange={(event) => setZone(picked, event.currentTarget)}
            />
          </div>
        {/if}
        <button class="quiet icon" title="Delete (Del)" onclick={remove}><Icon name="trash" /></button>
      </div>
    {/if}
  </div>
</section>

<style>
  section {
    padding: 8px 12px 9px;
    border-top: 1px solid var(--line);
    background: var(--panel);
  }

  .slider {
    position: relative;
    height: 20px;
  }

  .slider i {
    position: absolute;
    top: 2px;
    width: 2px;
    height: 16px;
    margin-left: -1px;
    border-radius: 1px;
    background: #77777e;
  }

  .slider .now {
    background: #e6e6e6;
  }

  .slider input {
    position: relative;
  }

  .lane {
    position: relative;
    height: 18px;
    margin: 0 6px;
  }

  .lane::before {
    position: absolute;
    top: 8px;
    right: -6px;
    left: -6px;
    height: 2px;
    border-radius: 1px;
    background: var(--card);
    content: '';
  }

  .part {
    position: absolute;
    top: 4px;
    min-width: 3px;
    height: 10px;
    background: var(--color);
    color: #1c1c1f;
    cursor: pointer;
    opacity: 0.7;
    text-align: center;
  }

  .cuts {
    --color: #b4b4b8;
  }

  .zones {
    --color: #a79bff;
  }

  .part:hover,
  .picked {
    opacity: 1;
  }

  .part span {
    display: block;
    overflow: hidden;
    font-size: 10px;
    font-weight: 600;
    line-height: 10px;
  }

  .part i {
    position: absolute;
    top: -1px;
    width: 12px;
    height: 12px;
    border: 2px solid var(--color);
    border-radius: 50%;
    background: var(--panel);
    cursor: ew-resize;
    touch-action: none;
  }

  .part i:hover {
    background: var(--color);
  }

  .picked i {
    border-color: #fff;
  }

  .tools {
    display: flex;
    min-height: 30px;
    flex-wrap: wrap;
    align-items: center;
    margin-top: 5px;
    gap: 4px;
  }

  .frame {
    width: 66px;
    margin: 0 4px;
  }

  .chapter {
    max-width: 110px;
    margin-left: 6px;
    color: var(--soft);
  }

  .segments {
    margin: 0 4px 0 6px;
  }

  .picked-tools {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .zone {
    display: flex;
    margin-left: 4px;
    gap: 4px;
  }

  .zone select {
    width: 80px;
    padding-right: 18px;
    background-position: right 4px center;
    color: var(--violet);
  }

  .zone input {
    width: 50px;
  }
</style>
