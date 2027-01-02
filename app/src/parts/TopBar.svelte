<script lang="ts">
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import { app } from '../lib/app.svelte.ts';
  import { clock, frameRate } from '../lib/format.ts';
  import { type MenuItem, grouped } from '../lib/menu.ts';
  import Icon from './Icon.svelte';

  const project = $derived(app.current);
  /** What the open file uses, or what the next one is going to use. */
  const template = $derived(project ? app.ownTemplate : app.templates.find(({ id }) => id === app.template));
  const isChanged = $derived(project?.isChanged ?? false);

  const openItems = (): MenuItem[] => [
    { text: 'Files', run: () => void app.browse() },
    { text: 'Folder', run: () => void app.browseFolder() },
  ];
  const left = $derived(app.waiting.filter((job) => job.isOn).length + (app.activeJob ? 1 : 0));

  const templateItems = (): MenuItem[] => [
    ...grouped(
      app.templates.map((other) => ({
        path: other.group ? [other.group] : [],
        item: {
          text: other.name,
          isTicked: other.id === template?.id,
          run: () => app.pickTemplate(other),
        },
      })),
    ),
    {
      text: template ? `Save in ${template.name}` : 'Save',
      hasLine: true,
      isDisabled: !template || !isChanged,
      run: () => app.saveTemplate(),
    },
    {
      text: 'Save as new',
      isDisabled: !project,
      run: () => app.keep('templates'),
    },
    { text: 'Edit templates', run: () => (app.dialog = { name: 'templates', id: template?.id ?? null }) },
  ];

  const toolItems = (): MenuItem[] => [
    { text: 'Templates', run: () => (app.dialog = { name: 'templates', id: null }) },
    { text: 'Programs', run: () => (app.dialog = { name: 'programs' }) },
    { text: 'Updates', run: () => (app.dialog = { name: 'updates' }) },
    { text: 'Thumbnail sheet', note: 'Later', isDisabled: true, hasLine: true },
    { text: 'Media info', note: 'Later', isDisabled: true },
    { text: 'Save frame', note: 'Later', isDisabled: true },
  ];

  const info = $derived.by(() => {
    if (!project) return '';
    const { width, height, fps, isConstant, codec, duration, isHdr } = project.file.video;
    const rate = `${frameRate(fps)} fps${isConstant ? '' : ' (varies)'}`;
    const interlaced = project.fields?.isInterlaced ? ['Interlaced'] : [];
    return [`${width}×${height}`, rate, ...interlaced, codec, ...(isHdr ? ['HDR'] : []), clock(Math.round(duration))].join(' · ');
  });
</script>

<header data-tauri-drag-region>
  <svg width="22" height="22" viewBox="0 0 24 24" aria-hidden="true">
    <rect x="1" y="1" width="22" height="22" rx="6" fill="#323236" />
    <path
      d="M5 8h10.5c0 2.6 1.6 3.6 3.5 3.8-1.2 1.7-3.4 2-5 2.2l1.4 3.5H8.2L9.6 14C6.8 13.4 5.4 11 5 8z"
      fill="#d4d4d8"
    />
  </svg>
  <div class="segments">
    <button aria-pressed={app.page === 'edit'} onclick={() => (app.page = 'edit')}>Edit</button>
    <button
      aria-pressed={app.page === 'jobs'}
      onclick={() => {
        app.shownJob = null;
        app.isPlaying = false;
        app.page = 'jobs';
      }}
    >
      Jobs <span class="mono">{left || ''}</span>
    </button>
  </div>
  <button class="quiet" onclick={(event) => app.showMenu(event, openItems)}>Open</button>
  {#if app.page === 'edit'}
    <button class="quiet" onclick={(event) => app.showMenu(event, templateItems)}>
      Template: {project ? app.templateName(project) || 'None' : (template?.name ?? 'None')}
    </button>
    {#if project}
      <span class="separator"></span>
      <b class="cut" data-tauri-drag-region>{project.file.name}</b>
      <span class="mono muted cut info" data-tauri-drag-region>{info}</span>
    {/if}
  {/if}
  <span class="grow" data-tauri-drag-region></span>
  <button class="quiet" onclick={(event) => app.showMenu(event, toolItems)}>Tools</button>
  <div class="window">
    <button class="quiet icon" title="Minimize" onclick={() => getCurrentWindow().minimize()}>
      <Icon name="minimize" />
    </button>
    <button class="quiet icon" title="Maximize" onclick={() => getCurrentWindow().toggleMaximize()}>
      <Icon name="maximize" />
    </button>
    <button class="quiet icon" title="Close" onclick={() => getCurrentWindow().close()}>
      <Icon name="close" />
    </button>
  </div>
</header>

<style>
  header {
    display: flex;
    align-items: center;
    padding: 0 8px 0 12px;
    border-bottom: 1px solid var(--line);
    background: var(--panel);
    gap: 6px;
    grid-column: 1 / -1;
  }

  header > svg,
  header > button {
    flex: none;
  }

  header > svg {
    margin-right: 6px;
    pointer-events: none;
  }

  .segments {
    margin-right: 8px;
  }

  .segments .mono {
    font-size: 11px;
  }

  .separator {
    width: 1px;
    height: 20px;
    flex: none;
    margin: 0 8px;
    background: var(--edge);
  }

  .info {
    flex-shrink: 2;
    margin-left: 6px;
  }

  .window {
    display: flex;
    flex: none;
    margin-left: 6px;
  }
</style>
