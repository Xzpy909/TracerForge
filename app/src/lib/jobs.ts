/* What is said about a job. */
import { clock, frameRate } from './format.ts';
import { ENCODER_NAMES, isVisible, mainOptions, valueOf, wantedSize } from './encoders.ts';
import { kindOf } from './filters.ts';
import type { Project } from './project.svelte.ts';

/** The encoder and its first settings, such as "av1-tracer · Quality 90 · Speed 2". */
export function summary({ encoder, values }: Project): string {
  const shown = mainOptions(encoder).filter(
    (option) => option.key !== 'mode' && isVisible(encoder, values, option),
  );
  const size = wantedSize(encoder, values);
  const texts = shown.slice(0, 2).map((option) => {
    if (option.key === 'bitrate' && size !== null) return `Size ${size} MB`;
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
