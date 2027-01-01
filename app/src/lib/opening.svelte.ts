/* A file on its way into the window: which step it is at, and what is known so far. */
import type { Opened, OpeningNews } from './api.ts';
import { baseName } from './format.ts';

export type Phase =
  | 'waiting'
  | 'contents'
  | 'frames'
  | 'hdr'
  | 'picture'
  | 'checks'
  | 'done'
  | 'failed';

const ORDER: Phase[] = ['waiting', 'contents', 'frames', 'hdr', 'picture', 'checks', 'done'];

/** How much of the past the speed is from, in milliseconds. */
const SPAN = 4000;

export class Opening {
  readonly name: string;
  readonly path: string;
  phase = $state<Phase>('waiting');
  /** In bytes, once it is known. */
  size = $state(0);
  contents = $state.raw<Opened | null>(null);
  /** Bytes that were read to find the frames. */
  read = $state(0);
  frames = $state(0);
  /** How far into the video that is, in seconds. */
  time = $state(0);
  /** Places that could not be read. */
  damaged = $state(0);
  /** Whether the frames were known from the last time, or from a table in the file. */
  known = $state<'before' | 'table' | null>(null);
  damage = $derived(
    this.damaged ? `${this.damaged} damaged ${this.damaged === 1 ? 'place' : 'places'} left out` : '',
  );
  hdr = $state<string[]>([]);
  /** How many of the places in the video were looked at. */
  checked = $state(0);
  places = $state(0);
  error = $state('');
  /** The step that failed. */
  failedAt = $state<Phase | null>(null);
  /** Bytes per second. */
  speed = $state(0);
  #past: [number, number][] = [];

  /** The part of the file that was read, from 0 to 1. */
  done = $derived(this.size ? Math.min(1, this.read / this.size) : 0);
  secondsLeft = $derived(this.speed ? (this.size - this.read) / this.speed : NaN);
  /** Whether nobody can work with it yet. */
  isReading = $derived(['contents', 'frames', 'hdr', 'picture'].includes(this.phase));
  isPending = $derived(this.isReading || this.phase === 'waiting');

  constructor(path: string) {
    this.path = path;
    this.name = baseName(path);
  }

  /** Whether a step is behind it. */
  isPast(phase: Phase): boolean {
    return ORDER.indexOf(this.failedAt ?? this.phase) > ORDER.indexOf(phase);
  }

  hear({ phase, ...news }: OpeningNews) {
    if (phase) this.phase = phase;
    Object.assign(this, news);
    if (news.read === undefined) return;
    const now = performance.now();
    this.#past.push([now, news.read]);
    while (this.#past.length > 2 && now - this.#past[0][0] > SPAN) this.#past.shift();
    const [before, read] = this.#past[0];
    if (now - before > 500) this.speed = ((news.read - read) / (now - before)) * 1000;
  }

  fail(error: string) {
    this.failedAt = this.phase;
    this.phase = 'failed';
    this.error = error;
  }
}
