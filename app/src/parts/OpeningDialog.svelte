<script lang="ts">
  /* Shows what happens while files are opened. */
  import { app } from '../lib/app.svelte.ts';
  import { clock, duration, fileSize, frameRate } from '../lib/format.ts';
  import type { Opening, Phase } from '../lib/opening.svelte.ts';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';

  let { opening }: { opening: Opening } = $props();

  const number = (value: number) => value.toLocaleString('en-US');
  const count = (value: number, one: string, more = `${one}s`) =>
    value ? [`${number(value)} ${value === 1 ? one : more}`] : [];

  interface Step {
    phase: Phase;
    title: string;
    /** What is known about it, at the right. */
    result?: string;
    lines?: string[];
    /** Why it takes a while. */
    why?: string;
    done?: number;
    warning?: string;
  }

  const steps = $derived.by((): Step[] => {
    const { contents, known, size, read, frames, time, speed } = opening;
    const rate = contents?.fps ? [`${frameRate(contents.fps)} fps`] : [];
    const length = contents?.duration ? [clock(contents.duration)] : [];
    const isRead = opening.isPast('frames');
    const found = `${number(frames)} frames`;
    const source = { before: 'known from last time', table: 'listed in the file' };
    const isReadingAll = opening.phase === 'frames' && !known;
    const kinds = contents?.container ?? 'This kind of file';
    return [
      {
        phase: 'contents',
        title: 'See what is in the file',
        result: contents ? contents.container : '',
        lines: contents
          ? [
              [contents.codec, `${contents.width}×${contents.height}`, ...rate, ...length].join(' · '),
              [
                ...count(contents.audio, 'audio track'),
                ...count(contents.subtitles, 'subtitle track'),
                ...count(contents.chapters, 'chapter'),
                ...count(contents.attachments, 'attached file'),
              ].join(' · '),
            ].filter(Boolean)
          : [],
      },
      {
        phase: 'frames',
        title: 'Find every frame',
        result: isRead ? [found, known && source[known]].filter(Boolean).join(', ') : '',
        done: isReadingAll ? opening.done : undefined,
        lines: isReadingAll
          ? [
              [
                `${fileSize(read)} of ${fileSize(size)}`,
                ...(speed ? [`${fileSize(speed)}/s`, `${duration(opening.secondsLeft)} left`] : []),
              ].join(' · '),
              `${found} so far, up to ${clock(time)}`,
            ]
          : [],
        why: isReadingAll
          ? `${kinds} files do not list their frames, so this goes through the whole file, but only the first time.`
          : '',
        warning: opening.damage,
      },
      {
        phase: 'hdr',
        title: 'Look at the colors and for Dolby Vision or HDR10+',
        result: opening.isPast('hdr') ? opening.hdr.join(', ') || 'None' : '',
      },
      {
        phase: 'picture',
        title: 'Show the first picture',
        lines: opening.phase === 'picture' ? ['Starting VapourSynth and the filters'] : [],
      },
      {
        phase: 'checks',
        title: 'Look for black bars and interlacing',
        result: opening.phase === 'checks' ? `${opening.checked} of ${opening.places} places` : '',
        why: opening.isPast('checks') ? '' : 'You can already edit while this is going on.',
      },
    ];
  });

  /** After a failure, nothing else happens. */
  const shown = $derived(
    opening.failedAt
      ? steps.filter(({ phase }) => opening.isPast(phase) || phase === opening.failedAt)
      : steps,
  );

  const others = $derived(app.openings.filter((other) => other !== opening));

  function stateOf(other: Opening): string {
    if (other.phase === 'failed') return other.error;
    if (other.phase === 'waiting') return 'Waiting';
    if (other.isReading) return 'Reading';
    return other.phase === 'checks' ? `Open, ${other.checked} of ${other.places} places checked` : 'Open';
  }
  const pending = $derived(app.openings.filter((other) => other.isPending));
</script>

<Dialog title="{opening.failedAt ? 'Could not open' : 'Opening'} {opening.name}" width="600px" hasDone={false}>
  {#snippet head()}
    {#if opening.size}<span class="mono muted size">{fileSize(opening.size)}</span>{/if}
  {/snippet}
  <ol>
    {#each shown as { phase, title, result, lines = [], why, done, warning } (phase)}
      {const isFailed = $derived(opening.failedAt === phase)}
      {const isNow = $derived(opening.phase === phase)}
      {const isPast = $derived(opening.isPast(phase))}
      <li class={{ later: !isPast && !isNow && !isFailed }} aria-current={isNow ? 'step' : undefined}>
        <span class={['mark', { now: isNow, past: isPast, failed: isFailed }]}>
          {#if isPast}
            <svg viewBox="0 0 12 12" width="12" height="12"><path d="M2.5 6.2l2.4 2.4 4.6-5" /></svg>
          {:else if isFailed}<Icon name="close" size={10} />{/if}
        </span>
        <div class="what">
          <div class="line">
            <span class="grow">{title}</span>
            {#if done !== undefined}<span class="mono">{Math.floor(done * 100)}%</span>
            {:else if result}<span class="mono muted cut">{result}</span>{/if}
          </div>
          {#if done !== undefined}
            <div class="bar"><i style:width="{done * 100}%"></i></div>
          {/if}
          {#each lines as line (line)}<div class="mono muted">{line}</div>{/each}
          {#if why}<div class="muted why">{why}</div>{/if}
          {#if warning}<div class="warning">{warning}</div>{/if}
          {#if isFailed}<div class="warning selectable">{opening.error}</div>{/if}
        </div>
      </li>
    {/each}
  </ol>
  {#if others.length}
    <ul>
      {#each others as other (other.path)}
        <li>
          <span class="cut grow" title={other.path}>{other.name}</span>
          <span class={['cut', other.phase === 'failed' ? 'warning' : 'muted']}>{stateOf(other)}</span>
          {#if other.phase === 'waiting'}
            <button class="quiet leave" title="Do not open it" onclick={() => app.stopOpening(other)}>
              <Icon name="close" size={12} />
            </button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
  <footer>
    {#if pending.length}
      {#if opening.isReading && opening.phase !== 'picture'}
        <button onclick={() => app.stopOpening(opening)}>
          {pending.length > 1 ? 'Skip this file' : 'Cancel'}
        </button>
      {/if}
      {#if pending.length > 1}
        <button onclick={() => pending.forEach((other) => app.stopOpening(other))}>Cancel all</button>
      {/if}
      <span class="grow"></span>
      <button class="main" onclick={() => app.hideOpening()}>Continue in background</button>
    {:else}
      <span class="grow"></span>
      <button class="main" onclick={() => app.hideOpening()}>Close</button>
    {/if}
  </footer>
</Dialog>

<style>
  .size {
    margin-left: auto;
  }

  ol,
  ul {
    padding: 0;
    margin: 0;
    list-style: none;
  }

  ol {
    overflow: auto;
    padding: 14px 16px 4px;
  }

  ol li {
    position: relative;
    display: flex;
    padding-bottom: 14px;
    gap: 12px;
  }

  /* The line from one step to the next. */
  ol li:not(:last-child)::before {
    position: absolute;
    top: 20px;
    bottom: -2px;
    left: 8.5px;
    width: 1px;
    background: var(--edge);
    content: '';
  }

  .later .what {
    color: var(--muted);
  }

  .mark {
    display: grid;
    width: 18px;
    height: 18px;
    flex: none;
    border: 1.5px solid #5d5d60;
    border-radius: 50%;
    place-items: center;
  }

  .past {
    border-color: #55555b;
    background: #3a3a3f;
  }

  .mark path {
    fill: none;
    stroke: #d4d4d8;
    stroke-width: 1.6;
  }

  .now {
    border-color: #55555b;
    border-top-color: #e6e6e6;
    animation: turn 1s linear infinite;
  }

  .failed {
    border-color: var(--warm);
    color: var(--warm);
  }

  @keyframes turn {
    to {
      transform: rotate(1turn);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .now {
      border-color: #e6e6e6;
      animation: none;
    }
  }

  .what {
    display: grid;
    min-width: 0;
    flex: 1;
    gap: 3px;
  }

  .line {
    display: flex;
    gap: 14px;
  }

  .line .grow {
    flex: 1 0 auto;
  }

  .why {
    font-size: 12px;
  }

  .warning {
    color: var(--warm);
    font-size: 12px;
  }

  .bar {
    overflow: hidden;
    height: 4px;
    margin: 4px 0;
    border-radius: 2px;
    background: #131314;
  }

  .bar i {
    display: block;
    height: 100%;
    background: #d4d4d8;
  }

  ul {
    overflow: auto;
    max-height: 150px;
    flex: none;
    padding: 6px 16px;
    border-top: 1px solid var(--line);
  }

  ul li {
    display: flex;
    min-height: 26px;
    align-items: center;
    font-size: 12px;
    gap: 12px;
  }

  .leave {
    padding: 4px;
    margin-right: -4px;
    color: var(--muted);
  }

  footer {
    display: flex;
    flex: none;
    padding: 10px 14px;
    border-top: 1px solid var(--line);
    gap: 8px;
  }
</style>
