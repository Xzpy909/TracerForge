/* What the encoders are told about the colors of a video, unless the user says
   something else. crates/engine/src/colors.rs does the same when a job runs. */
import type { EncoderId, FileInfo } from './api.ts';
import { type Values, allOptions, written } from './encoders.ts';

/** An option and its value. */
export type Pair = [string, string];

export function colorOptions(file: FileInfo, encoder: EncoderId, isToneMapped: boolean): Pair[] {
  if (!isToneMapped) return file.video.colors[encoder];
  // See `tonemap` in filters/tracerforge.
  const names =
    encoder === 'av1'
      ? ['--primaries', '--transfer', '--matrix']
      : ['--colorprim', '--transfer', '--colormatrix'];
  const colors = names.map((name): Pair => [name, 'bt709']);
  return encoder === 'av1' ? [...colors, ['--chroma', 'left']] : colors;
}

/** Those that the user has not set. */
export function missing(pairs: Pair[], given: string[]): Pair[] {
  const names = new Set(given.map((option) => option.split('=')[0]));
  return pairs.filter(([name]) => !names.has(name));
}

/** The name of a value in the window. */
export function valueName(encoder: EncoderId, [name, value]: Pair): string {
  const option = allOptions(encoder).find((option) => option.option === name);
  const number = option?.choices?.findIndex((_, i) => i && written(option, i) === value) ?? -1;
  return option?.choices?.[number] ?? value;
}

/** The colors in a few words, such as "BT.2020, PQ". */
export function colorNote(pairs: Pair[], encoder: EncoderId, values: Values): string {
  const names = ['--primaries', '--transfer'].flatMap((name) => {
    const own = allOptions(encoder).find((option) => option.option === name);
    const chosen = own && Number(values[own.key] ?? 0);
    if (chosen) return [own.choices?.[chosen] ?? ''];
    const pair = pairs.find((pair) => pair[0] === name);
    return pair ? [valueName(encoder, pair)] : [];
  });
  return [...new Set(names)].join(', ') || '';
}
