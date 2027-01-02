/* A file with all that is to be done with it. */
import type { Bars, EncoderId, Fields, FileInfo, Job, TrackInfo } from './api.ts';
import { sizeOfFile } from './api.ts';
import { colorOptions, missing } from './colors.ts';
import {
  type Container,
  type Track,
  actions,
  containerJob,
  keepLanguages,
  newContainer,
  newTrack,
  trackKey,
} from './container.ts';
import {
  type Values,
  type Zone,
  isEightBit,
  passes,
  wantedSize,
  zoneOptions,
} from './encoders.ts';
import {
  type Category,
  type Crop,
  type Filter,
  type ScriptParts,
  finalSize,
  isField,
  kindOf,
  pictureFactor,
  script,
} from './filters.ts';
import { type Hdr, hdrJob, hdrRows } from './hdr.ts';
import { type FilterChoice, type Template, hasSameFilters, hasSameValues } from './presets.ts';
import { bitrateFor, restOf } from './size.ts';
import { type SavedProject, addedFiles, restoreTracks } from './session.ts';
import { targetFor } from './targets.ts';

/** Some frames in a row. Those of cuts stay in the video, zones have their own
    quality. */
export interface Part extends Zone {
  id: number;
}

export type Lane = 'cuts' | 'zones';

export const hasBars = (bars: Bars | null): bars is Bars =>
  !!bars && bars.left + bars.top + bars.right + bars.bottom > 0;

let lastId = 0;
export const newId = () => ++lastId;

export const toFilters = (choices: FilterChoice[]): Filter[] =>
  choices.map((choice) => ({ ...choice, values: { ...choice.values }, id: newId() }));

export const toChoices = (filters: Filter[]): FilterChoice[] =>
  filters.map(({ name, isOn, values }) => ({ name, isOn, values: { ...values } }));

export class Project {
  readonly id = newId();
  /** The job that is changed here. */
  jobId = $state<number | null>(null);
  /** The video file. Tracks that were added from other files are among its own. */
  file = $state.raw() as FileInfo;
  thumbnail = $state('');
  frame = $state(0);
  crop = $state<Crop>({ isOn: false, left: 0, top: 0, right: 0, bottom: 0 });
  /** The black bars, once they are known. */
  bars = $state.raw<Bars | null>(null);
  /** Whether it is interlaced, once that is known. */
  fields = $state.raw<Fields | null>(null);
  /** Those that need whole pictures of the source come first. */
  filters = $state<Filter[]>([]);
  encoder = $state<EncoderId>('av1');
  /** What was chosen. See `used` for the bitrate that a size leads to. */
  values = $state.raw<Values>({});
  /** The profile that the values came from. */
  profile = $state<number | null>(null);
  cuts = $state<Part[]>([]);
  zones = $state<Part[]>([]);
  tracks = $state<Track[]>([]);
  container = $state<Container>(newContainer());
  /** Bytes of the attached files, by their paths. */
  addedSizes = $state.raw<Record<string, number>>({});
  /** Which HDR metadata to keep, if there is any. */
  hdr = $state<Hdr>({ dolbyVision: true, hdr10Plus: true });
  template = $state.raw<Template | null>(null);
  /** What the template has led to here, to see what was changed since. */
  #given = $state.raw<ReturnType<Project['plain']> | null>(null);
  #usualTarget = '';
  /** Whether the crop comes from the template. */
  #isCropGiven = false;
  /** Whether the template still waits for what is found out about the file. */
  #isAdapting = false;
  /** The path of the finished file, without its extension. */
  target = $state('');

  constructor(file: FileInfo, template: Template) {
    this.file = file;
    this.tracks = file.tracks.map(newTrack);
    this.frame = Math.floor(file.video.frames * 0.3);
    this.use(template);
  }

  use(template: Template) {
    const hasOwnTarget = this.target && this.target !== this.#usualTarget;
    this.#usualTarget = targetFor(this.file.path, template.folder, template.ending);
    if (!hasOwnTarget) this.target = this.#usualTarget;
    this.template = template;
    this.filters = toFilters(template.filters);
    this.encoder = template.encoder;
    this.values = { ...template.values };
    this.profile = null;
    this.container.isMp4 = template.isMp4;
    this.container.keepsOrigin = template.keepsOrigin ?? false;
    this.tracks.forEach((track, place) => {
      const info = this.file.tracks[place];
      const fresh = newTrack(info);
      const wanted = info.kind === 'audio' && template.sound;
      const isPossible = wanted && actions(info).includes(wanted.action);
      Object.assign(track, { isKept: fresh.isKept, action: isPossible ? wanted.action : fresh.action });
      if (wanted) track.kbps = wanted.kbps;
    });
    keepLanguages(this.file, this.tracks, template.languages ?? {}, template.withoutSound);
    if (this.#isCropGiven) this.crop = { isOn: false, left: 0, top: 0, right: 0, bottom: 0 };
    this.#isCropGiven = false;
    this.#isAdapting = true;
    this.settle();
    this.adapt();
  }

  /** Does what the template says about things that not every file has, once they are known. */
  adapt() {
    const { template, bars, fields } = this;
    if (!template || !fields || !this.#isAdapting) return;
    this.#isAdapting = false;
    if (template.cropsBars && hasBars(bars) && !this.crop.isOn) {
      this.crop = { isOn: true, ...bars };
      this.#isCropGiven = true;
    }
    if (!template.deinterlaces || !fields.isInterlaced || this.isUsing('Field')) return;
    const isSame = !this.isChanged;
    this.add('QTGMC');
    if (isSame) this.settle();
  }

  /** Counts everything that is set now as what the template says for this file. */
  settle() {
    this.#given = this.plain();
  }

  /** What a template has too, apart from what depends on the tracks. */
  plain() {
    const { encoder, values, container } = this;
    const { isMp4, keepsOrigin } = container;
    return { encoder, values, filters: toChoices(this.filters), isMp4, keepsOrigin };
  }

  /** Whether something else was set since the template was chosen. */
  isChanged = $derived.by(() => {
    const [now, given] = [this.plain(), this.#given];
    if (!given) return true;
    return !(
      now.encoder === given.encoder &&
      now.isMp4 === given.isMp4 &&
      now.keepsOrigin === given.keepsOrigin &&
      hasSameValues(now.values, given.values) &&
      hasSameFilters(now.filters, given.filters)
    );
  });

  /** What `restore` needs. */
  get saved(): SavedProject {
    const { file, frame, encoder, values, profile, target } = this;
    const tracks = this.tracks.map((track, i): [string, Track] => [trackKey(file.tracks[i]), track]);
    const { crop, cuts, zones, container, hdr } = this;
    const others = $state.snapshot({ crop, cuts, zones, container, hdr, tracks });
    const filters = toChoices(this.filters);
    const added = addedFiles(file, 'subtitle');
    const addedSound = addedFiles(file, 'audio');
    const of = { template: this.template?.id ?? null, isChanged: this.isChanged };
    const plain = { path: file.path, frame, encoder, values, profile, target, filters, ...of };
    return { ...plain, added, addedSound, jobId: this.jobId, ...others };
  }

  /** Goes back to what was set before. The tracks of added files have to be there,
      and `measureAdded` has to come after it. */
  restore(saved: SavedProject, template: Template | null) {
    const { crop, encoder, values, profile, container, hdr, target } = saved;
    Object.assign(this, { crop, encoder, values, profile, container, hdr, target });
    this.jobId = saved.jobId ?? null;
    this.filters = toFilters(saved.filters);
    this.cuts = saved.cuts.map((part) => ({ ...part, id: newId() }));
    this.zones = saved.zones.map((part) => ({ ...part, id: newId() }));
    Object.assign(this, restoreTracks(this.file, this.tracks, saved.tracks));
    this.goto(saved.frame);
    // What was found out about the file is in there already.
    this.#isAdapting = false;
    this.#isCropGiven = false;
    this.template = template;
    this.settle();
    if (saved.isChanged !== false && template) {
      const { encoder, values, filters, isMp4, keepsOrigin = false } = template;
      this.#given = { encoder, values, filters, isMp4, keepsOrigin };
    }
  }

  /** Adds tracks from other files, unless they are there already. */
  addTracks(infos: TrackInfo[]) {
    const known = this.file.tracks.map(trackKey);
    const added = infos.filter((info) => !known.includes(trackKey(info)));
    this.file = { ...this.file, tracks: [...this.file.tracks, ...added] };
    this.tracks.push(...added.map(newTrack));
  }

  removeTrack(info: TrackInfo) {
    const place = this.file.tracks.indexOf(info);
    if (place < 0) return;
    this.file = { ...this.file, tracks: this.file.tracks.toSpliced(place, 1) };
    this.tracks.splice(place, 1);
  }

  get last() {
    return this.file.video.frames - 1;
  }

  get fps() {
    const [n, d] = this.file.video.fps;
    return n / d;
  }

  size = $derived.by(() => finalSize(this.file.video, this.crop, this.filters));

  targetFile = $derived(`${this.target}.${this.container.isMp4 ? 'mp4' : 'mkv'}`);

  get #parts(): ScriptParts {
    return {
      path: this.file.path,
      size: this.file.video,
      crop: this.crop,
      filters: this.filters,
      keep: this.cuts.map(({ first, last }) => [first, last]),
      isTopFirst: this.fields?.isTopFirst ?? null,
    };
  }

  script = $derived(script(this.#parts));
  previewScript = $derived(script(this.#parts, true));

  /** How many pictures the filters make out of each one. Parts and places on
      the timeline always count those of the source. */
  factor = $derived.by(() => pictureFactor(this.filters));

  /** Frames per second of the finished video, as a fraction. */
  get outputFps(): [number, number] {
    const [n, d] = this.file.video.fps;
    return [n * this.factor, d];
  }

  /** Whether nothing is done about the two fields in each picture. */
  isCombed = $derived.by(() => !!this.fields?.isInterlaced && !this.isUsing('Field'));

  /** The number of frames of the source that stay. */
  kept = $derived.by(() => {
    const kept = this.cuts.reduce((sum, { first, last }) => sum + last - first + 1, 0);
    return kept || this.file.video.frames;
  });

  /** The options for each time that the encoder runs. */
  passes = $derived.by(() => {
    const zones = this.encoder === 'av1' ? zoneOptions(this.zones, this.#parts.keep, this.factor) : [];
    return passes(this.encoder, this.used).map((options) => [...options, ...zones]);
  });

  /** What the encoder is told about the colors, unless the values have it. */
  colors = $derived.by(() => colorOptions(this.file, this.encoder, this.isUsing('Color')));

  /** What each pass gets on top of that when the job runs. */
  automatic = $derived.by(() => {
    const files: [string, string][] = [];
    if (this.encoder === 'av1') {
      const { dolbyVision, hdr10Plus } = hdrJob(this.hdrRows, this.hdr, this.crop);
      if (dolbyVision) files.push(['--dolby-vision', 'rpu.bin']);
      if (hdr10Plus) files.push(['--hdr10plus', 'hdr10plus.json']);
    }
    return this.passes.map((options) => [...missing(this.colors, options), ...files]);
  });

  /** What the finished file has in it besides the video. */
  rest = $derived.by(() => {
    const length = { kept: this.kept, frames: this.file.video.frames, fps: this.fps, factor: this.factor };
    return restOf(this.file, this.tracks, this.container, this.addedSizes, length);
  });

  /** Seconds of the finished file. */
  get seconds() {
    return this.kept / this.fps;
  }

  /** The values for the encoder. If a size is wanted, the bitrate follows
      everything that changes the length or the rest of the file. */
  used = $derived.by((): Values => {
    const size = wantedSize(this.encoder, this.values);
    if (size === null) return this.values;
    return { ...this.values, bitrate: bitrateFor(size, this.rest, this.seconds) };
  });

  /** Asks for the sizes of attached files that are not known yet. */
  async measureAdded() {
    const unknown = this.container.added.filter((path) => !(path in this.addedSizes));
    const sizes = await Promise.all(
      unknown.map(async (path) => [path, (await sizeOfFile(path)) ?? 0] as const),
    );
    this.addedSizes = { ...this.addedSizes, ...Object.fromEntries(sizes) };
  }

  isUsing(category: Category): boolean {
    return this.filters.some((filter) => filter.isOn && kindOf(filter).category === category);
  }

  /** Whether the finished video needs an HDR display. */
  get isHdr() {
    return this.file.video.isHdr && !this.isUsing('Color');
  }

  hdrRows = $derived.by(() =>
    hdrRows(this.file, {
      encoder: this.encoder,
      isEightBit: isEightBit(this.encoder, this.values),
      isToneMapped: this.isUsing('Color'),
    }),
  );

  /** Adds a filter. One of its kind that is switched off makes room for it. */
  add(name: string) {
    const { category } = kindOf({ name });
    const filter: Filter = { id: newId(), name, isOn: true, values: {} };
    if (isField(filter)) {
      // Once is enough.
      this.filters = [filter, ...this.filters.filter((other) => !isField(other))];
      return filter.id;
    }
    const place = this.filters.findIndex(
      (other) => !other.isOn && kindOf(other).category === category,
    );
    if (place < 0) this.filters.push(filter);
    else this.filters[place] = filter;
    return filter.id;
  }

  goto(frame: number) {
    this.frame = Math.min(this.last, Math.max(0, Math.round(frame)));
  }

  /** Inside a part, moves its start or end. Outside, makes a new one that goes
      as far as its neighbor. Returns the part. */
  mark(lane: Lane, side: 'first' | 'last', quality: number): number | null {
    const parts = this[lane];
    const { frame } = this;
    const here = parts.find((part) => part.first <= frame && frame <= part.last);
    if (here) {
      here[side] = frame;
      return here.id;
    }
    const next = parts.find((part) => part.first > frame);
    const before = parts.findLast((part) => part.last < frame);
    const part: Part = {
      id: newId(),
      first: side === 'first' ? frame : before ? before.last + 1 : 0,
      last: side === 'last' ? frame : next ? next.first - 1 : this.last,
    };
    if (lane === 'zones') part.quality = quality;
    this[lane] = [...parts, part].sort((a, b) => a.first - b.first);
    return part.id;
  }

  /** Moves one end of a part, up to its neighbors. */
  move(lane: Lane, id: number, side: 'first' | 'last', frame: number) {
    const parts = this[lane];
    const place = parts.findIndex((part) => part.id === id);
    const part = parts[place];
    if (!part) return;
    const lowest = side === 'last' ? part.first : (parts[place - 1]?.last ?? -1) + 1;
    const highest = side === 'first' ? part.last : (parts[place + 1]?.first ?? this.last + 1) - 1;
    part[side] = Math.min(highest, Math.max(lowest, frame));
    this.frame = part[side];
  }

  removePart(id: number) {
    this.cuts = this.cuts.filter((part) => part.id !== id);
    this.zones = this.zones.filter((part) => part.id !== id);
  }

  job(overwrite: boolean): Job {
    const { file } = this;
    return {
      source: file.path,
      target: this.targetFile,
      overwrite,
      script: this.script,
      keep: this.#parts.keep,
      encoder: this.encoder,
      passes: this.passes,
      hdr: hdrJob(this.hdrRows, this.hdr, this.crop),
      ...containerJob(file, $state.snapshot(this.container), $state.snapshot(this.tracks)),
    };
  }
}
