<script lang="ts">
  /* The control for one setting of an encoder. */
  import { valueName } from '../lib/colors.ts';
  import { type Option, valueOf, withValue } from '../lib/encoders.ts';
  import type { Project } from '../lib/project.svelte.ts';
  import NumberField from './NumberField.svelte';

  let {
    project,
    option,
    hasSlider = false,
  }: {
    project: Pick<Project, 'encoder' | 'values' | 'used' | 'colors'>;
    option: Option;
    hasSlider?: boolean;
  } = $props();

  const value = $derived(valueOf(project.encoder, project.used, option));

  /** What the job takes from the source if nothing is chosen here. */
  const automatic = $derived(project.colors.find(([name]) => name === option.option));
  const automaticName = $derived(automatic && `Automatic: ${valueName(project.encoder, automatic)}`);

  function set(value: number | string | boolean) {
    project.values = withValue(project.encoder, project.values, option, value);
  }
</script>

{#if option.type === 'choice' && hasSlider && option.choices?.length === 2}
  <div class="segments" role="group" aria-label={option.label}>
    {#each option.choices as name, number (number)}
      <button aria-pressed={number === Number(value)} onclick={() => set(number)}>{name}</button>
    {/each}
  </div>
{:else if option.type === 'choice'}
  <select
    aria-label={option.label}
    {value}
    onchange={(event) => set(Number(event.currentTarget.value))}
  >
    {#each option.choices ?? [] as name, number (number)}
      <option value={number}>{(!number && automaticName) || name.trim()}</option>
    {/each}
  </select>
{:else if option.type === 'number'}
  <NumberField label={option.label} value={Number(value)} range={option.range} slider={option.slider} {hasSlider} onchange={set} />
{:else if option.type === 'switch'}
  <input
    type="checkbox"
    aria-label={option.label}
    checked={Boolean(value)}
    onchange={(event) => set(event.currentTarget.checked)}
  />
{:else}
  <input
    class="mono"
    type="text"
    placeholder={automaticName}
    title={String(value) || automaticName}
    aria-label={option.label}
    {value}
    onchange={(event) => set(event.currentTarget.value.trim())}
  />
{/if}
