<script lang="ts">
  import { app } from '../lib/app.svelte.ts';
  import {
    CATEGORIES,
    KINDS,
    type Filter,
    type FilterKind,
    type Setting,
    cropped,
    isField,
    kindOf,
    settingValue,
    settingsOf,
    sizeAfter,
  } from '../lib/filters.ts';
  import { frameRate } from '../lib/format.ts';
  import { type MenuItem, grouped } from '../lib/menu.ts';
  import { type FilterPreset, hasSameFilters } from '../lib/presets.ts';
  import { type Project, toChoices } from '../lib/project.svelte.ts';
  import Icon from './Icon.svelte';
  import NumberField from './NumberField.svelte';

  let { project }: { project: Project } = $props();

  const isSame = (preset: FilterPreset) =>
    hasSameFilters(preset.filters, toChoices(project.filters));
  const preset = $derived(app.filterPresets.find(isSame));

  /** The size after each filter. */
  const sizes = $derived.by(() => {
    let size = cropped(project.file.video, project.crop);
    return project.filters.map((filter) => (size = sizeAfter(filter, size)));
  });
  const cropSize = $derived(cropped(project.file.video, project.crop));

  /** Says what "Auto" has found. */
  function choiceName(setting: Setting, name: string): string {
    const isTopFirst = project.fields?.isTopFirst ?? null;
    if (setting.key !== 'order' || name !== 'Auto' || isTopFirst === null) return name;
    return isTopFirst ? 'Auto, top first' : 'Auto, bottom first';
  }

  function note(filter: Filter): string {
    const kind = kindOf(filter);
    if (!filter.isOn) return '';
    if (isField(filter)) return `${frameRate(project.outputFps)} fps`;
    if (kind.category === 'Resize') {
      const { width, height } = sizes[project.filters.indexOf(filter)];
      return `${width}×${height}`;
    }
    const setting = kind.settings.find(({ key }) => key === kind.main);
    if (!setting) return '';
    const value = settingValue(filter, setting);
    return setting.choices?.[value][0] ?? String(value);
  }

  const kindItems = (kinds: FilterKind[], current: string, pick: (name: string) => void) =>
    grouped(
      kinds.map((kind) => ({
        path: kind.path ?? [],
        item: { text: kind.name, isTicked: kind.name === current, run: () => pick(kind.name) },
      })),
    );
  const kindsOf = (category: string) => KINDS.filter((kind) => kind.category === category);

  const addItems = (): MenuItem[] => [
    { text: 'Crop', run: crop },
    ...CATEGORIES.map((category) => ({
      text: category,
      items: kindItems(kindsOf(category), '', (name) => (app.editing = project.add(name))),
    })),
  ];

  const presetItems = (): MenuItem[] => [
    ...grouped(
      app.filterPresets.map((preset) => ({
        path: preset.group ? [preset.group] : [],
        item: { text: preset.name, isTicked: isSame(preset), run: () => app.pickFilters(preset) },
      })),
    ),
    { text: 'Save current', hasLine: true, run: () => app.keep('filterPresets') },
    {
      text: 'Edit presets',
      run: () => (app.dialog = { name: 'entries', list: 'filterPresets' }),
    },
  ];

  function filterItems(filter: Filter): MenuItem[] {
    const { filters } = project;
    const place = filters.findIndex(({ id }) => id === filter.id);
    // What puts the fields in order stays in front of everything else.
    const isFirst = place === 0 || isField(filters[place - 1]);
    const swap = (other: number) => {
      [filters[place], filters[other]] = [filters[other], filters[place]];
    };
    const change = (name: string) => {
      const known = kindOf({ name }).settings.map(({ key }) => key);
      const fits = Object.entries(filter.values).filter(([key]) => known.includes(key));
      // The width stays when only the kind of resizing changes.
      const values = kindOf(filter).category === 'Resize' ? Object.fromEntries(fits) : {};
      filters[place] = { ...filter, name, isOn: true, values };
    };
    return [
      ...kindItems(kindsOf(kindOf(filter).category), filter.name, change),
      { text: 'Move up', hasLine: true, isDisabled: isFirst, run: () => swap(place - 1) },
      {
        text: 'Move down',
        isDisabled: place === filters.length - 1 || isField(filter),
        run: () => swap(place + 1),
      },
      { text: 'Remove', run: () => filters.splice(place, 1) },
    ];
  }

  function crop() {
    app.isCropping = true;
    app.isFit = true;
  }

  function edit(filter: Filter) {
    app.editing = app.editing === filter.id && filter.isOn ? null : filter.id;
    filter.isOn = true;
  }

  function set(filter: Filter, key: string, initial: number, value: number) {
    const { [key]: _, ...others } = filter.values;
    filter.values = value === initial ? others : { ...others, [key]: value };
  }
</script>

{#snippet row(filter: Filter)}
  {const kind = $derived(kindOf(filter))}
  {const isOpen = $derived(app.editing === filter.id && filter.isOn)}
  <div class={['filter', { off: !filter.isOn }]}>
    <input type="checkbox" aria-label={filter.name} bind:checked={filter.isOn} />
    <span class="category">{kind.category}</span>
    <button
      class="quiet name cut"
      onclick={(event) => app.showMenu(event, () => filterItems(filter))}
    >
      {kind.path?.[0] === 'Tonemap' ? 'Tonemap, placebo' : filter.name}
    </button>
    <span class="mono muted">{note(filter)}</span>
    <button class="link edit" aria-expanded={isOpen} onclick={() => edit(filter)}>
      {isOpen ? 'Close' : 'Edit'}
    </button>
  </div>
  {#if isOpen}
    <div class="settings">
      {#each settingsOf(filter) as setting (setting.key)}
        {const value = $derived(settingValue(filter, setting))}
        <div class="row">
          <span class={['cut', { changed: setting.key in filter.values }]} title={setting.argument}>
            {setting.label}
          </span>
          {#if setting.choices}
            <select
              aria-label={setting.label}
              {value}
              onchange={(event) =>
                set(filter, setting.key, setting.initial, Number(event.currentTarget.value))}
            >
              {#each setting.choices as [name], number (name)}
                <option value={number}>{choiceName(setting, name)}</option>
              {/each}
            </select>
          {:else}
            <NumberField
              label={setting.label}
              {value}
              range={setting.range}
              onchange={(value) => set(filter, setting.key, setting.initial, value)}
            />
          {/if}
        </div>
      {/each}
      {#if Object.keys(filter.values).length}
        <button class="link reset" onclick={() => (filter.values = {})}>Reset</button>
      {/if}
    </div>
  {/if}
{/snippet}

<section class="card">
  <header>
    <b>Filters</b>
    <button class="quiet preset" title="Filter presets" onclick={(event) => app.showMenu(event, presetItems)}>
      <Icon name="star" size={15} isFilled={!!preset} />
      <span class="cut">{preset?.name ?? ''}</span>
    </button>
    <span class="grow"></span>
    <button class="link" onclick={(event) => app.showMenu(event, addItems)}>Add</button>
    <button class="link" onclick={() => (app.dialog = { name: 'script' })}>Script</button>
  </header>

  <div class="filter">
    <input type="checkbox" checked disabled aria-label="Source" />
    <span class="category">Source</span>
    <span class="name fixed">Tracer source</span>
  </div>
  {#if project.isCombed}
    <div class="filter hint">
      <span class="grow">Interlaced video</span>
      <button class="link" onclick={() => project.add('QTGMC')}>Add QTGMC</button>
    </div>
  {/if}
  {#each project.filters.filter(isField) as filter (filter.id)}
    {@render row(filter)}
  {/each}
  <div class={['filter', { off: !project.crop.isOn }]}>
    <input type="checkbox" aria-label="Crop" bind:checked={project.crop.isOn} />
    <span class="category">Crop</span>
    <span class="name fixed">Crop</span>
    <span class="mono muted">
      {project.crop.isOn ? `${cropSize.width}×${cropSize.height}` : ''}
    </span>
    <button class="link edit" onclick={crop}>Edit</button>
  </div>

  {#each project.filters.filter((filter) => !isField(filter)) as filter (filter.id)}
    {@render row(filter)}
  {/each}
</section>

<style>
  header {
    display: flex;
    align-items: center;
    margin-bottom: 4px;
    gap: 14px;
  }

  .preset {
    display: flex;
    align-items: center;
    padding: 3px 6px;
    margin-left: -8px;
    color: var(--soft);
    font-size: 12px;
    gap: 6px;
  }

  .filter {
    display: flex;
    min-height: 31px;
    align-items: center;
    gap: 9px;
  }

  .hint {
    padding-left: 28px;
    color: var(--muted);
  }

  .category {
    width: 52px;
    flex: none;
    color: var(--muted);
  }

  .name {
    flex: 1;
    padding: 4px 6px;
    text-align: left;
  }

  .fixed {
    border: 1px solid transparent;
  }

  .off .name {
    color: #a4a4aa;
  }

  .edit {
    width: 30px;
    text-align: right;
  }

  .settings {
    padding: 5px 10px;
    border: 1px solid #38383d;
    border-radius: 8px;
    margin: 2px 0 7px;
    background: var(--panel);
    color: var(--soft);
  }

  .changed {
    color: #fff;
  }

  .reset {
    display: block;
    margin-left: auto;
  }
</style>
