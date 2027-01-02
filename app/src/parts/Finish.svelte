<script lang="ts">
  /* The target, a hint, and the buttons that start the work. */
  import { save } from '@tauri-apps/plugin-dialog';
  import { exists } from '../lib/api.ts';
  import { app } from '../lib/app.svelte.ts';
  import { fitsMp4 } from '../lib/container.ts';
  import { isEightBit, lacksBitrate, wantedSize, withTenBits } from '../lib/encoders.ts';
  import { MEGABYTE, fileSize } from '../lib/format.ts';
  import type { Project } from '../lib/project.svelte.ts';

  let { project }: { project: Project } = $props();

  interface Tip {
    text: string;
    button?: string;
    act?: () => void;
    /** Whether nothing can start before it is solved. */
    isBlocking?: boolean;
  }

  /** The job that waits for the permission to replace a file. */
  let replacing = $state<{ target: string; isStarted: boolean } | null>(null);
  /** The job that gets the new settings. */
  let replaces: number | null = null;
  let error = $state('');

  const PROGRAMS = { av1: 'av1enc', x264: 'x264', x265: 'x265' } as const;

  /** Another job that makes the same file. */
  const rival = $derived(
    app.waiting.find(({ id, target }) => id !== project.jobId && target === project.targetFile),
  );

  const tip = $derived.by((): Tip => {
    const { encoder, values, bars, container, file, tracks } = project;
    const program = PROGRAMS[encoder];
    if (error) return { text: error, isBlocking: false, button: 'OK', act: () => (error = '') };
    if (app.programs && !app.programs[program]) {
      const act = () => (app.dialog = { name: 'programs' });
      return { text: `${program} was not found.`, button: 'Find', act, isBlocking: true };
    }
    if (lacksBitrate(encoder, project.used)) return { text: 'Set a bitrate.', isBlocking: true };
    const wanted = wantedSize(encoder, values);
    if (wanted !== null && project.rest.bytes >= wanted * MEGABYTE) {
      const text = `Too small: ${fileSize(project.rest.bytes)} without the video.`;
      return { text, isBlocking: true };
    }
    const isLeft = tracks.some((track, place) => track.isKept && !fitsMp4(track, file.tracks[place]));
    if (container.isMp4 && isLeft) {
      const act = () => (container.isMp4 = false);
      return { text: 'Some tracks need MKV.', button: 'Use MKV', act, isBlocking: true };
    }
    if (container.chapters === 'file' && !container.chapterFile) {
      const act = () => (app.dialog = { name: 'container' });
      return { text: 'Choose a chapter file.', button: 'Choose', act, isBlocking: true };
    }
    if (replacing?.target === project.targetFile) {
      const { isStarted } = replacing;
      return { text: 'This file exists.', button: 'Replace', act: () => void add(true, isStarted) };
    }
    if (rival) {
      const act = () => change(rival.id);
      return { text: 'A job already makes this file.', button: 'Replace job', act };
    }
    if (project.isHdr && isEightBit(encoder, values)) {
      const act = () => (project.values = withTenBits(encoder, values));
      return { text: 'HDR needs 10 bits.', button: 'Use 10 bits', act };
    }
    if (bars && !project.crop.isOn && bars.left + bars.top + bars.right + bars.bottom > 0) {
      const act = () => (project.crop = { isOn: true, ...bars });
      return { text: 'There are black bars.', button: 'Crop', act };
    }
    return { text: 'Ready.' };
  });

  async function add(overwrite: boolean, isStarted: boolean) {
    error = '';
    try {
      const target = project.targetFile;
      if (!overwrite && (await exists(target))) {
        replacing = { target, isStarted };
        return;
      }
      replacing = null;
      await app.addJob(overwrite, isStarted, isStarted ? null : replaces);
    } catch (problem) {
      error = String(problem);
    }
  }

  /** Puts the settings in a job, or in a new one. */
  function change(id: number | null) {
    const own = app.waiting.find((job) => job.id === project.jobId);
    if (id === null && own?.target === project.targetFile) {
      error = 'The new job needs another target file.';
      return;
    }
    replaces = id;
    void add(false, false);
  }

  function setTarget(path: string) {
    project.container.isMp4 =
      /\.mp4$/i.test(path) || (project.container.isMp4 && !/\.mkv$/i.test(path));
    project.target = path.replace(/\.(mkv|mp4)$/i, '');
  }

  async function browse() {
    const path = await save({
      defaultPath: project.targetFile,
      filters: [{ name: 'Video', extensions: [project.container.isMp4 ? 'mp4' : 'mkv'] }],
    });
    if (path) setTarget(path);
  }
</script>

<div class="finish">
  <div class="target">
    <input
      class="mono"
      type="text"
      aria-label="Target file"
      value={project.targetFile}
      onchange={(event) => {
        setTarget(event.currentTarget.value);
        event.currentTarget.value = project.targetFile;
      }}
    />
    <button title="Choose the target file" onclick={browse}>Browse</button>
  </div>
  <div class={['tip', { warm: tip.button || tip.isBlocking }]}>
    <span class="grow">{tip.text}</span>
    {#if tip.button}<button onclick={tip.act}>{tip.button}</button>{/if}
  </div>
  <div class="buttons">
    {#if project.jobId !== null}
      <button class="main grow" disabled={tip.isBlocking} onclick={() => change(project.jobId)}>
        Save job
      </button>
      <button disabled={tip.isBlocking} onclick={() => change(null)}>Add as new job</button>
    {:else}
      <button class="main grow" disabled={tip.isBlocking} onclick={() => add(false, true)}>
        Encode
      </button>
      <button disabled={tip.isBlocking} onclick={() => change(null)}>Add job</button>
    {/if}
  </div>
</div>

<style>
  .finish {
    display: grid;
    padding: 11px 14px 13px;
    border-top: 1px solid var(--edge);
    background: #2b2b2e;
    gap: 9px;
  }

  .target,
  .buttons {
    display: flex;
    gap: 8px;
  }

  .tip {
    display: flex;
    min-height: 30px;
    align-items: center;
    color: var(--muted);
    gap: 8px;
  }

  .warm > span {
    color: var(--warm);
  }

  .main {
    height: 42px;
    font-size: 14px;
  }
</style>
