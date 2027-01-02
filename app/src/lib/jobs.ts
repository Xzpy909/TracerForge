/* What is said about a job. */
import type { TrackInfo } from './api.ts';
import { keptLanguages } from './container.ts';
import { clock, frameRate } from './format.ts';
import { kindOf } from './filters.ts';
import type { Project } from './project.svelte.ts';

/** What a job that waits is going to do. */
export function about(project: Project): [string, string][] {
  const { file, size, kept, fps, tracks, filters } = project;
  const codes = (kind: TrackInfo['kind']) => keptLanguages(file, tracks, kind).join(', ') || 'None';
  const names = filters.filter(({ isOn }) => isOn).map((filter) => kindOf(filter).name);
  const folder = project.target.replace(/[\\/][^\\/]*$/, '');
  return [
    ['Source', file.name],
    ['Folder', folder],
    ['Picture', `${size.width}×${size.height}, ${frameRate(project.outputFps)} fps`],
    ['Length', clock(kept / fps)],
    ['Filters', names.join(', ') || 'None'],
    ['Sound', codes('audio')],
    ['Subtitles', codes('subtitle')],
  ];
}
