<script lang="ts">
  import { app } from '../lib/app.svelte.ts';
  import { colorNote } from '../lib/colors.ts';
  import {
    ENCODER_NAMES,
    allOptions,
    isChanged,
    isVisible,
    mainOptions,
    valueOf,
    withValue,
  } from '../lib/encoders.ts';
  import { MEGABYTE } from '../lib/format.ts';
  import { type MenuItem, grouped } from '../lib/menu.ts';
  import { hasSameValues } from '../lib/presets.ts';
  import type { Project } from '../lib/project.svelte.ts';
  import Icon from './Icon.svelte';
  import OptionField from './OptionField.svelte';

  let { project }: { project: Project } = $props();

  /** The one that was chosen, or else one with the same values. */
  const profile = $derived(
    app.profiles.find(({ id }) => id === project.profile) ??
      app.profiles.find(
        ({ encoder, values }) =>
          encoder === project.encoder && hasSameValues(values, project.values),
      ),
  );
  const options = $derived(
    mainOptions(project.encoder).filter((option) =>
      isVisible(project.encoder, project.values, option),
    ),
  );
  const changes = $derived(
    allOptions(project.encoder).filter((option) =>
      isChanged(project.encoder, project.values, option),
    ).length,
  );
  const isEdited = $derived(
    profile &&
      allOptions(project.encoder).some(
        (option) =>
          valueOf(project.encoder, project.values, option) !==
          valueOf(project.encoder, profile.values, option),
      ),
  );

  const color = $derived.by(() => {
    const note = colorNote(project.colors, project.encoder, project.values);
    // Its colors have no number that could be told.
    const isOwn = project.file.video.hdr.dolbyVision?.profile === '5';
    return note || (isOwn ? 'Those of Dolby Vision' : 'Not in the file');
  });

  const bitrate = $derived(options.find(({ key }) => key === 'bitrate'));
  const seconds = $derived(project.kept / project.fps);
  /** Megabytes of the finished file. */
  const size = $derived.by(() => {
    if (!bitrate) return 0;
    const video = Number(valueOf(project.encoder, project.values, bitrate));
    return (video * 125 * seconds + project.rest.bytes) / MEGABYTE;
  });

  /** Chooses the bitrate that leads to a size. */
  function setSize(input: HTMLInputElement) {
    const typed = input.valueAsNumber;
    if (bitrate && typed > 0) {
      const rate = Math.round((typed * MEGABYTE - project.rest.bytes) / 125 / seconds);
      const [low, high] = bitrate.range ?? [1, Infinity];
      const value = Math.min(high, Math.max(low, 1, rate));
      project.values = withValue(project.encoder, project.values, bitrate, value);
    }
    input.value = shownSize(size);
  }

  const shownSize = (size: number) => size.toFixed(size < 100 ? 1 : 0);

  const items = (): MenuItem[] => [
    ...grouped(
      app.profiles.map((other) => ({
        path: other.group ? [other.group] : [],
        item: {
          text: other.name,
          isTicked: other === profile,
          run: () => app.pickProfile(other),
        },
      })),
    ),
    { text: 'Save current', hasLine: true, run: () => app.keep('profiles') },
    { text: 'Edit profiles', run: () => (app.dialog = { name: 'entries', list: 'profiles' }) },
  ];
</script>

<section class="card">
  <button class="profile" onclick={(event) => app.showMenu(event, items)}>
    <span class="muted">{profile ? profile.group : ENCODER_NAMES[project.encoder]}</span>
    <b class="cut grow">{profile?.name ?? 'Custom'}</b>
    <span class="muted">{isEdited ? 'Changed' : ''}</span>
    <Icon name="down" size={13} />
  </button>
  {#each options as option (option.key)}
    <div class="row">
      <span class="cut label" title={option.option}>{option.label}</span>
      <OptionField {project} {option} hasSlider />
    </div>
    {#if option === bitrate}
      <div class="row">
        <span class="label">Size</span>
        <div class="size">
          <span class="muted cut">
            MB, {project.rest.isComplete ? 'whole file' : 'without some sound'}
          </span>
          <input
            class="mono"
            type="number"
            aria-label="Size in megabytes"
            title="Type a size to get the bitrate for it"
            min="0"
            step="any"
            value={shownSize(size)}
            onchange={(event) => setSize(event.currentTarget)}
          />
        </div>
      </div>
    {/if}
  {/each}
  {#if project.encoder === 'av1'}
    <div class="row">
      <span class="label">Color</span>
      <button
        class="link cut color"
        title="What the video says about its colors"
        onclick={() => (app.dialog = { name: 'options', onlyChanged: false, category: 'Color' })}
      >
        {color}
      </button>
    </div>
  {/if}
  {#each project.hdrRows as { kind, label, note, canKeep } (kind)}
    <label class="row">
      <span class="label">{label}</span>
      <span class="keep">
        <span class="muted cut">{note}</span>
        <input
          type="checkbox"
          disabled={!canKeep}
          checked={canKeep && project.hdr[kind]}
          onchange={(event) => (project.hdr[kind] = event.currentTarget.checked)}
        />
      </span>
    </label>
  {/each}
  <footer>
    <button class="link" onclick={() => (app.dialog = { name: 'options', onlyChanged: false })}>
      Options
    </button>
    <button class="link" onclick={() => (app.dialog = { name: 'options', onlyChanged: true })}>
      {changes}
      {changes === 1 ? 'setting' : 'settings'} changed
    </button>
  </footer>
</section>

<style>
  .profile {
    display: flex;
    width: 100%;
    align-items: center;
    padding: 6px 9px;
    margin-bottom: 6px;
    background: var(--field);
    gap: 8px;
    text-align: left;
  }

  .label {
    color: var(--soft);
  }

  .size {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 62px;
    align-items: center;
    gap: 10px;
  }

  .color {
    justify-self: end;
    max-width: 100%;
  }

  .keep {
    display: flex;
    min-width: 0;
    align-items: center;
    justify-content: flex-end;
    gap: 10px;
  }

  footer {
    display: flex;
    justify-content: space-between;
    margin-top: 5px;
  }
</style>
