/* The state of the window. */
import { open } from '@tauri-apps/plugin-dialog';
import * as api from './api.ts';
import type { JobState, OpeningNews, Programs } from './api.ts';
import { type Languages, keptLanguages, withoutPairs } from './container.ts';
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
import type { Session } from './session.ts';
import { type Lane, Project, newId, toChoices, toFilters } from './project.svelte.ts';

const VIDEOS =
  'mkv mp4 m4v mov webm 3gp m2ts mts ts m2t vob mpg mpeg avi divx wmv asf flv f4v ogv ogm mxf dv'.split(' ');
const SUBTITLES = 'srt ass ssa vtt sup idx sub ttml dfxp smi stl scc lrc'.split(' ');
/** Videos can have these tracks too, but only through "Add file". */
const SOUND =
  'ac3 eac3 ec3 dts dtshd dtsma thd truehd mlp aac m4a mp3 mp2 flac wav w64 rf64 opus ogg oga mka wma'.split(' ');
const KINDS = {
  audio: { name: 'Sound', extensions: SOUND, open: api.openSound },
  subtitle: { name: 'Subtitles', extensions: SUBTITLES, open: api.openSubtitles },
};
type Kind = keyof typeof KINDS;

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
  | { name: 'entries'; list: EntryList };

/** What only the window knows about a job. */
interface JobSource {
  frames: number;
  fps: number;
}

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
    () => this.isBusy,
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

  hasWork = $derived(this.jobs.some((job) => !isOver(job)));

  /** Whether a job runs, or the next one is about to. */
  isBusy = $derived(this.activeJob !== null || (this.isRunning && this.hasWork));

  async start() {
    const saved = (await api.loadSettings()) as Partial<
      Pick<App, EntryList | 'ownPrograms' | 'template'>
    > | null;
    if (saved?.profiles) this.profiles = saved.profiles;
    if (saved?.filterPresets) this.filterPresets = saved.filterPresets;
    if (saved?.templates) this.templates = saved.templates;
    if (saved?.template !== undefined) this.template = saved.template;
    await this.choosePrograms(saved?.ownPrograms ?? {});
    this.isLoaded = true;
    await this.releases.start();
    void this.updater.start();
    const before = await api.takeSession();
    if (before) await this.#restore(...before);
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

  /** Opens videos. Sound and subtitles that come along go to the last of them, or
      to the one that is open. */
  async openFiles(paths: string[]) {
    const kindOf = (path: string): Kind | undefined => {
      const extension = path.split('.').pop()?.toLowerCase() ?? '';
      return (['audio', 'subtitle'] as const).find((kind) => KINDS[kind].extensions.includes(extension));
    };
    await this.#openVideos(paths.filter((path) => !kindOf(path)));
    for (const kind of ['audio', 'subtitle'] as const) {
      const added = paths.filter((path) => kindOf(path) === kind);
      if (!added.length) continue;
      if (this.current) await this.addTracks(this.current, kind, added);
      else this.message = 'Open a video first, then add its sound and subtitles.';
    }
  }

  async #openVideos(paths: string[]) {
    const template = this.templates.find(({ id }) => id === this.template) ?? this.templates[0];
    const openings = paths.map((path) => new Opening(path));
    this.openings = [...this.openings.filter(({ phase }) => phase !== 'done' && phase !== 'failed'), ...openings];
    // Most small files are open before anyone could read what happens.
    const timer = setTimeout(() => (this.showsOpening = true), OPENING_DELAY);
    for (const opening of openings) {
      const { path } = opening;
      if (!this.openings.includes(opening)) continue;
      const known = this.projects.find((project) => project.file.path === path);
      if (known) {
        this.select(known);
        opening.phase = 'done';
        continue;
      }
      const project = await this.#openVideo(opening, template ?? firstTemplates()[0]);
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
      jobSources: [...this.jobSources],
    };
  }

  async #restore({ page, projects, current, jobSources }: Session, jobs: Record<number, number>) {
    for (const [old, source] of jobSources) {
      if (old in jobs) this.jobSources.set(jobs[old], source);
    }
    await this.refresh();
    for (const saved of projects) {
      const opening = new Opening(saved.path);
      this.openings = [...this.openings, opening];
      const project = await this.#openVideo(opening, firstTemplates()[0]);
      if (!project) continue;
      opening.phase = 'checks';
      await this.addTracks(project, 'audio', saved.addedSound ?? []);
      await this.addTracks(project, 'subtitle', saved.added);
      project.restore(saved);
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
    } catch {
      // The preview shows what is wrong.
    }
    opening.phase = 'done';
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

  /** Whether new files start with the languages that are kept now. */
  remembersLanguages(kind: keyof Languages): boolean {
    const template = this.templates.find(({ id }) => id === this.template);
    const known = template?.languages?.[kind];
    if (!known || !this.current) return false;
    const kept = keptLanguages(this.current.file, this.current.tracks, kind);
    return kept.length === known.length && kept.every((code) => known.includes(code));
  }

  /** Writes them into the template, or forgets them. */
  rememberLanguages(kind: keyof Languages, isWanted: boolean) {
    const template = this.templates.find(({ id }) => id === this.template);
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
      const { isMp4, keepsOrigin } = project.container;
      const { file, tracks } = project;
      const languages: Languages = {};
      for (const kind of ['audio', 'subtitle'] as const) {
        // Keeping everything means that languages do not matter.
        const isAll = tracks.every(({ isKept }, i) => isKept || file.tracks[i].kind !== kind);
        if (!isAll) languages[kind] = keptLanguages(file, tracks, kind);
      }
      const name = 'New template';
      const container = { isMp4, keepsOrigin, languages };
      this.templates.push({ id, group: '', name, encoder, values, filters, ...container });
      this.template = id;
    }
    this.dialog = { name: 'entries', list };
  }

  entries(list: EntryList): Entry[] {
    return this[list];
  }

  /* Jobs */

  async addJob(overwrite: boolean, isStarted: boolean) {
    const project = this.current;
    if (!project) return;
    const id = await api.queueAdd(project.job(overwrite));
    this.jobSources.set(id, { frames: project.file.video.frames, fps: project.fps });
    if (isStarted) {
      await api.queueRun(true);
      this.shownJob = null;
      this.page = 'jobs';
    }
    await this.refresh();
  }

  async runJobs(isRunning: boolean) {
    await api.queueRun(isRunning);
    await this.refresh();
  }

  async removeJob(id: number) {
    await api.queueRemove(id);
    await this.refresh();
  }

  async refresh() {
    const state = await api.queueState();
    this.jobs = state.jobs;
    this.isRunning = state.isRunning;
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
