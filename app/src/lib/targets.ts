/* Where finished files go. */
import { baseName } from './format.ts';

/** What is added to the name of the source if nobody says otherwise. */
export const ENDING = ' encoded';

/** A path without the extension. */
export const stemOf = (path: string) => path.replace(/\.[^.\\/]+$/, '');

/** The path of the finished file, without its extension. Next to the source if
    there is no folder. */
export function targetFor(source: string, folder = '', ending = ENDING): string {
  const stem = stemOf(source) + ending;
  if (!folder) return stem;
  const slash = folder.includes('\\') || !folder.includes('/') ? '\\' : '/';
  return folder.replace(/[\\/]$/, '') + slash + baseName(stem);
}

/** Windows does not tell large letters from small ones. */
export const isSamePath = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** The files whose names begin like that of a video, such as its subtitles. If the names of
    several videos fit, the longest one counts. */
export function filesOf(video: string, videos: string[], others: string[]): string[] {
  const name = (path: string) => baseName(stemOf(path)).toLowerCase();
  const isOwn = (other: string, path: string) => name(other).startsWith(name(path));
  return others.filter((other) => {
    const fitting = videos.filter((path) => isOwn(other, path));
    const longest = Math.max(0, ...fitting.map((path) => name(path).length));
    return fitting.includes(video) && name(video).length === longest;
  });
}

/** The videos that were made from others of them before. */
export function findResults(videos: string[], ending = ENDING): string[] {
  const made = new Set(videos.map((path) => `${stemOf(path)}${ending}`.toLowerCase()));
  return ending ? videos.filter((path) => made.has(stemOf(path).toLowerCase())) : [];
}
