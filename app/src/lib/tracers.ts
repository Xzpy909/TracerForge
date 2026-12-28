import type { Versions } from './api.ts';

/** Whether a source is a folder on this computer. Its files can change without a new commit. */
const isFolder = (source: string) => /^([a-z]:)?[\\/]/i.test(source.trim());

/** The tracers that an update would change. */
export function newTracers(
  sources: [string, string][],
  versions: Versions,
  latest: Versions | null,
): string[] {
  if (!latest) return [];
  const isNew = ([name, source]: [string, string]) =>
    latest[name] !== versions[name] || isFolder(source);
  return sources.filter(isNew).map(([name]) => name);
}
