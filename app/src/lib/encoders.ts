/* The settings of the encoders, and the command lines they make. */
import type { EncoderId } from './api.ts';
import data from './encoders.json' with { type: 'json' };

export type Value = number | boolean | string;
/** Only what differs from the defaults. With a `size`, in megabytes, the finished
    file is to get that large, and the bitrate depends on the file. */
export type Values = Record<string, Value>;

export interface Option {
  key: string;
  type: 'choice' | 'number' | 'switch' | 'text';
  label: string;
  /** How it is written on the command line. */
  option: string;
  /** The same for a switch that is off. */
  off?: string;
  choices?: string[];
  /** What to write for each choice, if not its name. */
  values?: string[];
  /** Whether a choice is written as its number. */
  isNumbered?: boolean;
  /** Smallest, largest and step. */
  range?: number[];
  /** The part of the range that a slider covers. */
  slider?: number[];
  initial?: Value;
  /** A better value to begin with than that of the encoder. */
  start?: Value;
  /** Shown only while another option has one of these choices. */
  onlyIf?: [string, number[]];
}

interface Encoder {
  categories: { name: string; options: Option[] }[];
  /** Defaults, as changed by presets and tunes. */
  base: Values;
  presets: Record<string, Values>;
  tunes: Record<string, Values>;
}

/** A choice that comes from the source unless the user picks another one. */
const automatic = (key: string, label: string, option: string, choices: [string, string][]): Option => ({
  key,
  type: 'choice',
  label,
  option,
  choices: ['Automatic', ...choices.map(([name]) => name)],
  values: ['', ...choices.map(([, value]) => value)],
  initial: 0,
});

const AV1: Encoder = {
  categories: [
    {
      name: 'Picture',
      options: [
        { key: 'mode', type: 'choice', label: 'Mode', option: '', choices: ['Quality', 'Two Pass'], initial: 0 },
        {
          key: 'quant',
          type: 'number',
          label: 'Quality',
          option: '--quantizer',
          range: [1, 255, 1],
          initial: 100,
          onlyIf: ['mode', [0]],
        },
        {
          key: 'bitrate',
          type: 'number',
          label: 'Bitrate',
          option: '--bitrate',
          range: [1, 1000000, 100],
          initial: 2000,
          onlyIf: ['mode', [1]],
        },
        { key: 'speed', type: 'number', label: 'Speed', option: '--speed', range: [0, 10, 1], initial: 2 },
        { key: 'grain', type: 'number', label: 'Film grain', option: '--grain', range: [0, 100, 1], initial: 0 },
        {
          key: 'depth',
          type: 'choice',
          label: 'Bit depth',
          option: '--bits',
          choices: ['Automatic', '8', '10', '12'],
          initial: 0,
        },
        {
          key: 'screen',
          type: 'choice',
          label: 'Screen content',
          option: '--screen',
          choices: ['Automatic', 'On', 'Off'],
          initial: 0,
        },
      ],
    },
    {
      name: 'Color',
      options: [
        automatic('primaries', 'Primaries', '--primaries', [
          ['BT.709', 'bt709'],
          ['BT.2020', 'bt2020'],
          ['Display P3', 'smpte432'],
          ['DCI-P3', 'smpte431'],
          ['BT.601 NTSC', 'smpte170m'],
          ['BT.601 PAL', 'bt470bg'],
          ['BT.470 M', 'bt470m'],
          ['SMPTE 240M', 'smpte240m'],
          ['Film', 'film'],
          ['XYZ', 'smpte428'],
          ['EBU 3213', 'ebu3213'],
          ['Unknown', 'unknown'],
        ]),
        automatic('transfer', 'Transfer', '--transfer', [
          ['BT.709', 'bt709'],
          ['PQ', 'pq'],
          ['HLG', 'hlg'],
          ['sRGB', 'srgb'],
          ['BT.2020, 10 bits', 'bt2020-10'],
          ['BT.2020, 12 bits', 'bt2020-12'],
          ['BT.601', 'smpte170m'],
          ['Gamma 2.2', 'gamma22'],
          ['Gamma 2.8', 'gamma28'],
          ['SMPTE 240M', 'smpte240m'],
          ['Linear', 'linear'],
          ['SMPTE 428', 'smpte428'],
          ['Unknown', 'unknown'],
        ]),
        automatic('matrix', 'Matrix', '--matrix', [
          ['BT.709', 'bt709'],
          ['BT.2020 NC', 'bt2020nc'],
          ['BT.2020 C', 'bt2020c'],
          ['ICtCp', 'ictcp'],
          ['BT.601 NTSC', 'smpte170m'],
          ['BT.601 PAL', 'bt470bg'],
          ['FCC', 'fcc'],
          ['SMPTE 240M', 'smpte240m'],
          ['SMPTE 2085', 'smpte2085'],
          ['YCgCo', 'ycgco'],
          ['Unknown', 'unknown'],
        ]),
        automatic('range', 'Range', '--range', [['Limited', 'limited'], ['Full', 'full']]),
        automatic('chroma', 'Chroma position', '--chroma', [['Left', 'left'], ['Top left', 'topleft']]),
      ],
    },
    {
      name: 'HDR metadata',
      options: [
        { key: 'display', type: 'text', label: 'Mastering display', option: '--master-display' },
        { key: 'light', type: 'text', label: 'MaxCLL, MaxFALL', option: '--max-cll' },
      ],
    },
  ],
  base: {},
  presets: {},
  tunes: {},
};

export const ENCODERS: Record<EncoderId, Encoder> = {
  av1: AV1,
  x264: data.x264 as unknown as Encoder,
  x265: data.x265 as unknown as Encoder,
};

export const ENCODER_NAMES: Record<EncoderId, string> = {
  av1: 'av1-tracer',
  x264: 'x264',
  x265: 'x265',
};

/** The options that the main window shows. */
const MAIN: Record<EncoderId, string[]> = {
  av1: ['mode', 'quant', 'bitrate', 'speed', 'grain', 'depth'],
  x264: ['mode', 'quant', 'bitrate', 'preset', 'tune', 'aqmode'],
  x265: ['mode', 'quant', 'bitrate', 'preset', 'tune', 'aqmode', 'outputdepth'],
};

/* Written even if unchanged, since programs may be built with another default. */
const ALWAYS = ['--output-depth', '--quantizer', '--bitrate', '--speed'];

/* Written together with others or in their own way. */
const SPECIAL = ['mode', 'quant', 'bitrate', 'deblock', 'deblocka', 'deblockb', 'psytrellis'];

export function allOptions(encoder: EncoderId): Option[] {
  return ENCODERS[encoder].categories.flatMap((category) => category.options);
}

const BY_KEY = Object.fromEntries(
  (Object.keys(ENCODERS) as EncoderId[]).map((encoder) => [
    encoder,
    new Map(allOptions(encoder).map((option) => [option.key, option])),
  ]),
) as Record<EncoderId, Map<string, Option>>;

export function findOption(encoder: EncoderId, key: string): Option {
  const option = BY_KEY[encoder].get(key);
  if (!option) throw new Error(`${encoder} has no option ${key}`);
  return option;
}

export function mainOptions(encoder: EncoderId): Option[] {
  const options = MAIN[encoder].map((key) => findOption(encoder, key));
  // The whole range of bitrates is no use on a slider.
  const range = encoder === 'av1' ? [100, 10000, 50] : [500, 20000, 100];
  return options.map((option) => (option.key === 'bitrate' ? { ...option, slider: range } : option));
}

/** What the encoder does if nothing is said. Depends on preset and tune. */
export function defaultOf(encoder: EncoderId, values: Values, option: Option): Value {
  const { base, presets, tunes } = ENCODERS[encoder];
  if (encoder !== 'av1' && option.key !== 'preset' && option.key !== 'tune') {
    const chosen = (key: string) => String(values[key] ?? findOption(encoder, key).initial ?? 0);
    for (const layer of [tunes[chosen('tune')], presets[chosen('preset')], base]) {
      if (layer && option.key in layer) return layer[option.key];
    }
  }
  if (option.initial !== undefined) return option.initial;
  if (option.type === 'switch') return false;
  if (option.type === 'text') return '';
  return option.type === 'number' ? Math.max(0, option.range?.[0] ?? 0) : 0;
}

export function valueOf(encoder: EncoderId, values: Values, option: Option): Value {
  return values[option.key] ?? option.start ?? defaultOf(encoder, values, option);
}

export function isVisible(encoder: EncoderId, values: Values, option: Option): boolean {
  if (!option.onlyIf) return true;
  const [key, choices] = option.onlyIf;
  return choices.includes(Number(valueOf(encoder, values, findOption(encoder, key))));
}

export function isChanged(encoder: EncoderId, values: Values, option: Option): boolean {
  const value = valueOf(encoder, values, option);
  return (
    isVisible(encoder, values, option) &&
    String(value) !== String(defaultOf(encoder, values, option))
  );
}

/** The megabytes that the finished file is to have, or null if something else decides. */
export function wantedSize(encoder: EncoderId, values: Values): number | null {
  const isUsed = isVisible(encoder, values, findOption(encoder, 'bitrate'));
  return isUsed && values.size ? Number(values.size) : null;
}

/** Sets the size. The bitrate that was there is no longer wanted. */
export function withSize({ bitrate: _, ...others }: Values, size: number): Values {
  return { ...others, size };
}

/** Sets a value, or forgets it if it is what comes without it. A bitrate takes the
    place of a size. */
export function withValue(
  encoder: EncoderId,
  values: Values,
  option: Option,
  value: Value,
): Values {
  const { [option.key]: _, ...others } = values;
  if (option.key === 'bitrate') delete others.size;
  const plain = option.start ?? defaultOf(encoder, others, option);
  return String(value) === String(plain) ? others : { ...others, [option.key]: value };
}

/** A value as it is on the command line. */
export function written(option: Option, value: Value): string {
  if (option.type !== 'choice') return String(value);
  const number = Number(value);
  if (option.values) return option.values[number];
  if (option.isNumbered) return String(number);
  return (option.choices?.[number] ?? '').toLowerCase().replaceAll(' ', '');
}

/** Splits what the user wrote, with quotes around parts that have spaces. */
export function words(text: string): string[] {
  const parts = text.match(/(?:[^\s"]|"[^"]*")+/g) ?? [];
  return parts.map((part) => part.replaceAll('"', ''));
}

/** The number of times that the encoder has to run, with the options of each. */
export function passes(encoder: EncoderId, values: Values): string[][] {
  const value = (key: string) => valueOf(encoder, values, findOption(encoder, key));
  const changed = (key: string) => isChanged(encoder, values, findOption(encoder, key));
  const special = encoder === 'av1' ? [] : SPECIAL;
  const result: string[] = [];
  const partitions: string[] = [];
  let hasPartitions = false;
  for (const option of allOptions(encoder)) {
    if (special.includes(option.key) || (encoder === 'x264' && option.key === 'psyrd')) continue;
    const current = valueOf(encoder, values, option);
    const isNew = isChanged(encoder, values, option);
    if (option.option === '--partitions') {
      if (current) partitions.push(option.label);
      hasPartitions ||= isNew;
    } else if (!isNew && !(ALWAYS.includes(option.option) && isVisible(encoder, values, option))) {
      continue;
    } else if (option.key === 'custom') {
      result.push(...words(String(current)));
    } else if (option.type === 'switch') {
      const name = current ? option.option : option.off;
      if (name) result.push(name);
    } else {
      const text = written(option, current);
      const place = result.indexOf(option.option);
      if (!text || !option.option) continue;
      if (text.startsWith('--')) result.push(text);
      // Some options take several values.
      else if (place >= 0) result[place + 1] += `,${text}`;
      else result.push(option.option, text);
    }
  }
  if (encoder === 'av1') {
    if (!Number(value('mode'))) return [result];
    return ['1', '2'].map((pass) => ['--pass', pass, '--stats', 'passes.txt', ...result]);
  }

  if (hasPartitions) result.push('--partitions', partitions.join(',') || 'none');
  if (['deblock', 'deblocka', 'deblockb'].some(changed)) {
    if (value('deblock')) result.push('--deblock', `${value('deblocka')}:${value('deblockb')}`);
    else result.push('--no-deblock');
  }
  if (encoder === 'x264' && ['psyrd', 'psytrellis'].some(changed)) {
    result.push('--psy-rd', `${value('psyrd')}:${value('psytrellis')}`);
  }
  const mode = Number(value('mode'));
  if (mode === 1) return [['--qp', String(value('quant')), ...result]];
  if (mode === 2) return [['--crf', String(value('quant')), ...result]];
  const rate = ['--bitrate', String(value('bitrate')), ...result];
  if (mode === 0) return [rate];
  // Of three passes, the one in the middle reads and writes the statistics.
  const order = mode === 3 ? [1, 2] : [1, 3, 2];
  return order.map((pass) => ['--pass', String(pass), '--stats', 'passes.log', ...rate]);
}

/** Some frames of the source that look better or worse than the rest. */
export interface Zone {
  first: number;
  last: number;
  /** A quantizer in place of the usual one. */
  quality?: number;
  /** Or how much data they get, in percent of what they would get otherwise. */
  share?: number;
}

/** The option for zones. The encoder only sees the frames that are kept, so it
    counts without the others. */
export function zoneOptions(zones: Zone[], keep: [number, number][], factor = 1): string[] {
  const list = zones.flatMap(({ first, last, quality, share }) => {
    let [start, count] = [0, 0];
    for (const [from, to] of keep.length ? keep : [[0, Infinity]]) {
      start += Math.max(0, Math.min(to + 1, first) - from);
      count += Math.max(0, Math.min(to, last) - Math.max(from, first) + 1);
    }
    if (!count) return [];
    const value = share === undefined ? `q=${quality}` : `b=${share / 100}`;
    return [`${start * factor},${(start + count) * factor - 1},${value}`];
  });
  return list.length ? ['--zones', list.join('/')] : [];
}

/** Whether the encoder needs a bitrate that is missing. */
export function lacksBitrate(encoder: EncoderId, values: Values): boolean {
  if (encoder === 'av1') return false;
  const mode = Number(valueOf(encoder, values, findOption(encoder, 'mode')));
  const bitrate = valueOf(encoder, values, findOption(encoder, 'bitrate'));
  return [0, 3, 4].includes(mode) && !Number(bitrate);
}

/** Whether the finished video has only 8 bits for each color. */
export function isEightBit(encoder: EncoderId, values: Values): boolean {
  const key = { av1: 'depth', x264: '--output-depth3', x265: 'outputdepth' }[encoder];
  const option = findOption(encoder, key);
  const depth = Number(valueOf(encoder, values, option));
  return encoder === 'av1' ? depth === 1 : depth === 0;
}

/** Sets 10 bits. */
export function withTenBits(encoder: EncoderId, values: Values): Values {
  const key = { av1: 'depth', x264: '--output-depth3', x265: 'outputdepth' }[encoder];
  return withValue(encoder, values, findOption(encoder, key), encoder === 'av1' ? 2 : 1);
}

/** The programs that do the work. */
export const PROGRAMS = { av1: 'av1enc', x264: 'x264', x265: 'x265' } as const;

const SHORT_NAMES: Record<EncoderId, string> = { av1: 'AV1', x264: 'x264', x265: 'x265' };

/** The encoder and its first setting, such as "AV1 · Quality 90". */
export function summary({ encoder, values }: { encoder: EncoderId; values: Values }): string {
  const shown = mainOptions(encoder).filter(
    (option) => option.key !== 'mode' && isVisible(encoder, values, option),
  );
  const size = wantedSize(encoder, values);
  const texts = shown.slice(0, 1).map((option) => {
    if (option.key === 'bitrate' && size !== null) return `${size} MB`;
    const value = valueOf(encoder, values, option);
    return `${option.label} ${option.choices?.[Number(value)] ?? value}`;
  });
  return [SHORT_NAMES[encoder], ...texts].join(' · ');
}
