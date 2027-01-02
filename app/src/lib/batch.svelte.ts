/* Some files that are added at once, with one template. */
import { fitsMp4, languageNames } from './container.ts';
import { isEightBit, wantedSize, withTenBits } from './encoders.ts';
import { MEGABYTE, baseName } from './format.ts';
import type { Opening } from './opening.svelte.ts';
import type { Template } from './presets.ts';
import { type Project, hasBars } from './project.svelte.ts';

export type WhenThere = 'skip' | 'replace';

const stemOf = (path: string) => path.replace(/\.[^.\\/]+$/, '').toLowerCase();

export class Row {
  isOn = $state(true);
  /** Once it is read. */
  project = $state.raw<Project | null>(null);
  /** Whether the finished file is there already. */
  isThere = $state(false);
  isAdded = $state(false);
  isSkipped = $derived.by(() => this.isThere && this.batch.whenThere === 'skip');

  readonly opening: Opening;
  readonly batch: Batch;
  /** How many files with sound or subtitles come with it. */
  readonly extras: number;

  constructor(batch: Batch, opening: Opening) {
    this.batch = batch;
    this.opening = opening;
    this.extras = batch.filesFor(opening.path).length;
  }

  /** Why no job can be made. */
  problem = $derived.by((): string => {
    const { project, opening } = this;
    if (opening.phase === 'failed') return opening.error;
    if (!project) return '';
    const wanted = wantedSize(project.encoder, project.values);
    if (wanted !== null && project.rest.bytes >= wanted * MEGABYTE) return `Sound alone is over ${wanted} MB`;
    return '';
  });

  /** What is different here from what the template says for all. */
  notes = $derived.by((): string[] => {
    const { project } = this;
    if (!project) return [];
    const { file, tracks, bars, crop, fields } = project;
    const template = this.batch.template;
    const notes: string[] = [];
    for (const kind of ['audio', 'subtitle'] as const) {
      const wanted = template?.languages?.[kind];
      if (!wanted?.length) continue;
      const mine = tracks.filter((_, place) => file.tracks[place].kind === kind);
      const missing = wanted.filter((code) => !mine.some(({ language }) => language === code));
      if (kind === 'audio' && missing.length === wanted.length && mine.length) {
        const kept = mine.filter(({ isKept }) => isKept).length;
        const what = !kept ? 'no sound kept' : kept < mine.length ? 'first sound kept' : 'all sound kept';
        notes.push(`No ${languageNames(missing, 'or')}, ${what}`);
      } else if (kind === 'subtitle' && missing.length) {
        notes.push(`No ${languageNames(missing, 'or')} subtitles`);
      }
    }
    if (hasBars(bars)) notes.push(crop.isOn ? 'Black bars cropped' : 'Black bars stay');
    if (fields?.isInterlaced) notes.push(project.isCombed ? 'Interlaced' : 'Deinterlaced');
    if (project.isHdr) notes.push('HDR');
    if (!this.batch.template?.isMp4 || project.container.isMp4) return notes;
    return [...notes, 'MKV, because of its tracks'];
  });
}

export class Batch {
  /** None if each file keeps what was set for it. */
  template = $state.raw<Template | null>(null);
  folder = $state('');
  ending = $state('');
  whenThere = $state<WhenThere>('skip');
  isConfirmed = $state(false);
  isStarted = false;
  isReading = false;
  /** Whether the files are opened to be edited, and not made into jobs. */
  opensFiles = false;
  readonly rows: Row[];
  /** Whether the files were open before. */
  readonly isOpen: boolean;
  readonly #others: string[];
  readonly #paths: string[];

  constructor(openings: Opening[], template: Template | null, others: string[]) {
    this.#others = others;
    this.#paths = openings.map(({ path }) => path);
    this.isOpen = template === null;
    this.rows = openings.map((opening) => new Row(this, opening));
    if (template) this.choose(template);
  }

  /** The sound and subtitles whose names begin like that of a video. */
  filesFor(path: string): string[] {
    const own = (other: string) =>
      this.#paths
        .filter((video) => stemOf(baseName(other)).startsWith(stemOf(baseName(video))))
        .sort((a, b) => b.length - a.length)[0];
    return this.#others.filter((other) => own(other) === path);
  }

  choose(template: Template | null) {
    this.template = template;
    if (!template) return;
    this.folder = template.folder ?? '';
    this.ending = template.ending ?? ' encoded';
    for (const { project } of this.rows) if (project) this.apply(project);
  }

  apply(project: Project) {
    const { template } = this;
    if (!template) return;
    project.use(template);
    project.target = project.targetFor(this.folder, this.ending);
    const { encoder, values, container, file, tracks } = project;
    if (project.isHdr && isEightBit(encoder, values)) project.values = withTenBits(encoder, values);
    const fits = tracks.every((track, place) => !track.isKept || fitsMp4(track, file.tracks[place]));
    if (!fits) container.isMp4 = false;
  }

  setTarget(folder: string, ending: string) {
    Object.assign(this, { folder, ending });
    for (const { project } of this.rows) if (project) project.target = project.targetFor(folder, ending);
  }

  /** Those that become jobs, as far as that is known. */
  chosen = $derived.by(() =>
    this.rows.filter(({ isOn, problem, isSkipped }) => isOn && !problem && !isSkipped),
  );
  read = $derived.by(() => this.rows.filter(({ project, opening }) => project || opening.phase === 'failed').length);
  /** Whose finished files are there already. */
  there = $derived.by(() => this.rows.filter(({ isOn, isThere }) => isOn && isThere));
}
