<script lang="ts">
  /* Which sound and subtitles to keep. Made for files with dozens of them. */
  import { app } from '../lib/app.svelte.ts';
  import { type Track, actions, countLanguages, languages, trackKey } from '../lib/container.ts';
  import { baseName } from '../lib/format.ts';
  import type { MenuItem } from '../lib/menu.ts';
  import type { Project } from '../lib/project.svelte.ts';
  import Icon from './Icon.svelte';

  let { project }: { project: Project } = $props();

  const RATES = [64, 96, 128, 160, 192, 256, 320, 448];
  /** More tracks than this do not fit without scrolling. */
  const MANY = 5;

  const rows = $derived(
    project.file.tracks.map((info, place) => ({
      info,
      track: project.tracks[place],
      isUsable: actions(info).length > 0,
    })),
  );
  const groups = $derived(
    (['audio', 'subtitle'] as const)
      .map((kind) => ({
        kind,
        name: kind === 'audio' ? 'Audio' : 'Subtitles',
        rows: rows.filter(({ info }) => info.kind === kind),
      }))
      // Subtitles can be added.
      .filter(({ kind, rows }) => kind === 'subtitle' || rows.length),
  );
  const hasMany = $derived(groups.some(({ rows }) => rows.length > MANY));
  let isTall = $state(false);

  type Row = (typeof rows)[number];
  /** Where a click with Shift starts from. */
  let lastClicked: Row | null = null;

  const keptOf = (list: Row[]) => list.filter(({ track }) => track.isKept).map(({ track }) => track);

  function keep(list: Row[], isKept: boolean) {
    for (const { track, isUsable } of list) track.isKept = isKept && isUsable;
  }

  function click(event: MouseEvent & { currentTarget: HTMLInputElement }, list: Row[], row: Row) {
    const { checked } = event.currentTarget;
    const from = lastClicked ? list.findIndex(({ track }) => track === lastClicked?.track) : -1;
    const to = list.indexOf(row);
    const [first, last] = event.shiftKey && from >= 0 ? [from, to].sort((a, b) => a - b) : [to, to];
    keep(list.slice(first, last + 1), checked);
    lastClicked = row;
  }

  /** The languages that are kept, or how many if they are too many to read. */
  function summary(kept: Track[]): string {
    const codes = countLanguages(kept).map(({ code }) => code);
    return codes.length > 4 ? `${codes.length} languages` : codes.join(', ');
  }

  const languageItems = (kind: 'audio' | 'subtitle', list: Row[]) => (): MenuItem[] => {
    const usable = list.filter(({ isUsable }) => isUsable);
    const items = countLanguages(usable.map(({ track }) => track)).map(({ code, all, kept }): MenuItem => ({
      text: languages(code).find(([known]) => known === code)?.[1] ?? code,
      note: all > 1 ? `${kept}/${all}` : '',
      isTicked: kept === all,
      staysOpen: true,
      run: () => keep(usable.filter(({ track }) => track.language === code), kept < all),
    }));
    const isRemembered = app.remembersLanguages(kind);
    const remember: MenuItem = {
      text: 'Use for new files',
      hasLine: true,
      isTicked: isRemembered,
      isDisabled: !app.templates.some(({ id }) => id === app.template),
      staysOpen: true,
      run: () => app.rememberLanguages(kind, !isRemembered),
    };
    return [...items, remember];
  };
</script>

<section class={{ tall: isTall && hasMany }}>
  {#each groups as { kind, name, rows }, place (name)}
    {const kept = $derived(keptOf(rows))}
    {const usable = $derived(rows.filter(({ isUsable }) => isUsable).length)}
    <div class="group">
      <header>
        <label title={kept.length ? 'Keep none' : 'Keep all'}>
          <input
            type="checkbox"
            disabled={!usable}
            checked={kept.length > 0 && kept.length === usable}
            indeterminate={kept.length > 0 && kept.length < usable}
            onclick={(event) => {
              // One click on a mixed list clears it, which is the way to pick a few.
              const isKept = kept.length === 0;
              keep(rows, isKept);
              event.currentTarget.checked = isKept;
            }}
          />
          <b>{name}</b>
        </label>
        <span class="mono muted">{kept.length} of {rows.length}</span>
        <span class="mono muted cut grow">{rows.length > 1 ? summary(kept) : ''}</span>
        {#if rows.length > 1}
          <button class="link" onclick={(event) => app.showMenu(event, languageItems(kind, rows))}>
            Languages
          </button>
        {/if}
        {#if kind === 'subtitle'}
          <button class="link" onclick={() => app.browseSubtitles(project)}>Add file</button>
        {/if}
        {#if hasMany && place === groups.length - 1}
          <button
            class="quiet icon"
            title={isTall ? 'Smaller list' : 'Larger list'}
            onclick={() => (isTall = !isTall)}
          >
            <Icon name={isTall ? 'down' : 'up'} />
          </button>
        {/if}
      </header>
      <div class="list">
        {#each rows as row (trackKey(row.info))}
          {const { info, track, isUsable } = $derived(row)}
          <div class={['track', { off: !track.isKept }]}>
            <label title={[track.name, info.codec, info.file].filter(Boolean).join(' · ')}>
              <input
                type="checkbox"
                disabled={!isUsable}
                checked={track.isKept}
                onclick={(event) => click(event, rows, row)}
              />
              <span class="mono language">{track.language}</span>
              <span class="cut">{track.name || (info.file ? baseName(info.file) : '')} <span class="mono muted">{info.codec}</span></span>
            </label>
            {#if track.isKept && actions(info).length > 1}
              <select class="action" aria-label="What to do with this track" bind:value={track.action}>
                {#each actions(info) as action (action)}<option>{action}</option>{/each}
              </select>
              {#if track.action === 'Opus'}
                <select class="mono rate" aria-label="Opus bitrate" bind:value={track.kbps}>
                  {#each RATES as rate (rate)}<option value={rate}>{rate}k</option>{/each}
                </select>
              {/if}
            {/if}
            {#if info.file}
              <button class="quiet icon" title="Remove" onclick={() => project.removeTrack(info)}>
                <Icon name="close" />
              </button>
            {/if}
          </div>
        {/each}
      </div>
    </div>
  {/each}
</section>

<style>
  section {
    display: flex;
    flex: none;
    border-top: 1px solid var(--line);
    background: var(--panel);
    --height: 150px;
  }

  .tall {
    --height: 44vh;
  }

  .group {
    min-width: 0;
    flex: 1;
    padding: 4px 4px 6px 12px;
  }

  .group + .group {
    border-left: 1px solid var(--line);
  }

  /* Too narrow for two lists next to each other. */
  @media (max-width: 1180px) {
    section {
      flex-direction: column;
      --height: 90px;
    }

    .tall {
      --height: 20vh;
    }

    .group + .group {
      border-top: 1px solid var(--line);
      border-left: 0;
    }
  }

  header {
    display: flex;
    min-height: 32px;
    align-items: center;
    padding-right: 8px;
    gap: 10px;
  }

  label {
    display: flex;
    min-width: 0;
    align-items: center;
    cursor: pointer;
    gap: 9px;
  }

  .list {
    overflow: auto;
    max-height: var(--height);
    scrollbar-gutter: stable;
  }

  .track {
    display: flex;
    min-height: 30px;
    align-items: center;
    gap: 6px;
  }

  .track label {
    min-height: 26px;
    flex: 1;
  }

  .track label:hover {
    color: #fff;
  }

  .language {
    width: 26px;
    flex: none;
    color: var(--soft);
  }

  .off .language,
  .off .cut {
    opacity: 0.5;
  }

  .cut .mono {
    margin-left: 6px;
  }

  .action {
    width: 76px;
    height: 26px;
    flex: none;
  }

  .rate {
    width: 68px;
    height: 26px;
    flex: none;
  }

  input:disabled {
    cursor: default;
    opacity: 0.4;
  }
</style>
