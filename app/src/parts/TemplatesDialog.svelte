<script lang="ts">
  /* Everything that a template does, to look at and to change. */
  import { open } from '@tauri-apps/plugin-dialog';
  import type { EncoderId } from '../lib/api.ts';
  import { app } from '../lib/app.svelte.ts';
  import type { Action, Languages } from '../lib/container.ts';
  import {
    ENCODER_NAMES,
    allOptions,
    findOption,
    isChanged,
    isVisible,
    mainOptions,
    passes,
    wantedSize,
    withSize,
  } from '../lib/encoders.ts';
  import { kindOf } from '../lib/filters.ts';
  import { type MenuItem, grouped } from '../lib/menu.ts';
  import { ENDING, type Template } from '../lib/presets.ts';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';
  import LanguageRule from './LanguageRule.svelte';
  import OptionsDialog from './OptionsDialog.svelte';
  import OptionField from './OptionField.svelte';
  import TemplateList from './TemplateList.svelte';

  let { id }: { id: number | null } = $props();

  // svelte-ignore state_referenced_locally
  let chosen = $state(id ?? app.template);
  const template = $derived(app.templates.find((other) => other.id === chosen) ?? app.templates[0]);
  const place = $derived(app.templates.indexOf(template));

  /** What the fields for encoder settings need. */
  const settings = {
    get encoder() {
      return template.encoder;
    },
    get values() {
      return template.values;
    },
    set values(values) {
      template.values = values;
    },
    get used() {
      return template.values;
    },
    get passes() {
      // No file, no bitrate.
      const hide = (word: string, place: number, all: string[]) => (size !== null && all[place - 1] === '--bitrate' ? '…' : word);
      return passes(template.encoder, template.values).map((options) => options.map(hide));
    },
    get automatic() {
      return this.passes.map(() => []);
    },
    colors: [],
    hdrRows: [],
    hdr: { dolbyVision: true, hdr10Plus: true },
  };
  let showsOptions = $state(false);
  const changes = $derived(
    allOptions(template.encoder).filter((option) => isChanged(template.encoder, template.values, option)).length,
  );

  const options = $derived(
    mainOptions(template.encoder).filter((option) => isVisible(template.encoder, template.values, option)),
  );
  const size = $derived(wantedSize(template.encoder, template.values));
  const bitrate = $derived(findOption(template.encoder, 'bitrate'));

  const profileItems = (): MenuItem[] =>
    grouped(
      app.profiles.map((profile) => ({
        path: profile.group ? [profile.group] : [],
        item: {
          text: profile.name,
          run: () => Object.assign(template, { encoder: profile.encoder, values: { ...profile.values } }),
        },
      })),
    );
  const filterItems = (): MenuItem[] =>
    grouped(
      app.filterPresets.map((preset) => ({
        path: preset.group ? [preset.group] : [],
        item: { text: preset.name, run: () => (template.filters = $state.snapshot(preset.filters)) },
      })),
    );

  function setLanguages(kind: keyof Languages, codes: string[] | undefined) {
    const { [kind]: _, ...others } = template.languages ?? {};
    template.languages = codes ? { ...others, [kind]: codes } : others;
  }

  const SOUNDS: [Action | '', string][] = [
    ['', 'Copy, FLAC and PCM to Opus'],
    ['Copy', 'Copy all'],
    ['Opus', 'All to Opus'],
    ['FLAC', 'All to FLAC'],
  ];

  async function browse() {
    const folder = await open({ directory: true });
    if (folder) template.folder = folder;
  }

  function add(copied?: Template) {
    const base = copied ? $state.snapshot(copied) : undefined;
    const plain = { group: '', encoder: 'av1' as EncoderId, values: {}, filters: [], isMp4: false };
    const made = { ...(base ?? plain), id: Date.now(), name: base ? `${base.name} copy` : 'New template' } as Template;
    app.templates.splice(copied ? place + 1 : app.templates.length, 0, made);
    chosen = made.id;
  }

  function move(by: number) {
    const other = app.templates[place + by];
    app.templates[place + by] = template;
    app.templates[place] = other;
  }

  function remove() {
    const next = app.templates[place + 1] ?? app.templates[place - 1];
    app.templates.splice(place, 1);
    chosen = next.id;
  }

  function close() {
    const { batch } = app;
    if (!batch) return void (app.dialog = null);
    // The window about the new files was open before, and uses what has changed.
    const used = app.templates.find((other) => other.id === (batch.template?.id ?? chosen));
    if (used && batch.template) batch.choose(used);
    app.dialog = { name: 'batch' };
  }
</script>

<Dialog title="Templates" width="1060px" height="700px" hasDone={false}>
  {#snippet head()}
    <span class="grow"></span>
    <button class="main" onclick={close}>Done</button>
  {/snippet}
  <div class="body">
    <aside>
      <TemplateList {chosen} onchoose={(other) => other && (chosen = other.id)} />
      <div class="tools">
        <button onclick={() => add()}>New</button>
        <button onclick={() => add(template)}>Copy</button>
        <span class="grow"></span>
        <button class="quiet icon" title="Move up" disabled={!place} onclick={() => move(-1)}><Icon name="up" /></button>
        <button class="quiet icon" title="Move down" disabled={place === app.templates.length - 1} onclick={() => move(1)}>
          <Icon name="down" />
        </button>
        <button class="quiet icon" title="Remove" disabled={app.templates.length < 2} onclick={remove}><Icon name="trash" /></button>
      </div>
    </aside>
    <div class="settings">
      <div class="names">
        <label><span class="muted">Name</span><input type="text" bind:value={template.name} /></label>
        <label><span class="muted">Submenu</span><input type="text" bind:value={template.group} /></label>
      </div>
      <div class="column">
        <section class="card">
          <header>
            <b class="grow">Video</b>
            <button class="link" onclick={(event) => app.showMenu(event, profileItems)}>Use a profile</button>
          </header>
          <div class="row">
            <span>Encoder</span>
            <select
              aria-label="Encoder"
              value={template.encoder}
              onchange={(event) => Object.assign(template, { encoder: event.currentTarget.value, values: {} })}
            >
              {#each Object.entries(ENCODER_NAMES) as [value, name] (value)}<option {value}>{name}</option>{/each}
            </select>
          </div>
          {#each options as option (option.key)}
            {#if option.key === 'bitrate'}
              <div class="row">
                <span>Each file gets</span>
                <div class="segments" role="group" aria-label="Each file gets">
                  <button
                    aria-pressed={size !== null}
                    onclick={() => (template.values = withSize(template.values, size ?? 300))}
                  >
                    The same size
                  </button>
                  <button
                    aria-pressed={size === null}
                    onclick={() => {
                      const { size: _, ...others } = template.values;
                      template.values = others;
                    }}
                  >
                    The same bitrate
                  </button>
                </div>
              </div>
              {#if size !== null}
                <label class="row">
                  <span>Size</span>
                  <span class="unit">
                    <input
                      class="mono"
                      type="number"
                      min="1"
                      value={size}
                      onchange={({ currentTarget: input }) => {
                        if (input.valueAsNumber > 0) template.values = withSize(template.values, input.valueAsNumber);
                        input.value = String(size);
                      }}
                    />
                    <span class="muted">MB, the whole file</span>
                  </span>
                </label>
              {:else}
                <div class="row">
                  <span>Bitrate</span>
                  <span class="unit"><OptionField project={settings} option={bitrate} /><span class="muted">kb/s</span></span>
                </div>
              {/if}
            {:else}
              <div class="row">
                <span class="cut" title={option.option}>{option.label}</span>
                <OptionField project={settings} {option} hasSlider />
              </div>
            {/if}
          {/each}
          <footer>
            <button class="link" onclick={() => (showsOptions = true)}>Options</button>
            <span class="muted">{changes} {changes === 1 ? 'setting' : 'settings'} changed</span>
          </footer>
        </section>
        <section class="card">
          <header>
            <b class="grow">Filters</b>
            <button class="link" onclick={(event) => app.showMenu(event, filterItems)}>Use a preset</button>
          </header>
          {#each template.filters as filter, number (number)}
            <label class="check">
              <input type="checkbox" bind:checked={filter.isOn} />
              <span class={['grow', { muted: !filter.isOn }]}>{kindOf(filter).name}</span>
              <span class="muted">{kindOf(filter).category}</span>
            </label>
          {:else}<p class="muted">None</p>{/each}
          <label class="check line">
            <input type="checkbox" bind:checked={() => template.cropsBars ?? false, (is) => (template.cropsBars = is)} />
            Crop black bars, if a video has them
          </label>
          <label class="check">
            <input type="checkbox" bind:checked={() => template.deinterlaces ?? false, (is) => (template.deinterlaces = is)} />
            Deinterlace, if a video needs it
          </label>
        </section>
      </div>
      <div class="column">
        <section class="card">
          <header><b>Sound</b></header>
          {#key template.id}
            <LanguageRule label="Keep" codes={template.languages?.audio} onchange={(codes) => setLanguages('audio', codes)} />
          {/key}
          {#if template.languages?.audio?.length}
            <div class="row">
              <span>If it has none</span>
              <select
                aria-label="If a video has no sound in these languages"
                bind:value={() => template.withoutSound ?? 'all', (value) => (template.withoutSound = value)}
              >
                <option value="all">Keep all sound</option>
                <option value="first">Keep the first track</option>
                <option value="none">Keep no sound</option>
              </select>
            </div>
          {/if}
          {#if template.languages?.audio?.length !== 0}
            <div class="row">
              <span>Format</span>
              <span class="unit">
                <select
                  aria-label="Format"
                  value={template.sound?.action ?? ''}
                  onchange={(event) => {
                    const action = event.currentTarget.value as Action | '';
                    template.sound = action ? { action, kbps: template.sound?.kbps ?? 128 } : undefined;
                  }}
                >
                  {#each SOUNDS as [value, name] (value)}<option {value}>{name}</option>{/each}
                </select>
                {#if template.sound?.action === 'Opus'}
                  <select class="mono rate" aria-label="Opus bitrate" bind:value={template.sound.kbps}>
                    {#each [64, 96, 128, 160, 192, 256, 320, 448] as rate (rate)}<option value={rate}>{rate}k</option>{/each}
                  </select>
                {/if}
              </span>
            </div>
          {/if}
        </section>
        <section class="card">
          <header><b>Subtitles</b></header>
          {#key template.id}
            <LanguageRule label="Keep" codes={template.languages?.subtitle} onchange={(codes) => setLanguages('subtitle', codes)} />
          {/key}
        </section>
        <section class="card">
          <header>
            <b class="grow">File</b>
            <div class="segments">
              <button aria-pressed={!template.isMp4} onclick={() => (template.isMp4 = false)}>MKV</button>
              <button aria-pressed={template.isMp4} onclick={() => (template.isMp4 = true)}>MP4</button>
            </div>
          </header>
          <div class="row">
            <span>Save in</span>
            <span class="unit">
              <select
                aria-label="Save in"
                value={template.folder ? 'folder' : ''}
                onchange={(event) => {
                  const isOwn = event.currentTarget.value === 'folder';
                  event.currentTarget.value = template.folder ? 'folder' : '';
                  if (isOwn) void browse();
                  else template.folder = '';
                }}
              >
                <option value="">Next to each video</option>
                <option value="folder">{template.folder || 'Always the same folder'}</option>
              </select>
              {#if template.folder}<button onclick={browse}>Browse</button>{/if}
            </span>
          </div>
          <label class="row">
            <span>Add to name</span>
            <input class="mono" type="text" bind:value={() => template.ending ?? ENDING, (text) => (template.ending = text)} />
          </label>
          <label class="row">
            <span>Metadata</span>
            <span class="unit">
              <input type="checkbox" bind:checked={() => template.keepsOrigin ?? false, (is) => (template.keepsOrigin = is)} />
              Keep from source
            </span>
          </label>
        </section>
      </div>
    </div>
  </div>
</Dialog>
{#if showsOptions}
  <OptionsDialog project={settings} startsWithChanged={false} onclose={() => (showsOptions = false)} />
{/if}

<style>
  .body {
    display: grid;
    min-height: 0;
    flex: 1;
    grid-template-columns: 262px minmax(0, 1fr);
  }

  aside {
    display: flex;
    min-height: 0;
    flex-direction: column;
    border-right: 1px solid var(--line);
  }

  .tools {
    display: flex;
    padding: 9px 10px;
    border-top: 1px solid var(--line);
    gap: 6px;
  }

  .tools .icon + .icon {
    margin-left: -6px;
  }

  .settings {
    display: grid;
    overflow: auto;
    align-content: start;
    padding: 12px 14px 14px;
    gap: 12px;
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }

  @media (max-width: 960px) {
    .settings {
      grid-template-columns: minmax(0, 1fr);
    }
  }

  .names {
    display: grid;
    gap: 12px;
    grid-column: 1 / -1;
    grid-template-columns: inherit;
  }

  .names label {
    display: grid;
    align-items: center;
    gap: 10px;
    grid-template-columns: auto minmax(0, 1fr);
  }

  .column {
    display: grid;
    align-content: start;
    gap: 12px;
  }

  header {
    display: flex;
    min-height: 26px;
    align-items: center;
    margin-bottom: 3px;
  }

  footer {
    display: flex;
    justify-content: space-between;
    margin-top: 5px;
    font-size: 12px;
  }

  .row > span:first-child {
    color: var(--soft);
  }

  .unit {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .unit input[type='number'] {
    width: 96px;
  }

  .rate {
    width: 74px;
    flex: none;
  }

  .check {
    display: flex;
    min-height: 28px;
    align-items: center;
    gap: 9px;
  }

  .line {
    padding-top: 7px;
    border-top: 1px solid var(--line);
    margin-top: 5px;
  }

  p {
    margin: 4px 0;
  }
</style>
