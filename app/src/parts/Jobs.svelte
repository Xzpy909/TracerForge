<script lang="ts">
  import { type Plan, jobPicture, jobText } from '../lib/api.ts';
  import { app, isOver, secondsLeft } from '../lib/app.svelte.ts';
  import { clock, duration, fileSize } from '../lib/format.ts';
  import { plain, styled } from '../lib/terminal.ts';
  import JobList from './JobList.svelte';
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

  /** What the output of the encoder does not say, or not at a glance. */
  const stats = $derived.by((): [string, string][] => {
    if (!job) return [];
    const { frames, allFrames, speed, bytes, seconds, phase, pass, passes } = job;
    // A first pass may write no video.
    const isKnown = frames > 0 && bytes > 0;
    const guess = (bytes / frames) * allFrames;
    const size = phase === 'encoding' && isKnown ? `about ${fileSize(guess)}` : bytes ? fileSize(bytes) : '–';
    if (isOver(job)) return [['Size', size], ['Took', clock(seconds)]];
    const left = phase !== 'encoding' ? '–' : app.isRunning ? duration(secondsLeft(job)) : 'Paused';
    return [
      ...(passes > 1 ? [['Pass', `${pass} of ${passes}`] as [string, string]] : []),
      ['Speed', speed ? `${speed.toFixed(1)} fps` : '–'],
      ['Size', size],
      ['Left', left],
    ];
  });

  const isWaiting = $derived(job?.phase === 'waiting');

  const ENDS: [Plan['whenDone'], string][] = [
    ['nothing', 'Do nothing'],
    ['close', 'Close TracerForge'],
    ['sleep', 'Sleep'],
    ['hibernate', 'Hibernate'],
    ['shutdown', 'Shut down'],
  ];

  async function copy() {
    await navigator.clipboard.writeText([...lines, live].map(plain).join('\n').trimEnd());
    hasCopied = true;
    setTimeout(() => (hasCopied = false), 1500);
  }
</script>

<div class="page">
  <section class="jobs">
    <header>
      <b class="grow">Jobs</b>
      {#if app.hasWork}
        <button onclick={() => app.runJobs(!app.isRunning)}>
          {app.isRunning ? 'Pause' : 'Start'}
        </button>
      {/if}
    </header>
    <JobList />
    {#if app.hasWork}
      <div class="plan">
        {#if app.activeJob}
          <label>
            <input
              type="checkbox"
              checked={app.plan.stopsAfterJob}
              onchange={(event) => app.setPlan({ stopsAfterJob: event.currentTarget.checked })}
            />
            Pause after this job
          </label>
        {/if}
        <span class="grow"></span>
        <label>
          When all are done
          <select
            value={app.plan.whenDone}
            onchange={(event) => app.setPlan({ whenDone: event.currentTarget.value as Plan['whenDone'] })}
          >
            {#each ENDS as [value, text] (value)}<option {value}>{text}</option>{/each}
          </select>
        </label>
      </div>
    {/if}
    {#if app.releases.phase !== 'nothing' && !app.releases.isHidden}<UpdateCard />{/if}
  </section>

  {#if job && isWaiting}
    <main>
      <div class="facts">
        <div class="head">
          <b class="grow whole">{job.name}</b>
          <button onclick={() => app.editJob(job.id)}>Edit</button>
        </div>
        {#if !job.isOn}<p class="muted">Switched off, so it is skipped.</p>{/if}
        {#each source?.notes ?? [] as note (note)}<p class="warm">{note}</p>{/each}
        <dl class="lines">
          {#if source?.template}<div><dt>Template</dt><dd>{source.template}</dd></div>{/if}
          <div><dt>Encoder</dt><dd>{source?.summary}</dd></div>
          {#each source?.facts ?? [] as [name, value] (name)}
            <div><dt>{name}</dt><dd class="whole">{value}</dd></div>
          {/each}
        </dl>
      </div>
    </main>
  {:else if job}
    <main>
      <div class="picture">
        {#if picture}<Picture image={picture} />{/if}
        {#if source && !isOver(job)}
          <span class="mono at">{clock(job.sourceFrame / source.fps)} of {clock(source.frames / source.fps)}</span>
        {/if}
      </div>
      <div class="facts">
        <div class="head">
          <b class="grow whole">{job.name}</b>
          {#if isOver(job)}<button onclick={() => app.runAgain([job.id])}>Run again</button>{/if}
        </div>
        <dl>
          {#each stats as [name, value] (name)}
            <div><dt>{name}</dt><dd class="mono">{value}</dd></div>
          {/each}
        </dl>
        {#if job.error}<p class="error selectable">{job.error}</p>{/if}
      </div>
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
    grid-template-columns: minmax(0, 1.3fr) minmax(360px, 1fr);
  }

  .jobs,
  main {
    display: flex;
    min-width: 0;
    min-height: 0;
    flex-direction: column;
  }

  .jobs {
    border-right: 1px solid var(--line);
    background: var(--panel);
  }

  header {
    display: flex;
    min-height: 48px;
    align-items: center;
    padding: 0 12px 0 18px;
  }

  .plan {
    display: flex;
    flex-wrap: wrap;
    padding: 6px 12px 6px 18px;
    border-top: 1px solid var(--line);
    gap: 0 20px;
  }

  .plan label {
    display: flex;
    min-height: 34px;
    align-items: center;
    gap: 9px;
  }

  .plan select {
    width: 150px;
  }

  main {
    background: #161618;
  }

  .picture {
    position: relative;
    display: grid;
    overflow: hidden;
    max-height: 36vh;
    flex: none;
    aspect-ratio: 16 / 9;
    background: #0f0f10;
  }

  .picture :global(canvas) {
    object-fit: contain;
  }

  .at {
    position: absolute;
    bottom: 8px;
    left: 10px;
    padding: 1px 7px;
    border-radius: 5px;
    background: rgb(14 14 17 / 75%);
  }

  .facts {
    flex: none;
    padding: 13px 18px 12px;
    border-bottom: 1px solid var(--line);
    background: var(--panel);
  }

  .head {
    display: flex;
    align-items: flex-start;
    gap: 14px;
  }

  .whole {
    overflow-wrap: anywhere;
  }

  .facts p {
    margin: 6px 0 0;
  }

  .warm {
    color: var(--warm);
  }

  dl {
    display: flex;
    flex-wrap: wrap;
    margin: 10px 0 0;
    gap: 8px 28px;
  }

  dt {
    color: var(--muted);
    font-size: 12px;
  }

  dd {
    min-width: 0;
    margin: 0;
  }

  .lines {
    display: grid;
    gap: 7px;
  }

  .lines div {
    display: grid;
    grid-template-columns: 78px minmax(0, 1fr);
    align-items: baseline;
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
