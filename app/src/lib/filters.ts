/* The filters, their settings, and the script they make. To add one, describe
   it here and write its function in filters/tracerforge. */

export interface Setting {
  key: string;
  label: string;
  /** The name of the argument in the script. */
  argument: string;
  /** Smallest, largest and step of a number. */
  range?: [number, number, number];
  /** Names and what to write for each. */
  choices?: [string, string][];
  /** The value, or the number of the choice, that the script has by itself. */
  initial: number;
  /** Written even if it has the initial value. */
  isAlways?: boolean;
}

export interface FilterKind {
  category: Category;
  name: string;
  /** Submenus between the category and the name. */
  path?: string[];
  /** The script, with `%args%` in place of the arguments. */
  code: string;
  settings: Setting[];
  /** The setting to show next to the name. */
  main?: string;
}

export type Category = 'Color' | 'Line' | 'Noise' | 'Resize';
export const CATEGORIES: Category[] = ['Color', 'Line', 'Noise', 'Resize'];

/** A filter that is in use. */
export interface Filter {
  id: number;
  name: string;
  isOn: boolean;
  /** Only what differs from the initial values. */
  values: Record<string, number>;
}

const number = (
  key: string,
  label: string,
  argument: string,
  range: [number, number, number],
  initial: number,
  isAlways = false,
): Setting => ({ key, label, argument, range, initial, isAlways });

const choice = (
  key: string,
  label: string,
  argument: string,
  choices: [string, string][],
  initial: number,
  isAlways = false,
): Setting => ({ key, label, argument, choices, initial, isAlways });

const toggle = (key: string, label: string, argument: string, initial: boolean): Setting =>
  choice(key, label, argument, [['Off', 'False'], ['On', 'True']], initial ? 1 : 0);

const WIDTH = number('width', 'Width', 'width', [320, 3840, 8], 1280, true);

export const KINDS: FilterKind[] = [
  {
    category: 'Color',
    name: 'placebo',
    path: ['Tonemap'],
    code: 'clip = tf.tonemap(clip%args%)',
    main: 'curve',
    settings: [
      choice(
        'curve',
        'Curve',
        'curve',
        [
          ['Spline', '"spline"'],
          ['BT.2390', '"bt.2390"'],
          ['BT.2446a', '"bt.2446a"'],
          ['ST 2094-40', '"st2094-40"'],
          ['Hable', '"hable"'],
          ['Mobius', '"mobius"'],
          ['Reinhard', '"reinhard"'],
        ],
        0,
      ),
      choice(
        'gamut',
        'Colors',
        'gamut',
        [['Perceptual', '1'], ['Relative', '3'], ['Desaturate', '6'], ['Clip', '0']],
        0,
      ),
      number('peak', 'Peak, nits', 'peak', [80, 400, 1], 203),
      number('contrast', 'Detail', 'contrast', [0, 1, 0.05], 0.3),
      toggle('dynamic', 'By scene', 'dynamic', true),
    ],
  },
  {
    category: 'Line',
    name: 'Antialiasing',
    code: 'clip = tf.antialias(clip%args%)',
    main: 'method',
    settings: [
      choice(
        'method',
        'Method',
        'method',
        [['nnedi3', '"nnedi3"'], ['eedi3', '"eedi3"'], ['SangNom', '"sangnom"']],
        0,
        true,
      ),
      number('strength', 'Strength', 'strength', [0, 0.5, 0.05], 0),
      number('mask', 'Mask', 'mask', [0, 100, 1], 24),
      toggle('chroma', 'Chroma', 'chroma', true),
    ],
  },
  {
    category: 'Line',
    name: 'CAS',
    path: ['Sharpen'],
    code: 'clip = core.cas.CAS(clip%args%)',
    main: 'sharpness',
    settings: [
      number('sharpness', 'Sharpness', 'sharpness', [0, 1, 0.05], 0.5, true),
      choice('planes', 'Works on', 'planes', [['Luma', '[0]'], ['Luma and chroma', '[0, 1, 2]']], 0),
    ],
  },
  {
    category: 'Noise',
    name: 'SMDegrain',
    code: 'clip = tf.smdegrain(clip%args%)',
    main: 'thsad',
    settings: [
      number('thsad', 'Strength', 'thsad', [0, 1000, 10], 300, true),
      number('thsadc', 'Chroma', 'thsadc', [0, 1000, 10], 150),
      number('tr', 'Frames', 'tr', [1, 6, 1], 2, true),
      choice(
        'prefilter',
        'Search on',
        'prefilter',
        [['The source', '-1'], ['Slight blur', '0'], ['Blur', '1'], ['DFTTest', '2']],
        0,
      ),
      toggle('refine', 'Refine motion', 'refine', false),
      toggle('sharpen', 'Sharpen after', 'sharpen', false),
    ],
  },
  {
    category: 'Noise',
    name: 'TemporalDegrain2',
    code: 'clip = tf.temporal_degrain2(clip%args%)',
    main: 'tr',
    settings: [
      number('tr', 'Frames', 'tr', [1, 6, 1], 2, true),
      number('sad1', 'First pass', 'sad1', [1, 30, 1], 10),
      number('sad2', 'Second pass', 'sad2', [1, 30, 1], 5),
      number('post', 'Clean rest', 'post', [0, 3, 1], 0),
      number('sigma', 'Rest strength', 'sigma', [0, 8, 0.25], 1),
      toggle('chroma', 'Chroma', 'chroma', true),
      toggle('sharpen', 'Sharpen after', 'sharpen', true),
    ],
  },
  {
    category: 'Resize',
    name: 'Lanczos',
    code: 'clip = core.resize.Lanczos(clip%args%)',
    settings: [WIDTH, number('taps', 'Taps', 'filter_param_a', [1, 8, 1], 3)],
  },
  {
    category: 'Resize',
    name: 'Spline36',
    code: 'clip = core.resize.Spline36(clip%args%)',
    settings: [WIDTH],
  },
  {
    category: 'Resize',
    name: 'Bicubic',
    code: 'clip = core.resize.Bicubic(clip%args%)',
    settings: [
      WIDTH,
      number('b', 'B', 'filter_param_a', [-1, 1, 0.05], 0, true),
      number('c', 'C', 'filter_param_b', [-1, 1, 0.05], 0.5, true),
    ],
  },
];

export function kindOf(filter: { name: string }): FilterKind {
  const kind = KINDS.find((kind) => kind.name === filter.name);
  if (!kind) throw new Error(`There is no filter ${filter.name}`);
  return kind;
}

export function settingValue(filter: Filter, setting: Setting): number {
  return filter.values[setting.key] ?? setting.initial;
}

export interface Crop {
  isOn: boolean;
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export interface Size {
  width: number;
  height: number;
}

const even = (value: number) => Math.max(2, Math.round(value / 2) * 2);

export function cropped(source: Size, crop: Crop): Size {
  if (!crop.isOn) return source;
  return {
    width: source.width - crop.left - crop.right,
    height: source.height - crop.top - crop.bottom,
  };
}

/** The size after one filter. */
export function sizeAfter(filter: Filter, size: Size): Size {
  const kind = kindOf(filter);
  if (!filter.isOn || kind.category !== 'Resize') return size;
  const width = even(settingValue(filter, WIDTH));
  return { width, height: even((width * size.height) / size.width) };
}

/** The size of the finished video. */
export function finalSize(source: Size, crop: Crop, filters: Filter[]): Size {
  return filters.reduce((size, filter) => sizeAfter(filter, size), cropped(source, crop));
}

function callOf(filter: Filter, size: Size): string {
  const kind = kindOf(filter);
  const args = kind.settings.flatMap((setting) => {
    if (setting === WIDTH) return [`width=${size.width}`, `height=${size.height}`];
    if (!setting.isAlways && !(setting.key in filter.values)) return [];
    const value = settingValue(filter, setting);
    return [`${setting.argument}=${setting.choices?.[value][1] ?? value}`];
  });
  return kind.code.replace('%args%', args.map((argument) => `, ${argument}`).join(''));
}

const quoted = (path: string) => (path.includes('"') ? JSON.stringify(path) : `r"${path}"`);

export interface ScriptParts {
  path: string;
  size: Size;
  crop: Crop;
  filters: Filter[];
  /** The first and last frames to keep. */
  keep: [number, number][];
}

/** The script for the encoder. With `isPreview`, all frames stay, and the
    untouched source is a second output. */
export function script(parts: ScriptParts, isPreview = false): string {
  const { path, size, crop, filters, keep } = parts;
  const used = filters.filter((filter) => filter.isOn);
  const lines = ['import vapoursynth as vs'];
  if (used.some((filter) => kindOf(filter).code.includes('tf.'))) {
    lines.push('import tracerforge as tf');
  }
  lines.push('', 'core = vs.core', '', `clip = core.tracer.Source(${quoted(path)})`);
  if (isPreview) lines.push('clip.set_output(1)');
  // Right after the source, so the numbers are those of its frames.
  else if (keep.length) {
    lines.push(`clip = ${keep.map(([first, last]) => `clip[${first}:${last + 1}]`).join(' + ')}`);
  }
  if (crop.isOn && crop.left + crop.top + crop.right + crop.bottom > 0) {
    const sides = `left=${crop.left}, right=${crop.right}, top=${crop.top}, bottom=${crop.bottom}`;
    lines.push(`clip = core.std.Crop(clip, ${sides})`);
  }
  let current = cropped(size, crop);
  for (const filter of used) {
    current = sizeAfter(filter, current);
    lines.push(callOf(filter, current));
  }
  lines.push('clip.set_output()', '');
  return lines.join('\n');
}
