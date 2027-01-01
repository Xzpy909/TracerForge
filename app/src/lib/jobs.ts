/* What is said about a job, and how jobs change their places. */
import { clock, frameRate } from './format.ts';
import { ENCODER_NAMES, isVisible, mainOptions, valueOf } from './encoders.ts';
import { kindOf } from './filters.ts';
import type { Project } from './project.svelte.ts';

/** The encoder and its first settings, such as "av1-tracer · Quality 90 · Speed 2". */
export function summary({ encoder, values }: Project): string {
  const shown = mainOptions(encoder).filter(
    (option) => option.key !== 'mode' && isVisible(encoder, values, option),
  );
  const texts = shown.slice(0, 2).map((option) => {
    const value = valueOf(encoder, values, option);
    return `${option.label} ${option.choices?.[Number(value)] ?? value}`;
  });
  return [ENCODER_NAMES[encoder], ...texts].join(' · ');
}

/** What a job that waits is going to do. */
export function about(project: Project): [string, string][] {
  const { file, size, kept, fps, tracks, filters } = project;
  const count = (kind: string, one: string, more: string): string[] => {
    const mine = tracks.filter((track, place) => track.isKept && file.tracks[place].kind === kind);
    return mine.length ? [`${mine.length} ${mine.length === 1 ? one : more}`] : [];
  };
  const names = filters.filter(({ isOn }) => isOn).map((filter) => kindOf(filter).name);
  return [
    ['Source', file.name],
    ['Picture', `${size.width}×${size.height}, ${frameRate(project.outputFps)} fps`],
    ['Length', clock(kept / fps)],
    ['Filters', names.join(', ') || 'None'],
    ['Tracks', [...count('audio', 'audio', 'audio'), ...count('subtitle', 'subtitle', 'subtitles')].join(', ') || 'None'],
  ];
}

export type Move = 'up' | 'down' | 'top' | 'bottom';

/** Moves some of a list, which keep their order among themselves. */
export function moved(ids: number[], picked: number[], where: Move): number[] {
  const isPicked = (id: number) => picked.includes(id);
  const mine = ids.filter(isPicked);
  const others = ids.filter((id) => !isPicked(id));
  if (where === 'top') return [...mine, ...others];
  if (where === 'bottom') return [...others, ...mine];
  const result = where === 'up' ? [...ids] : ids.toReversed();
  for (let place = 1; place < result.length; place++) {
    if (isPicked(result[place]) && !isPicked(result[place - 1])) {
      [result[place - 1], result[place]] = [result[place], result[place - 1]];
    }
  }
  return where === 'up' ? result : result.reverse();
}

/** Puts some of a list before the one at a place, or at the end. */
export function dropped(ids: number[], picked: number[], place: number): number[] {
  const mine = ids.filter((id) => picked.includes(id));
  const isOther = (id: number) => !picked.includes(id);
  return [...ids.slice(0, place).filter(isOther), ...mine, ...ids.slice(place).filter(isOther)];
}
