/* Some videos that are added at once, with one template. */
import { fitsMp4, isLanguage, languageNames } from './container.ts';
import { isEightBit, lacksBitrate, wantedSize, withTenBits } from './encoders.ts';
import { MEGABYTE } from './format.ts';
import type { Opening } from './opening.svelte.ts';
import type { Template } from './presets.ts';
import { type Project, hasBars } from './project.svelte.ts';
import { ENDING, filesOf, findResults, isSamePath, targetFor } from './targets.ts';

/** What to do with a video whose finished file is there already. */
export type WhenThere = 'skip' | 'replace';

/** One video. */
export class Row {
  isOn = $state(true);
  /** Once it is read. */
  project = $state.raw<Project | null>(null);
  /** Whether the finished file is there already. */
  isThere = $state(false);
  /** Whether it is a job now, or open. */
  isUsed = $state(false);

  readonly opening: Opening;
  readonly #batch: Batch;

  constructor(batch: Batch, opening: Opening) {
    this.#batch = batch;
    this.opening = opening;
  }

  /** The files with sound or subtitles that come with it. */
  extras = $derived.by(() => this.#batch.filesFor(this.opening.path));

  /** Whether anything about it can still change by itself. */
  isOpen = $derived.by(() => this.isOn && !this.isUsed && this.opening.phase !== 'failed');

  /** Why no job can be made. */
  problem = $derived.by((): string => {
    const { project, opening } = this;
    if (opening.phase === 'failed') return opening.error;
    if (!project) return '';
    const { encoder, used, values, rest, targetFile } = project;
    if (lacksBitrate(encoder, used)) return 'No bitrate is set';
    const wanted = wantedSize(encoder, values);
    if (wanted !== null && rest.bytes >= wanted * MEGABYTE) {
      return `Sound and subtitles alone are larger than ${wanted} MB`;
    }
    const isTarget = (path?: string) => path !== undefined && isSamePath(path, targetFile);
    if (isTarget(opening.path)) return 'The new file would replace this one';
    const others = this.#batch.rows.filter((row) => row !== this && row.isOn);
    if (others.some((row) => isTarget(row.opening.path))) return 'The new file would replace another video here';
    const before = others.filter((row) => this.#batch.isAfter(this, row));
    if (before.some((row) => isTarget(row.project?.targetFile))) return 'Another video here makes the same file';
    return this.#batch.isTaken(targetFile) ? 'A job makes this file already' : '';
  });

  isSkipped = $derived.by(() => this.isThere && this.#batch.whenThere === 'skip');

  /** What is different here from what the template says for all. */
  notes = $derived.by((): string[] => {
    const { project } = this;
    if (!project) return [];
    const { file, tracks, bars, crop, fields } = project;
    const { template } = this.#batch;
    const notes: string[] = [];
    for (const kind of ['audio', 'subtitle'] as const) {
      const wanted = template?.languages?.[kind];
      if (!wanted?.length) continue;
      const mine = tracks.filter((_, place) => file.tracks[place].kind === kind);
      const missing = wanted.filter((code) => !mine.some(({ language }) => isLanguage(code, language)));
      if (!missing.length) continue;
      if (kind === 'subtitle') {
        notes.push(`No ${languageNames(missing, 'or')} subtitles`);
      } else if (missing.length === wanted.length) {
        const kept = mine.filter(({ isKept }) => isKept).length;
        const result = !kept ? 'no sound kept' : kept < mine.length ? 'first sound kept' : 'all sound kept';
        notes.push(mine.length ? `No ${languageNames(missing, 'or')}, ${result}` : 'No sound');
      }
    }
    if (hasBars(bars)) notes.push(crop.isOn ? 'Black bars cropped' : 'Black bars stay');
    if (fields?.isInterlaced) notes.push(project.isCombed ? 'Interlaced' : 'Deinterlaced');
    if (project.isHdr) notes.push('HDR');
    if (template?.isMp4 && !project.container.isMp4) notes.push('MKV, because of its tracks');
    return notes;
  });
}

export class Batch {
  rows = $state.raw<Row[]>([]);
  /** None if each file keeps what was set for it. */
  template = $state.raw<Template | null>(null);
  folder = $state('');
  ending = $state('');
  whenThere = $state<WhenThere>('skip');
  /** What the files become. Unknown until the user has said so. */
  goal = $state<'jobs' | 'edit' | null>(null);
  /** Whether the files were open before. */
  readonly wereOpen: boolean;
  /** Names of videos that did not become jobs, and why. */
  readonly left: [name: string, reason: string][] = [];
  /** Whether one of the files is being read. */
  isReading = false;
  /** The checks of the files, one after the other. */
  checks: Promise<void> = Promise.resolve();
  /** The same for making jobs of them. */
  uses: Promise<void> = Promise.resolve();
  /** Whether a job that has not ended makes a file. */
  readonly isTaken: (path: string) => boolean;
  /** Sound and subtitles that came along. */
  #others = $state.raw<string[]>([]);
  /** Whether the user has chosen another folder or name than the template. */
  #hasOwnTarget = false;

  constructor(template: Template | null, isTaken: (path: string) => boolean) {
    this.wereOpen = template === null;
    this.isTaken = isTaken;
    if (template) this.choose(template);
  }

  add(openings: Opening[], others: string[] = []) {
    const isNew = ({ path }: Opening) => !this.rows.some(({ opening }) => isSamePath(opening.path, path));
    const added = openings.filter(isNew).map((opening) => new Row(this, opening));
    this.rows = [...this.rows, ...added];
    this.#others = [...new Set([...this.#others, ...others])];
    const results = findResults(this.#videos, this.ending || ENDING);
    for (const row of added) row.isOn = !results.includes(row.opening.path);
    return added;
  }

  get #videos() {
    return this.rows.map(({ opening }) => opening.path);
  }

  filesFor(path: string): string[] {
    return filesOf(path, this.#videos, this.#others);
  }

  /** How many files fit none of the videos. */
  unmatched = $derived.by(
    () => this.#others.filter((path) => !this.rows.some(({ extras }) => extras.includes(path))).length,
  );

  isAfter(row: Row, other: Row): boolean {
    return this.rows.indexOf(row) > this.rows.indexOf(other);
  }

  choose(template: Template | null) {
    if (template?.id !== this.template?.id) this.#hasOwnTarget = false;
    this.template = template;
    if (!template) return;
    if (!this.#hasOwnTarget) {
      this.folder = template.folder ?? '';
      this.ending = template.ending ?? ENDING;
    }
    for (const { project } of this.rows) if (project) this.apply(project);
  }

  /** Sets everything in a file as the template says. */
  apply(project: Project) {
    const { template } = this;
    if (!template) return;
    project.use(template);
    this.#direct(project);
    const { encoder, values, container, file, tracks } = project;
    if (project.isHdr && isEightBit(encoder, values)) project.values = withTenBits(encoder, values);
    const fits = tracks.every((track, place) => !track.isKept || fitsMp4(track, file.tracks[place]));
    if (!fits) container.isMp4 = false;
    project.settle();
  }

  #direct(project: Project) {
    project.target = targetFor(project.file.path, this.folder, this.ending);
  }

  setTarget(folder: string, ending: string) {
    this.#hasOwnTarget = true;
    Object.assign(this, { folder, ending });
    for (const { project } of this.rows) if (project) this.#direct(project);
  }

  /** Those that become jobs, as far as that is known. */
  chosen = $derived.by(() =>
    this.rows.filter(({ isOn, problem, isSkipped }) => isOn && !problem && !isSkipped),
  );
  /** How many are read, or cannot be. */
  read = $derived.by(
    () => this.rows.filter(({ isOn, project, opening }) => !isOn || project || opening.phase === 'failed').length,
  );
  /** Whether finished files are there already. */
  hasThere = $derived.by(() => this.rows.some(({ isOn, isThere }) => isOn && isThere));
  isOver = $derived.by(() => !this.rows.some(({ isOpen }) => isOpen));
}
