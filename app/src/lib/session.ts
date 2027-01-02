/* What comes back after an update: the open files with all that was set for them. */
import type { EncoderId, FileInfo, TrackInfo } from './api.ts';
import { type Container, type Track, trackKey } from './container.ts';
import type { Values, Zone } from './encoders.ts';
import type { Crop } from './filters.ts';
import type { Hdr } from './hdr.ts';
import type { FilterChoice } from './presets.ts';

export interface SavedProject {
  path: string;
  frame: number;
  crop: Crop;
  filters: FilterChoice[];
  encoder: EncoderId;
  values: Values;
  profile: number | null;
  cuts: Zone[];
  zones: Zone[];
  /** The settings of each track, by its key. */
  tracks: [string, Track][];
  /** The files that subtitles were added from, and those with sound. */
  added: string[];
  addedSound?: string[];
  container: Container;
  hdr: Hdr;
  target: string;
  /** The number of the template. Older versions did not write it down. */
  template?: number | null;
  /** Whether something else was set after it was chosen. */
  isChanged?: boolean;
  /** The job that is changed there. */
  jobId?: number | null;
}

export interface Session {
  page: 'edit' | 'jobs';
  projects: SavedProject[];
  /** The path of the file that was shown. */
  current: string | null;
}

/** The files that were added to a video for one kind of track, each once. */
export const addedFiles = (file: FileInfo, kind: TrackInfo['kind']): string[] => [
  ...new Set(file.tracks.flatMap((track) => (track.kind === kind && track.file) || [])),
];

/** Gives tracks their settings back. An added one without any had been removed. */
export function restoreTracks(
  file: FileInfo,
  tracks: Track[],
  saved: [string, Track][],
): { file: FileInfo; tracks: Track[] } {
  const known = new Map(saved);
  const pairs = file.tracks.map((info, i) => [info, known.get(trackKey(info)), tracks[i]] as const);
  const left = pairs.filter(([info, before]) => before || !info.file);
  return {
    file: { ...file, tracks: left.map(([info]) => info) },
    tracks: left.map(([, before, fresh]) => before ?? fresh),
  };
}
