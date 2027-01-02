/* The state of the window. */
import { open } from '@tauri-apps/plugin-dialog';
import * as api from './api.ts';
import { getCurrentWindow } from '@tauri-apps/api/window';
import type { JobSource, JobState, OpeningNews, Plan, Programs, WhenDone } from './api.ts';
import { type Languages, isLanguage, keptLanguages, ruleFor, withoutPairs } from './container.ts';
import { baseName } from './format.ts';
import type { MenuItem } from './menu.ts';
import {
  type Entry,
  type FilterPreset,
  type Profile,
  type Template,
  firstFilterPresets,
  firstProfiles,
  firstTemplates,
} from './presets.ts';
import { Opening } from './opening.svelte.ts';
import { Previewer } from './preview.svelte.ts';
import { Updater } from './tracers.svelte.ts';
import { AppUpdater } from './updates.svelte.ts';
import type { SavedProject, Session } from './session.ts';
import { Batch, type Row } from './batch.svelte.ts';
import { summary } from './encoders.ts';
import { kindOf as kindOfFilter } from './filters.ts';
import { about } from './jobs.ts';
import { byName } from './names.ts';
import { isSamePath } from './targets.ts';
import { type Lane, Project, newId, toChoices, toFilters } from './project.svelte.ts';

const VIDEOS =
  'mkv mp4 m4v mov webm 3gp m2ts mts ts m2t vob mpg mpeg avi divx wmv asf flv f4v ogv ogm mxf dv'.split(' ');
const SUBTITLES = 'srt ass ssa vtt sup idx sub ttml dfxp smi stl scc lrc'.split(' ');
/** Videos can have these tracks too, but only through "Add file". */
const SOUND =
  'ac3 eac3 ec3 dts dtshd dtsma thd truehd mlp aac m4a mp3 mp2 flac wav w64 rf64 opus ogg oga mka wma'.split(' ');
const KNOWN = [...VIDEOS, ...SUBTITLES, ...SOUND];
const KINDS = {
  audio: { name: 'Sound', extensions: SOUND, open: api.openSound },
  subtitle: { name: 'Subtitles', extensions: SUBTITLES, open: api.openSubtitles },
};
type Kind = keyof typeof KINDS;

const extensionOf = (path: string) => path.split('.').pop()?.toLowerCase() ?? '';
const kindOf = (path: string): Kind | undefined =>
  (['audio', 'subtitle'] as const).find((kind) => KINDS[kind].extensions.includes(extensionOf(path)));

/** How long the user can stop what happens after the jobs. */
const GRACE = 30_000;
/** How long opening may take without a window about it, in milliseconds. */
const OPENING_DELAY = 500;

export type EntryList = 'profiles' | 'filterPresets' | 'templates';
export type Dialog =
  | { name: 'options'; onlyChanged: boolean; category?: string }
  | { name: 'container' }
  | { name: 'script' }
  | { name: 'programs' }
  | { name: 'updates' }
  | { name: 'news' }
  | { name: 'entries'; list: EntryList }
  | { name: 'templates'; id: number | null; showsOptions?: boolean }
  | { name: 'batch' };

class App {
  page = $state<'edit' | 'jobs'>('edit');
  projects = $state<Project[]>([]);
  current = $state.raw<Project | null>(null);
  dialog = $state.raw<Dialog | null>(null);
  menu = $state.raw<{ items: () => MenuItem[]; x: number; y: number } | null>(null);
  /** The files that are being opened, until all of them are. */
  openings = $state.raw<Opening[]>([]);
  /** Whether the user wants to see how that goes. */
  showsOpening = $state(false);
  /** The one that is being read, or else the last one. */
  opening = $derived(
    this.openings.find(({ isReading }) => isReading) ??
      this.openings.find(({ phase }) => phase === 'failed') ??
      this.openings.at(-1) ??
      null,
  );
  message = $state('');
  /** The one whose window is open, and all whose files are not jobs yet. */
  batch = $state.raw<Batch | null>(null);
  batches = $state.raw<Batch[]>([]);
  /** Videos that become jobs as soon as they are read. */
  coming = $derived(
    this.batches.filter(({ goal }) => goal === 'jobs').flatMap(({ rows }) => rows.filter(({ isOpen }) => isOpen)),
  );

  view = $state<'source' | 'filtered' | 'split'>('filtered');
  isFit = $state(true);
  /** Where the line between the pictures is, from 0 to 1. */
  split = $state(0.5);
  isCropping = $state(false);
  isPlaying = $state(false);
  lane = $state<Lane>('cuts');
  selected = $state<number | null>(null);
  /** The filter whose settings are open. */
  editing = $state<number | null>(null);
  previewer = new Previewer();

  profiles = $state<Profile[]>(firstProfiles());
  filterPresets = $state<FilterPreset[]>(firstFilterPresets());
  templates = $state<Template[]>(firstTemplates());
  template = $state(0);
  programs = $state<Programs | null>(null);
  ownPrograms = $state<Partial<Programs>>({});
  updater = new Updater(() => this.refreshPrograms());
  releases = new AppUpdater(
    () => this.isBusy || this.coming.length > 0,
    () => this.session,
  );
  /** Before that, nothing is saved. */
  isLoaded = $state(false);

  jobs = $state<JobState[]>([]);
  isRunning = $state(false);
  shownJob = $state<number | null>(null);
  jobSources = new Map<number, JobSource>();

  job = $derived(
    this.jobs.find((job) => job.id === this.shownJob) ??
      this.jobs.find((job) => !isOver(job)) ??
      this.jobs.at(-1) ??
      null,
  );
  activeJob = $derived(this.jobs.find((job) => !isOver(job) && job.phase !== 'waiting') ?? null);

  waiting = $derived(this.jobs.filter((job) => job.phase === 'waiting'));
  /** The newest comes first. */
  finished = $derived(this.jobs.filter(isOver).reverse());

  /** Those that the buttons and keys are about. */
  picked = $state<number[]>([]);
  /** Where a selection with Shift begins. */
  #anchor: number | null = null;
  plan = $state<Plan>({ stopsAfterJob: false, whenDone: 'nothing' });
  /** What is about to happen because all jobs are done, and when. */
  ending = $state.raw<{ how: WhenDone; at: number } | null>(null);
  /** How many jobs can be brought back. */
  removed = $state(0);
  #forgetting: ReturnType<typeof setTimeout> | undefined;

  hasWork = $derived(
    this.activeJob !== null || this.waiting.some((job) => job.isOn) || this.coming.length > 0,
  );

  /** Whether a job runs, or the next one is about to. The queue stops by itself when
      nothing is left, which is a moment after the last job says that it is done. */
  isBusy = $derived(this.activeJob !== null || this.isRunning);

  async start() {
    const saved = (await api.loadSettings()) as Partial<
      Pick<App, EntryList | 'ownPrograms' | 'template'>
    > | null;
    if (saved?.profiles) this.profiles = saved.profiles;
    if (saved?.filterPresets) this.filterPresets = saved.filterPresets;
    if (saved?.templates?.length) this.templates = saved.templates;
    if (saved?.template !== undefined) this.template = saved.template;
    await this.choosePrograms(saved?.ownPrograms ?? {});
    this.isLoaded = true;
    await this.releases.start();
    void this.updater.start();
    await this.#loadSources();
    const before = await api.takeSession();
    if (before) await this.#restore(before);
    await this.refresh();
    await this.openFiles(await api.firstFiles());
  }

  /** What to write to the disk when it changes. */
  get settings() {
    const { profiles, filterPresets, templates, template, ownPrograms } = this;
    return $state.snapshot({ profiles, filterPresets, templates, template, ownPrograms });
  }

  async save(settings: unknown) {
    try {
      await api.saveSettings(settings);
    } catch (error) {
      this.message = `The settings were not saved: ${error}`;
    }
  }

  async choosePrograms(own: Partial<Programs>) {
    this.ownPrograms = own;
    await api.setPrograms(own);
    await this.refreshPrograms();
  }

  async refreshPrograms() {
    [this.programs] = await api.programs();
    this.previewer.forget();
  }

  async browse() {
    const paths = await open({
      multiple: true,
      filters: [
        { name: 'Videos', extensions: VIDEOS },
        { name: 'All files', extensions: ['*'] },
      ],
    });
    if (paths) await this.openFiles(paths);
  }

  async browseFolder() {
    const folder = await open({ directory: true });
    if (folder) await this.openFiles([folder]);
  }

  /** Asks for files with sound or subtitles, and adds them. */
  async browseTracks(project: Project, kind: Kind) {
    const { name, extensions } = KINDS[kind];
    const all = { name: 'All files', extensions: ['*'] };
    const paths = await open({ multiple: true, filters: [{ name, extensions }, all] });
    if (paths) await this.addTracks(project, kind, paths);
  }

  async addTracks(project: Project, kind: Kind, paths: string[]) {
    if (paths.length) this.message = '';
    for (const path of withoutPairs(paths)) {
      try {
        project.addTracks(await KINDS[kind].open(path));
      } catch (error) {
        this.message = `${baseName(path)}: ${error}`;
      }
    }
  }

  /** Opens a video, or asks what to do with several. Sound and subtitles that come
      along go to the video with their name, or else to the one that is open. */
  async openFiles(given: string[]) {
    let paths: string[];
    try {
      // Other files in a folder are of no use. Those that were given by themselves may be videos.
      const isUseful = (path: string) => given.includes(path) || KNOWN.includes(extensionOf(path));
      paths = (await api.filesIn(given)).filter(isUseful);
    } catch (error) {
      this.message = String(error);
      return;
    }
    if (given.length && !paths.length) this.message = 'There are no videos in this folder.';
    const videos = paths.filter((path) => !kindOf(path));
    const others = paths.filter((path) => kindOf(path));
    // On the Jobs page, nobody wants to edit.
    const isBatch = this.batch ? paths.length > 0 : videos.length > (this.page === 'jobs' ? 0 : 1);
    if (isBatch) return this.#addBatch(videos, others);
    await this.#openVideos(videos);
    for (const kind of ['audio', 'subtitle'] as const) {
      const added = others.filter((path) => kindOf(path) === kind);
      if (!added.length) continue;
      if (this.current) await this.addTracks(this.current, kind, added);
      else this.message = 'Open a video first, then add its sound and subtitles.';
    }
  }

  /* Several videos at once */

  get #usualTemplate(): Template {
    return this.templates.find(({ id }) => id === this.template) ?? this.templates[0];
  }

  #newBatch(template: Template | null): Batch {
    const isTaken = (path: string) => this.jobs.some((job) => !isOver(job) && isSamePath(job.target, path));
    const batch = new Batch(template, isTaken);
    this.batch = batch;
    this.batches = [...this.batches, batch];
    return batch;
  }

  /** Shows the window that asks what to do with some videos, and reads them. If it is there
      already, they join the others. */
  async #addBatch(videos: string[], others: string[]) {
    const batch = this.batch ?? this.#newBatch(this.#usualTemplate);
    batch.add(videos.toSorted(byName).map((path) => new Opening(path)), others);
    if (this.dialog?.name !== 'templates') this.dialog = { name: 'batch' };
    await this.readBatch(batch);
  }

  /** The same for the files that are open. Their settings stay, unless a template is chosen. */
  batchOpen() {
    const projects = this.projects.filter(({ jobId }) => jobId === null);
    const batch = this.#newBatch(null);
    const openings = projects.map(({ file }) => {
      const known = this.openings.find(({ path }) => path === file.path);
      const opening = known ?? new Opening(file.path);
      if (!known) opening.phase = 'done';
      return opening;
    });
    batch.add(openings).forEach((row, place) => {
      row.project = projects[place];
      row.isOn = true;
    });
    this.dialog = { name: 'batch' };
  }

  /** Reads the files that are wanted, one after the other. */
  async readBatch(batch: Batch) {
    if (batch.isReading) return;
    batch.isReading = true;
    while (this.batches.includes(batch)) {
      const row = batch.rows.find(({ isOn, opening }) => isOn && opening.phase === 'waiting');
      if (!row) break;
      await this.#readRow(batch, row);
      void this.#useBatch(batch);
    }
    batch.isReading = false;
  }

  async #readRow(batch: Batch, row: Row) {
    const { opening } = row;
    this.openings = [...this.openings, opening];
    opening.phase = 'contents';
    try {
      const file = await api.openFile(opening.path);
      const project = new Project(file, batch.template ?? this.#usualTemplate);
      for (const kind of ['audio', 'subtitle'] as const) {
        await this.addTracks(project, kind, row.extras.filter((path) => kindOf(path) === kind));
      }
      batch.apply(project);
      row.project = project;
      opening.phase = 'checks';
      // The next file need not wait for this, but each check takes a whole processor.
      batch.checks = batch.checks.then(async () => {
        if (this.batches.includes(batch)) await this.#examine(project, opening);
        this.openings = this.openings.filter((other) => other !== opening);
      });
    } catch (error) {
      // The user may have stopped it.
      if (!this.openings.includes(opening)) row.isOn = false;
      opening.fail(String(error));
      this.openings = this.openings.filter((other) => other !== opening);
    }
  }

  /** Makes jobs of the files that are ready, or opens them, once the user has said so. */
  #useBatch(batch: Batch): Promise<void> {
    batch.uses = batch.uses.then(async () => {
      if (batch.goal === null) return;
      for (const row of batch.rows) {
        if (!this.batches.includes(batch)) return;
        if (row.project && row.isOpen) await this.#useRow(batch, row, row.project);
      }
      if (batch.isOver && this.batches.includes(batch)) await this.#endBatch(batch);
    });
    return batch.uses;
  }

  async #useRow(batch: Batch, row: Row, project: Project) {
    const { opening } = row;
    if (batch.goal === 'edit') {
      row.isUsed = true;
      const known = this.projects.find(({ file, jobId }) => file.path === opening.path && jobId === null);
      if (!known) this.projects.push(project);
      if (!this.current || this.page === 'jobs') this.select(known ?? project);
      return;
    }
    if (opening.phase !== 'done') return;
    row.isThere = await api.exists(project.targetFile);
    let reason = row.problem || (row.isSkipped ? 'encoded already' : '');
    try {
      if (!reason) await this.#queue(project, row.isThere, null, row.notes, batch.template?.name);
    } catch (error) {
      reason = String(error);
    }
    row.isUsed = true;
    if (reason) batch.left.push([opening.name, reason]);
    else this.projects = this.projects.filter((other) => other !== project);
    await this.refresh();
  }

  async #endBatch(batch: Batch) {
    this.batches = this.batches.filter((other) => other !== batch);
    this.current ??= this.projects[0] ?? null;
    // Its window is gone, so nobody would know.
    const failed = batch.rows.filter(({ isOn, opening }) => isOn && opening.phase === 'failed');
    const left = [...batch.left, ...failed.map(({ opening }) => [opening.name, opening.error])];
    if (left.length) this.message = `Left out: ${left.map(([name, reason]) => `${name} (${reason})`).join(', ')}`;
    await this.#tellComing();
  }

  /** While more jobs are coming, the queue does not stop, and the computer stays on. */
  async #tellComing() {
    await api.queueExpect(this.coming.length > 0);
    await this.refresh();
  }

  async stopComing() {
    const { coming } = this;
    this.batches = this.batches.filter(({ goal }) => goal !== 'jobs');
    for (const { opening } of coming) if (opening.isReading) void api.stopOpening(opening.path);
    this.current ??= this.projects[0] ?? null;
    await this.#tellComing();
  }

  async confirmBatch(isStarted: boolean) {
    const { batch } = this;
    if (!batch) return;
    batch.goal = 'jobs';
    if (batch.template) this.template = batch.template.id;
    this.batch = null;
    this.dialog = null;
    const isIn = (project: Project) => batch.rows.some((row) => row.isOn && row.project === project);
    if (this.current && isIn(this.current)) {
      this.current = this.projects.find((project) => !isIn(project)) ?? null;
    }
    this.shownJob = null;
    this.picked = [];
    this.page = 'jobs';
    await this.#tellComing();
    if (isStarted) await this.runJobs(true);
    await this.#useBatch(batch);
  }

  /** Leaves the window. The files can be opened instead, to be edited one by one. */
  async leaveBatch(opensFiles: boolean) {
    const { batch } = this;
    if (!batch) return;
    this.batch = null;
    this.dialog = null;
    if (opensFiles) {
      batch.goal = 'edit';
      return this.#useBatch(batch);
    }
    this.batches = this.batches.filter((other) => other !== batch);
    for (const { opening } of batch.rows) if (opening.isReading) void api.stopOpening(opening.path);
  }

  /** Goes back to the window about new files if it is open. What was changed counts there too. */
  closeTemplates() {
    const { batch } = this;
    this.dialog = batch ? { name: 'batch' } : null;
    if (!batch?.template) return;
    const { id } = batch.template;
    batch.choose(this.templates.find((template) => template.id === id) ?? this.#usualTemplate);
  }

  async #openVideos(paths: string[]) {
    const openings = paths.map((path) => new Opening(path));
    this.openings = [...this.openings.filter(({ phase }) => phase !== 'done' && phase !== 'failed'), ...openings];
    // Most small files are open before anyone could read what happens.
    const timer = setTimeout(() => (this.showsOpening = true), OPENING_DELAY);
    for (const opening of openings) {
      const { path } = opening;
      if (!this.openings.includes(opening)) continue;
      const known = this.projects.find((project) => project.file.path === path && project.jobId === null);
      if (known) {
        this.select(known);
        opening.phase = 'done';
        continue;
      }
      const project = await this.#openVideo(opening, this.#usualTemplate);
      if (!project) continue;
      this.select(project);
      opening.phase = 'picture';
      // The window about it may be gone before anyone reads this.
      this.message = opening.damage && `${opening.name}: ${opening.damage}`;
    }
    clearTimeout(timer);
  }

  async #openVideo(opening: Opening, template: Template): Promise<Project | null> {
    const { path } = opening;
    opening.phase = 'contents';
    let project: Project | null = null;
    try {
      const file = await api.openFile(path);
      // The user may have changed their mind at the last moment.
      if (!this.openings.includes(opening)) return null;
      project = new Project(file, template);
      this.projects.push(project);
      void this.#examine(project, opening);
    } catch (error) {
      if (!this.openings.includes(opening)) return null;
      opening.fail(String(error));
      this.showsOpening = true;
    }
    return project;
  }

  /** What the Rust side tells while it reads. */
  hearOpening({ path, ...news }: OpeningNews & { path: string }) {
    this.openings.find((opening) => opening.path === path)?.hear(news);
  }

  stopOpening(opening: Opening) {
    this.openings = this.openings.filter((other) => other !== opening);
    if (opening.phase !== 'waiting') void api.stopOpening(opening.path);
    if (!this.openings.length) this.showsOpening = false;
  }

  hideOpening() {
    this.showsOpening = false;
    // What failed has been read now.
    this.openings = this.openings.filter(({ phase }) => phase !== 'failed');
  }

  /** What an update brings back. */
  get session(): Session {
    return {
      page: this.page,
      projects: this.projects.map(({ saved }) => saved),
      current: this.current?.file.path ?? null,
    };
  }

  async #loadSources() {
    for (const [id, source] of await api.queueLoad()) {
      if (source) this.jobSources.set(id, source);
    }
  }

  /** Opens a file with all that was set for it. */
  async #reopen(saved: SavedProject): Promise<Project | null> {
    const opening = new Opening(saved.path);
    this.openings = [...this.openings.filter(({ path }) => path !== saved.path), opening];
    const project = await this.#openVideo(opening, this.#usualTemplate);
    if (!project) return null;
    opening.phase = 'checks';
    await this.addTracks(project, 'audio', saved.addedSound ?? []);
    await this.addTracks(project, 'subtitle', saved.added);
    project.restore(saved, this.templates.find(({ id }) => id === saved.template) ?? null);
    await project.measureAdded();
    return project;
  }

  async #restore({ page, projects, current }: Session) {
    // An older version has its jobs in there.
    await this.#loadSources();
    await this.refresh();
    for (const saved of projects) {
      const project = await this.#reopen(saved);
      if (!project) continue;
      if (!this.current || saved.path === current) this.select(project);
    }
    this.page = page;
  }

  async #examine(project: Project, opening: Opening) {
    const { path, video } = project.file;
    const source = JSON.stringify(path);
    const script = `import vapoursynth as vs\nvs.core.tracer.Source(${source}).set_output()\n`;
    try {
      const { bars, fields } = await api.examine(path, script, video.samples);
      project.bars = bars;
      project.fields = fields;
      project.adapt();
    } catch {
      // The preview shows what is wrong.
    }
    opening.phase = 'done';
    for (const batch of this.batches) void this.#useBatch(batch);
  }

  select(project: Project) {
    this.current = project;
    this.page = 'edit';
    this.isCropping = false;
    this.isPlaying = false;
    this.selected = null;
  }

  close(project: Project) {
    const place = this.projects.indexOf(project);
    this.projects.splice(place, 1);
    if (this.current !== project) return;
    const next = this.projects[Math.min(place, this.projects.length - 1)];
    if (next) this.select(next);
    else this.current = null;
  }

  /* Profiles, filter presets and templates */

  pickProfile(profile: Profile) {
    if (!this.current) return;
    this.current.encoder = profile.encoder;
    this.current.values = { ...profile.values };
    this.current.profile = profile.id;
  }

  pickFilters(preset: FilterPreset) {
    if (this.current) this.current.filters = toFilters(preset.filters);
  }

  pickTemplate(template: Template) {
    this.template = template.id;
    this.current?.use(template);
  }

  /** The one that the open file uses, as it is in the list. */
  ownTemplate = $derived(this.templates.find(({ id }) => id === this.current?.template?.id) ?? null);

  /** What a file is set to, such as "Anime, changed". */
  templateName({ template, isChanged }: Project): string {
    const known = this.templates.find(({ id }) => id === template?.id);
    return known ? `${known.name}${isChanged ? ', changed' : ''}` : '';
  }

  /** Whether the template keeps the languages that are kept now. */
  remembersLanguages(kind: keyof Languages): boolean {
    const known = this.ownTemplate?.languages?.[kind];
    if (!known || !this.current) return false;
    const kept = keptLanguages(this.current.file, this.current.tracks, kind);
    return (
      known.every((code) => kept.some((other) => isLanguage(code, other))) &&
      kept.every((other) => known.some((code) => isLanguage(code, other)))
    );
  }

  /** Writes them into the template, or forgets them. */
  rememberLanguages(kind: keyof Languages, isWanted: boolean) {
    const template = this.ownTemplate;
    if (!template || !this.current) return;
    const { [kind]: _, ...others } = template.languages ?? {};
    const kept = keptLanguages(this.current.file, this.current.tracks, kind);
    template.languages = isWanted ? { ...others, [kind]: kept } : others;
  }

  /** Puts what is set now at the end of a list. */
  keep(list: EntryList) {
    const project = this.current;
    if (!project) return;
    const { encoder } = project;
    const values = { ...project.values };
    const filters = toChoices(project.filters);
    const id = Date.now() + newId();
    if (list === 'profiles') {
      const group = encoder === 'av1' ? 'AV1' : encoder;
      this.profiles.push({ id, group, name: 'New profile', encoder, values });
      project.profile = id;
    } else if (list === 'filterPresets') {
      this.filterPresets.push({ id, group: '', name: 'New preset', filters });
    } else {
      const old = this.ownTemplate ? $state.snapshot(this.ownTemplate) : undefined;
      const { isMp4, keepsOrigin } = project.container;
      const languages = ruleFor(project.file, project.tracks, old?.languages, old?.withoutSound);
      const name = old ? `${old.name} copy` : 'New template';
      const plain = { encoder, values, filters, isMp4, keepsOrigin, languages };
      const template: Template = { group: '', ...old, ...plain, id, name };
      this.templates.push(template);
      project.template = template;
      project.settle();
      this.template = id;
      this.dialog = { name: 'templates', id };
      return;
    }
    this.dialog = { name: 'entries', list };
  }

  /** Changes the template of the open file to what is set there now. */
  saveTemplate() {
    const { current: project, ownTemplate: template } = this;
    if (!project || !template) return;
    const { filters, ...others } = project.plain();
    // Deinterlacing may only be there because of this file.
    const isOwn = ({ name }: { name: string }) =>
      !template.deinterlaces || kindOfFilter({ name }).category !== 'Field';
    Object.assign(template, { ...others, values: { ...others.values }, filters: filters.filter(isOwn) });
    project.settle();
  }

  entries(list: EntryList): Entry[] {
    return this[list];
  }

  /* Jobs */

  /** Hands a job over. Gives its number. */
  async #queue(
    project: Project,
    overwrite: boolean,
    replaces: number | null,
    notes: string[] = [],
    template = this.templateName(project),
  ): Promise<number> {
    const source: JobSource = {
      frames: project.file.video.frames,
      fps: project.fps,
      summary: summary(project),
      facts: about(project),
      template,
      notes,
      saved: { ...project.saved, jobId: null },
    };
    const id = await api.queueAdd(project.job(overwrite), source, replaces);
    this.jobSources.set(id, source);
    return id;
  }

  async addJob(overwrite: boolean, isStarted: boolean, replaces: number | null = null) {
    const project = this.current;
    if (!project) return;
    const id = await this.#queue(project, overwrite, replaces);
    if (isStarted) await api.queueRun(true);
    await this.refresh();
    if (!isStarted && replaces === null) return;
    // The file was only open to change the job.
    if (project.jobId !== null) this.close(project);
    this.shownJob = isStarted ? null : id;
    this.picked = isStarted ? [] : [id];
    this.page = 'jobs';
  }

  /** Opens the file of a job with all that was set for it. */
  async editJob(id: number) {
    const open = this.projects.find(({ jobId }) => jobId === id);
    if (open) return this.select(open);
    const saved = this.jobSources.get(id)?.saved;
    if (!saved) return;
    const timer = setTimeout(() => (this.showsOpening = true), OPENING_DELAY);
    const project = await this.#reopen(saved);
    clearTimeout(timer);
    if (!project) return;
    project.jobId = id;
    this.select(project);
  }

  async runJobs(isRunning: boolean) {
    await api.queueRun(isRunning);
    await this.refresh();
  }

  /** Chooses jobs as in a list of files. */
  pick(id: number, event?: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean }) {
    const ids = [this.activeJob, ...this.waiting, ...this.finished].flatMap((job) => job?.id ?? []);
    if (event?.shiftKey && this.#anchor !== null && ids.includes(this.#anchor)) {
      const [from, to] = [ids.indexOf(this.#anchor), ids.indexOf(id)].sort((a, b) => a - b);
      this.picked = ids.slice(from, to + 1);
    } else {
      const isMore = event?.ctrlKey || event?.metaKey;
      const isPicked = this.picked.includes(id);
      if (!isMore) this.picked = [id];
      else this.picked = isPicked ? this.picked.filter((other) => other !== id) : [...this.picked, id];
      this.#anchor = id;
    }
    this.shownJob = id;
  }

  async switchJobs(ids: number[], isOn: boolean) {
    await api.queueSwitch(ids, isOn);
    await this.refresh();
  }

  async orderJobs(ids: number[]) {
    await api.queueOrder(ids);
    await this.refresh();
  }

  async runAgain(ids: number[]) {
    await api.queueAgain(ids);
    await this.refresh();
  }

  async stopJob(id: number, waitsAgain: boolean) {
    await api.queueStop(id, waitsAgain);
    await this.refresh();
  }

  async setPlan(plan: Partial<Plan>) {
    await api.queuePlan({ ...$state.snapshot(this.plan), ...plan });
    await this.refresh();
  }

  /** Keeps the computer and the window as they are. */
  async stay() {
    await api.queueStay();
    await this.refresh();
  }

  /** Does what was planned for the end of the jobs. */
  async end() {
    const how = this.ending?.how;
    await this.stay();
    if (how === 'close') return getCurrentWindow().close();
    try {
      if (how) await api.restComputer(how);
    } catch (error) {
      this.message = String(error);
    }
  }

  async removeJobs(ids: number[]) {
    const isMine = (job: JobState) => ids.includes(job.id);
    const list = this.waiting.some(isMine) ? this.waiting : this.finished;
    const after = list.slice(list.findIndex(isMine)).find((job) => !isMine(job));
    const next = after ?? list.findLast((job) => !isMine(job));
    const before = this.jobs.length;
    await api.queueRemove(ids);
    await this.refresh();
    this.removed = before - this.jobs.length;
    clearTimeout(this.#forgetting);
    this.#forgetting = setTimeout(() => (this.removed = 0), 15000);
    this.picked = [];
    this.shownJob = null;
    if (next) this.pick(next.id);
  }

  async restoreJobs() {
    this.removed = 0;
    await api.queueRestore();
    await this.refresh();
  }

  async refresh() {
    const state = await api.queueState();
    this.jobs = state.jobs;
    this.isRunning = state.isRunning;
    this.plan = state.plan;
    if (!state.due) this.ending = null;
    else if (!this.ending) this.ending = { how: state.due, at: Date.now() + GRACE };
    this.picked = this.picked.filter((id) => this.jobs.some((job) => job.id === id));
    for (const project of this.projects) {
      // It runs already, or is gone.
      if (!this.waiting.some(({ id }) => id === project.jobId)) project.jobId = null;
    }
  }

  showMenu(event: MouseEvent, items: () => MenuItem[]) {
    const { left, bottom } = (event.currentTarget as HTMLElement).getBoundingClientRect();
    this.menu = { items, x: left, y: bottom + 4 };
  }
}

export function isOver(job: JobState): boolean {
  return ['done', 'failed', 'cancelled'].includes(job.phase);
}

/** The part of a job that is done. Each pass starts anew, because their speeds differ too much. */
export function progress(job: JobState): number {
  if (job.phase === 'done' || job.phase === 'writing') return 1;
  return job.passes ? job.done : 0;
}

/** How many seconds a job still takes. Before the last pass, nobody knows. */
export function secondsLeft(job: JobState): number {
  if (job.pass < job.passes) return NaN;
  return ((1 - job.done) * job.allFrames) / job.speed;
}

export const app = new App();
