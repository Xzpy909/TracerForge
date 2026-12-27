<script lang="ts">
  import {
    ENCODERS,
    ENCODER_NAMES,
    type Option,
    allOptions,
    defaultOf,
    isChanged,
    isVisible,
    passes,
    withValue,
  } from '../lib/encoders.ts';
  import type { Project } from '../lib/project.svelte.ts';
  import Dialog from './Dialog.svelte';
  import OptionField from './OptionField.svelte';

  let { project, startsWithChanged }: { project: Project; startsWithChanged: boolean } = $props();

  let search = $state('');
  // svelte-ignore state_referenced_locally
  let onlyChanged = $state(startsWithChanged);
  let place = $state(0);
  let hasCopied = $state(false);

  const encoder = $derived(project.encoder);
  const { categories } = $derived(ENCODERS[encoder]);
  const total = $derived(allOptions(encoder).length);
  const wanted = $derived(search.trim().toLowerCase());
  const isSearching = $derived(wanted !== '' || onlyChanged);

  const isHit = (option: Option) =>
    isVisible(encoder, project.values, option) &&
    `${option.label} ${option.option}`.toLowerCase().includes(wanted) &&
    (!onlyChanged || isChanged(encoder, project.values, option));

  const groups = $derived(
    (isSearching ? categories : [categories[place] ?? categories[0]])
      .map(({ name, options }) => ({ name, options: options.filter(isHit) }))
      .filter(({ options }) => options.length),
  );

  const command = $derived.by(() => {
    const program = encoder === 'av1' ? 'av1enc' : encoder;
    const quote = (word: string) => (/[\s(]/.test(word) ? `"${word}"` : word);
    return passes(encoder, project.values)
      .map((options) => [program, ...options].map(quote).join(' '))
      .join('\n');
  });

  const count = (options: Option[]) =>
    options.filter((option) => isChanged(encoder, project.values, option)).length;

  function defaultText(option: Option): string {
    const value = defaultOf(encoder, project.values, option);
    if (option.type === 'switch') return value ? 'on' : 'off';
    return option.choices?.[Number(value)] ?? String(value);
  }

  function reset(option: Option) {
    const value = defaultOf(encoder, project.values, option);
    project.values = withValue(encoder, project.values, option, value);
  }

  async function copy() {
    await navigator.clipboard.writeText(command);
    hasCopied = true;
    setTimeout(() => (hasCopied = false), 1500);
  }
</script>

<Dialog title="Encoder options" note={ENCODER_NAMES[encoder]} width="1040px" height="780px">
  {#snippet head()}
    <!-- svelte-ignore a11y_autofocus -->
    <input
      class="grow"
      type="text"
      autofocus
      aria-label="Search settings"
      placeholder="Search {total} settings, for example aq or --psy-rd"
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
          {const isNew = $derived(isChanged(encoder, project.values, option))}
          <div class="row">
            <span>
              <span class={{ changed: isNew }}>{option.label}</span>
              <span class="mono name">{option.option || option.off || ''}</span>
            </span>
            <OptionField {project} {option} />
            {#if isNew}
              <button class="link" title="Back to {defaultText(option)}" onclick={() => reset(option)}>
                Reset
              </button>
            {/if}
          </div>
        {/each}
      {:else}
        <p class="muted">No setting matches.</p>
      {/each}
    </div>
  </div>
  <footer>
    <div>
      <span class="muted grow">Command line</span>
      <button class="link" onclick={copy}>{hasCopied ? 'Copied' : 'Copy'}</button>
    </div>
    <pre class="mono selectable">{command}</pre>
  </footer>
</Dialog>

<style>
  label {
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

  pre {
    overflow: auto;
    max-height: 110px;
    margin: 0;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
</style>
