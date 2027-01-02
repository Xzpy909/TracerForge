/* What the program offers at the first start. All of it can be changed. */
import type { EncoderId } from './api.ts';
import type { Action, Languages } from './container.ts';
import { type Values, summary } from './encoders.ts';

/** An entry in a menu that people can edit. */
export interface Entry {
  id: number;
  /** The submenu, or empty. */
  group: string;
  name: string;
}

export interface Profile extends Entry {
  encoder: EncoderId;
  values: Values;
}

export interface FilterChoice {
  name: string;
  isOn: boolean;
  values: Record<string, number>;
}

export interface FilterPreset extends Entry {
  filters: FilterChoice[];
}

export interface Template extends Entry {
  filters: FilterChoice[];
  encoder: EncoderId;
  values: Values;
  isMp4: boolean;
  keepsOrigin?: boolean;
  languages?: Languages;
  /** What happens to a video that has no sound in those languages. */
  withoutSound?: 'all' | 'first' | 'none';
  /** What becomes of the sound. If not given, sound without loss becomes Opus. */
  sound?: { action: Action; kbps: number };
  /** Whether to cut off black bars, and to deinterlace, where a file needs it. */
  cropsBars?: boolean;
  deinterlaces?: boolean;
  /** Where the files go. Next to the source if this is empty. */
  folder?: string;
  /** What is added to the name of the source. */
  ending?: string;
}

export const ENDING = ' encoded';

/** What a template does, in two short lines: the video, and the tracks. */
export function describe({ encoder, values, filters, languages = {} }: Template): [string, string] {
  const codes = (list: string[] | undefined, what: string) =>
    list ? [list.length ? `${list.join(' + ')} ${what}` : `no ${what}`] : [];
  const used = filters.filter(({ isOn }) => isOn).map(({ name }) => name);
  return [
    [summary({ encoder, values }), ...used].join(' · '),
    [...codes(languages.audio, 'sound'), ...codes(languages.subtitle, 'subtitles')].join(', ') ||
      'All sound and subtitles',
  ];
}

const sorted = (values: object) => JSON.stringify(Object.entries(values).sort());

export const hasSameValues = (a: object, b: object) => sorted(a) === sorted(b);

export function hasSameFilters(a: FilterChoice[], b: FilterChoice[]): boolean {
  const isSame = (one: FilterChoice, other: FilterChoice) =>
    one.name === other.name && one.isOn === other.isOn && hasSameValues(one.values, other.values);
  return a.length === b.length && a.every((filter, place) => isSame(filter, b[place]));
}

const use = (name: string, isOn = true, values = {}): FilterChoice => ({ name, isOn, values });

const START = [use('SMDegrain', false), use('Lanczos', false)];

export function firstProfiles(): Profile[] {
  const list: [string, string, EncoderId, Values][] = [
    ['AV1', 'HD', 'av1', {}],
    ['AV1', 'Anime', 'av1', { quant: 90, grain: 10 }],
    ['AV1', 'Grainy anime', 'av1', { quant: 90, grain: 50 }],
    ['AV1', 'Archival', 'av1', { quant: 40, speed: 1 }],
    ['AV1', 'Two pass', 'av1', { mode: 1 }],
    ['AV1', 'Quick test', 'av1', { speed: 6 }],
    ['x265', 'Default', 'x265', {}],
    ['x265', 'Animation', 'x265', { quant: 18, preset: 6, tune: 6 }],
    ['x265', 'Two pass', 'x265', { mode: 3, preset: 6 }],
    ['x264', 'Default', 'x264', {}],
    ['x264', 'Animation', 'x264', { quant: 18, preset: 7, tune: 2 }],
  ];
  return list.map(([group, name, encoder, values], id) => ({ id, group, name, encoder, values }));
}

export function firstFilterPresets(): FilterPreset[] {
  const list: [string, string, FilterChoice[]][] = [
    ['', 'Default', START],
    ['Anime', 'Light denoise', [use('SMDegrain', true, { thsad: 200 })]],
    ['Anime', 'Clean lines', [use('SMDegrain'), use('Antialiasing'), use('CAS')]],
    ['DVD and TV', 'Deinterlace', [use('QTGMC')]],
    ['DVD and TV', 'Deinterlace, same frame rate', [use('QTGMC', true, { rate: 1 })]],
    ['Film', 'Degrain', [use('TemporalDegrain2')]],
    ['Film', 'HDR to SDR', [use('placebo')]],
    ['Film', 'HDR to SDR, 1080p', [use('placebo'), use('Spline36', true, { width: 1920 })]],
  ];
  return list.map(([group, name, filters], id) => ({ id, group, name, filters }));
}

export function firstTemplates(): Template[] {
  const list: [string, EncoderId, Values][] = [
    ['AV1', 'av1', {}],
    ['x265', 'x265', {}],
    ['x264', 'x264', {}],
  ];
  return list.map(([name, encoder, values], id) => ({
    id,
    group: '',
    name,
    encoder,
    values,
    filters: START,
    isMp4: false,
  }));
}
