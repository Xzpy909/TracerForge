<script lang="ts">
  import { jobPicture, jobText } from '../lib/api.ts';
  import { app, isOver, progress, secondsLeft } from '../lib/app.svelte.ts';
  import { clock, duration, fileSize } from '../lib/format.ts';
  import { plain, styled } from '../lib/terminal.ts';
  import JobCard from './JobCard.svelte';
  import Picture from './Picture.svelte';
  import UpdateCard from './UpdateCard.svelte';

  const { job } = $derived(app);
  const source = $derived(job && app.jobSources.get(job.id));

  let lines = $state.raw<string[]>([]);
  let live = $state('');
  let picture = $state.raw<ImageData | null>(null);
  let hasCopied = $state(false);

  const id = $derived(job?.id);

  // Fetches new lines as long as the job is shown.
  $effect(() => {
    if (id === undefined) return;
    const shown = id;
    let isShown = true;
    let timer: ReturnType<typeof setTimeout>;
    let known: string[] = [];
    lines = known;
    live = '';
    const fetchLines = async () => {
      const [added, last] = await jobText(shown, known.length);
      if (!isShown) return;
      if (added.length) lines = known = [...known, ...added];
      live = last;
      timer = setTimeout(fetchLines, 300);
    };
    void fetchLines();
    return () => {
      isShown = false;
      clearTimeout(timer);
    };
  });

  const pictureKey = $derived(job && `${job.id} ${job.picture}`);
  $effect(() => {
    if (!pictureKey || id === undefined) return;
    let isWanted = true;
    void jobPicture(id).then((image) => {
      if (isWanted) picture = image;
    });
    return () => (isWanted = false);
  });

  const stats = $derived.by((): [string, string][] => {
    if (!job) return [];
    const { frames, allFrames, speed, frameRate, bytes, seconds, phase } = job;
    // A first pass may write no video.
    const isKnown = frames > 0 && bytes > 0;
    const length = frames / frameRate;
    const rate = isKnown ? `${Math.round((bytes * 8) / length / 1000)} kb/s` : '–';
    const guess = (bytes / frames) * allFrames;
    const size = phase === 'encoding' && isKnown ? `${fileSize(bytes)} of about ${fileSize(guess)}` : fileSize(bytes);
    const left = isOver(job) ? '–' : phase !== 'encoding' ? '–' : app.isRunning ? duration(secondsLeft(job)) : 'Paused';
    return [
      ['Frames', allFrames ? `${frames} / ${allFrames}` : '–'],
      ...(job.passes > 1 ? [['Pass', `${job.pass} of ${job.passes}`] as [string, string]] : []),
      ['Speed', speed ? `${speed.toFixed(1)} fps (${(speed / frameRate).toFixed(2)}×)` : '–'],
      ['Bitrate', rate],
      [phase === 'done' ? 'File' : 'Size', bytes ? size : '–'],
      ['Elapsed', clock(seconds)],
      ['Left', left],
    ];
  });

  async function copy() {
    await navigator.clipboard.writeText([...lines, live].map(plain).join('\n').trimEnd());
    hasCopied = true;
    setTimeout(() => (hasCopied = false), 1500);
  }
</script>

<div class="page">
  <aside>
    <header>
      <b class="grow">Jobs</b>
      {#if app.hasWork}
        <button onclick={() => app.runJobs(!app.isRunning)}>
          {app.isRunning ? 'Pause' : 'Start'}
        </button>
      {/if}
    </header>
    <div class="list">
      {#each app.jobs as other (other.id)}
        <JobCard job={other} isShown={other.id === id} />
      {:else}
        <p class="muted">No jobs yet.</p>
      {/each}
    </div>
    <UpdateCard />
  </aside>

  {#if job}
    <main>
      <section>
        <div class="now">
          <div class="picture">
            {#if picture}<Picture image={picture} />{/if}
          </div>
          <div class="mono muted">
            {#if source}
              <span class="at">{clock(job.sourceFrame / source.fps)}</span>
              of {clock(source.frames / source.fps)}
            {/if}
          </div>
        </div>
        <div class="facts">
          <div class="head">
            <b class="cut grow" title={job.target}>{job.name}</b>
            <span class="mono percent">{(progress(job) * 100).toFixed(1)}%</span>
          </div>
          <div class="bar"><i style:width="{progress(job) * 100}%"></i></div>
          <dl>
            {#each stats as [name, value] (name)}
              <div><dt>{name}</dt><dd class="mono">{value}</dd></div>
            {/each}
          </dl>
          {#if job.error}<p class="error selectable">{job.error}</p>{/if}
        </div>
      </section>
      <div class="bar-output">
        <span class="grow">Encoder output</span>
        <button class="link" onclick={copy}>{hasCopied ? 'Copied' : 'Copy'}</button>
      </div>
      <!-- The reversed column keeps the end in view while lines are added. -->
      <div class="output">
        <pre class="mono selectable">{#each live ? [...lines, live] : lines as line, i (i)}<div>{#each styled(line) as part, j (j)}<span class={part.style}>{part.text}</span>{:else}<br />{/each}</div>{/each}</pre>
      </div>
    </main>
  {/if}
</div>

<style>
  .page {
    display: grid;
    min-height: 0;
    grid-column: 1 / -1;
    grid-template-columns: minmax(200px, 300px) minmax(0, 1fr);
  }

  aside,
  main {
    display: flex;
    min-height: 0;
    flex-direction: column;
  }

  aside {
    border-right: 1px solid var(--line);
    background: var(--panel);
  }

  header {
    display: flex;
    min-height: 50px;
    align-items: center;
    padding: 0 12px;
  }

  .list {
    display: grid;
    overflow: auto;
    flex: 1;
    align-content: start;
    padding: 0 8px 8px;
    gap: 7px;
  }

  .list p {
    margin: 0 4px;
  }

  main {
    background: #161618;
  }

  section {
    display: flex;
    padding: 14px 18px 12px;
    border-bottom: 1px solid var(--line);
    background: var(--panel);
    gap: 20px;
  }

  .now {
    width: min(340px, 36%);
    flex: none;
  }

  .picture {
    display: grid;
    overflow: hidden;
    border-radius: 8px;
    margin-bottom: 6px;
    aspect-ratio: 16 / 9;
    background: #0f0f10;
  }

  .picture :global(canvas) {
    object-fit: contain;
  }

  .at {
    color: #e6e6e6;
  }

  .facts {
    min-width: 0;
    flex: 1;
  }

  .head {
    display: flex;
    align-items: baseline;
    font-size: 15px;
    gap: 12px;
  }

  .percent {
    font-size: 20px;
    font-weight: 600;
  }

  .bar {
    overflow: hidden;
    height: 6px;
    border-radius: 3px;
    margin: 11px 0 13px;
    background: #131314;
  }

  .bar i {
    display: block;
    height: 6px;
    background: #d4d4d8;
  }

  dl {
    display: flex;
    flex-wrap: wrap;
    margin: 0;
    gap: 12px 30px;
  }

  dt {
    color: var(--muted);
    font-size: 12px;
  }

  dd {
    margin: 0;
    font-size: 13px;
  }

  .error {
    margin: 12px 0 0;
    color: #ff8f8f;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .bar-output {
    display: flex;
    padding: 8px 18px 0;
    color: var(--muted);
    font-size: 12px;
  }

  .output {
    display: flex;
    overflow: auto;
    min-height: 0;
    flex: 1;
    flex-direction: column-reverse;
    padding: 6px 18px 16px;
  }

  pre {
    margin: 0 0 auto;
    color: var(--soft);
    line-height: 19px;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .strong {
    color: #f4f4f5;
    font-weight: 600;
  }

  .weak {
    color: #85858c;
  }

  .name {
    color: #8cc8d2;
  }

  .good {
    color: #93cf9f;
  }

  .warning {
    color: var(--warm);
  }

  .bad {
    color: #ff8f8f;
  }
</style>
