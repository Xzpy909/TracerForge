<script lang="ts">
  import {
    ENCODERS,
    ENCODER_NAMES,
    type Option,
    allOptions,
    defaultOf,
    isChanged,
    isVisible,
    wantedSize,
    withValue,
  } from '../lib/encoders.ts';
  import type { Project } from '../lib/project.svelte.ts';
  import Dialog from './Dialog.svelte';
  import OptionField from './OptionField.svelte';

  let {
    project,
    startsWithChanged,
    category,
    onclose,
  }: {
    project: Pick<Project, 'encoder' | 'values' | 'used' | 'colors' | 'passes' | 'automatic' | 'hdrRows' | 'hdr'>;
    startsWithChanged: boolean;
    category?: string;
    onclose?: () => void;
  } = $props();

  let search = $state('');
  // svelte-ignore state_referenced_locally
  let onlyChanged = $state(startsWithChanged);
  // svelte-ignore state_referenced_locally
  let place = $state(Math.max(0, ENCODERS[project.encoder].categories.findIndex(({ name }) => name === category)));
  let hasCopied = $state(false);

  const encoder = $derived(project.encoder);
  const size = $derived(wantedSize(encoder, project.values));
  const { categories } = $derived(ENCODERS[encoder]);
  const total = $derived(allOptions(encoder).length);
  const wanted = $derived(search.trim().toLowerCase());
  const isSearching = $derived(wanted !== '' || onlyChanged);

  const isHit = (option: Option) =>
    isVisible(encoder, project.used, option) &&
    `${option.label} ${option.option}`.toLowerCase().includes(wanted) &&
    (!onlyChanged || isChanged(encoder, project.used, option));

  const groups = $derived(
    (isSearching ? categories : [categories[place] ?? categories[0]])
      .map(({ name, options }) => ({
        name,
        options: options.filter(isHit),
        metadata: name === 'HDR metadata' ? metadata : [],
      }))
      .filter(({ options, metadata }) => options.length + metadata.length),
  );

  const quote = (word: string) => (/[\s(]/.test(word) ? `"${word}"` : word);
  /** For each pass what is set here, and what comes from the source. */
  const lines = $derived(
    project.passes.map((options, pass) => ({
      own: [encoder === 'av1' ? 'av1enc' : encoder, ...options].map(quote).join(' '),
      automatic: project.automatic[pass].flat().map(quote),
    })),
  );
  const command = $derived(
    lines.map(({ own, automatic }) => [own, ...automatic].join(' ')).join('\n'),
  );

  /** What is taken out of the source for av1enc. */
  const metadata = $derived(
    encoder !== 'av1' || onlyChanged
      ? []
      : project.hdrRows
          .map((row) => ({ ...row, option: row.kind === 'dolbyVision' ? '--dolby-vision' : '--hdr10plus' }))
          .filter(({ label, option }) => `${label} ${option}`.toLowerCase().includes(wanted)),
  );

  const count = (options: Option[]) =>
    options.filter((option) => isChanged(encoder, project.used, option)).length;

  function defaultText(option: Option): string {
    const value = defaultOf(encoder, project.used, option);
    if (option.type === 'switch') return value ? 'on' : 'off';
    return option.choices?.[Number(value)] ?? String(value);
  }

  function reset(option: Option) {
    const value = defaultOf(encoder, project.used, option);
    project.values = withValue(encoder, project.values, option, value);
  }

  async function copy() {
    await navigator.clipboard.writeText(command);
    hasCopied = true;
    setTimeout(() => (hasCopied = false), 1500);
  }
</script>

<Dialog title="Encoder options" note={ENCODER_NAMES[encoder]} width="1040px" height="780px" {onclose}>
  {#snippet head()}
    <!-- svelte-ignore a11y_autofocus -->
    <input
      class="grow"
      type="text"
      autofocus
      aria-label="Search settings"
      placeholder="Search {total} settings, for example {encoder === 'av1' ? 'grain or --transfer' : 'aq or --psy-rd'}"
      bind:value={search}
    />
    <label><input type="checkbox" bind:checked={onlyChanged} />Changed only</label>
  {/snippet}

  <div class="body">
    <nav>
      {#each categories as { name, options }, number (name)}
        <button
          class={['quiet', { open: number === place && !isSearching }]}
         
          onclick={() => {
            place = number;
            search = '';
            onlyChanged = false;
          }}
        >
          <span class="cut grow">{name}</span>
          <span class="mono count">{count(options) || ''}</span>
        </button>
      {/each}
    </nav>
    <div class="options">
      {#each groups as group (group.name)}
        <h2>{group.name}</h2>
        {#each group.options as option (option.key)}
          {const isNew = $derived(isChanged(encoder, project.used, option))}
          <div class="row">
            <span>
              <span class={{ changed: isNew }}>{option.label}</span>
              <span class="mono name">{option.option || option.off || ''}</span>
            </span>
            {#if onclose && option.key === 'bitrate' && size !== null}
              <span class="muted">Different in each file, for {size} MB</span>
            {:else}<OptionField {project} {option} />{/if}
            {#if isNew}
              <button class="link" title="Back to {defaultText(option)}" onclick={() => reset(option)}>
                Reset
              </button>
            {/if}
          </div>
        {/each}
        {#each group.metadata as { kind, label, note, canKeep, option } (kind)}
          <label class="row">
            <span>
              {label}
              <span class="mono name">{option}</span>
            </span>
            <span class="keep">
              <input
                type="checkbox"
                disabled={!canKeep}
                checked={canKeep && project.hdr[kind]}
                onchange={(event) => (project.hdr[kind] = event.currentTarget.checked)}
              />
              <span class="muted cut">{note}</span>
            </span>
          </label>
        {/each}
      {:else}
        <p class="muted">No setting matches.</p>
      {/each}
    </div>
  </div>
  <footer>
    <div>
      <span class="muted grow">
        Command line{project.automatic.some((pairs) => pairs.length) ? ', with what comes from the source in grey' : ''}
      </span>
      <button class="link" onclick={copy}>{hasCopied ? 'Copied' : 'Copy'}</button>
    </div>
    <pre class="mono selectable">{#each lines as { own, automatic }, pass (pass)}{pass ? '\n' : ''}{own}{#each automatic as word, place (place)}{' '}<span class="muted word">{word}</span>{/each}{/each}</pre>
  </footer>
</Dialog>

<style>
  label:not(.row) {
    display: flex;
    align-items: center;
    cursor: pointer;
    gap: 7px;
  }

  .body {
    display: grid;
    min-height: 0;
    flex: 1;
    grid-template-columns: 200px minmax(0, 1fr);
  }

  nav {
    overflow: auto;
    padding: 8px;
    border-right: 1px solid var(--line);
  }

  nav button {
    display: flex;
    width: 100%;
    padding: 4px 9px;
    text-align: left;
  }

  .open {
    background: #38383d;
  }

  .count {
    color: var(--violet);
  }

  .options {
    overflow: auto;
    padding: 6px 16px 16px;
  }

  h2 {
    margin: 0;
    padding: 10px 0 5px;
    font-size: 13px;
    font-weight: 600;
  }

  .row {
    min-height: 36px;
    border-top: 1px solid var(--card);
    color: var(--soft);
    grid-template-columns: minmax(0, 1fr) minmax(0, 300px) 58px;
  }

  .keep {
    display: flex;
    min-width: 0;
    align-items: center;
    gap: 10px;
  }

  .changed {
    color: #fff;
  }

  .name {
    margin-left: 5px;
    color: #96969c;
    font-size: 11px;
  }

  footer {
    flex: none;
    padding: 10px 14px;
    border-top: 1px solid var(--edge);
    background: #2b2b2e;
    font-size: 12px;
  }

  footer div {
    display: flex;
    margin-bottom: 4px;
  }

  .word {
    white-space: nowrap;
  }

  pre {
    overflow: auto;
    max-height: 110px;
    margin: 0;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
</style>
