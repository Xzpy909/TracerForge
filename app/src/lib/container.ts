/* The settings of the finished file. */
import type { FileInfo, Job, TrackInfo } from './api.ts';

export type Action = 'Copy' | 'Opus' | 'FLAC';

/** What happens to a track of the source. */
export interface Track {
  /** Whether it goes into the finished file. */
  isKept: boolean;
  action: Action;
  kbps: number;
  name: string;
  language: string;
  isDefault: boolean;
  isForced: boolean;
  /** In milliseconds. */
  delay: number;
}

export interface Container {
  isMp4: boolean;
  title: string;
  videoName: string;
  videoLanguage: string;
  chapters: 'source' | 'file' | 'none';
  chapterFile: string;
  tags: [string, string][];
  /** Whether to copy dates, the place, the device and other tags of the source. */
  keepsOrigin: boolean;
  /** The attachments of the source to leave out, by their place. */
  dropped: number[];
  /** Paths of files to attach. */
  added: string[];
}

const LANGUAGES: [string, string][] = [
  ['und', 'Undetermined'],
  ['ara', 'Arabic'],
  ['bul', 'Bulgarian'],
  ['zho', 'Chinese'],
  ['hrv', 'Croatian'],
  ['ces', 'Czech'],
  ['dan', 'Danish'],
  ['nld', 'Dutch'],
  ['eng', 'English'],
  ['fin', 'Finnish'],
  ['fra', 'French'],
  ['deu', 'German'],
  ['ell', 'Greek'],
  ['heb', 'Hebrew'],
  ['hin', 'Hindi'],
  ['hun', 'Hungarian'],
  ['ind', 'Indonesian'],
  ['ita', 'Italian'],
  ['jpn', 'Japanese'],
  ['kor', 'Korean'],
  ['nor', 'Norwegian'],
  ['pol', 'Polish'],
  ['por', 'Portuguese'],
  ['ron', 'Romanian'],
  ['rus', 'Russian'],
  ['slk', 'Slovak'],
  ['spa', 'Spanish'],
  ['swe', 'Swedish'],
  ['tha', 'Thai'],
  ['tur', 'Turkish'],
  ['ukr', 'Ukrainian'],
  ['vie', 'Vietnamese'],
];

/** Codes and names, with one that is not on the list added. */
export function languages(code: string): [string, string][] {
  const list = LANGUAGES.map(([code, name]): [string, string] => [code, `${name} [${code}]`]);
  return list.some(([known]) => known === code) ? list : [[code, code], ...list];
}

/** The languages of some tracks, with how many there are and how many are kept. */
export function countLanguages(tracks: Track[]): { code: string; all: number; kept: number }[] {
  const counts = new Map<string, { code: string; all: number; kept: number }>();
  for (const { language: code, isKept } of tracks) {
    const count = counts.get(code) ?? { code, all: 0, kept: 0 };
    count.all += 1;
    count.kept += Number(isKept);
    counts.set(code, count);
  }
  return [...counts.values()];
}

/** The languages to keep of each kind of track. All, if there are none given. */
export type Languages = Partial<Record<TrackInfo['kind'], string[]>>;

/** The languages of a kind that are kept now. */
export function keptLanguages(file: FileInfo, tracks: Track[], kind: TrackInfo['kind']): string[] {
  const kept = tracks.filter((track, place) => track.isKept && file.tracks[place].kind === kind);
  return countLanguages(kept).map(({ code }) => code);
}

/** Keeps only some languages. A video whose sound has none of them keeps all of
    it, because it would be silent otherwise. */
export function keepLanguages(file: FileInfo, tracks: Track[], languages: Languages) {
  for (const kind of ['audio', 'subtitle'] as const) {
    const wanted = languages[kind];
    if (!wanted) continue;
    const usable = tracks.filter(
      (_, place) => file.tracks[place].kind === kind && actions(file.tracks[place]).length,
    );
    const isFound = usable.some(({ language }) => wanted.includes(language));
    const keepsAll = kind === 'audio' && wanted.length > 0 && !isFound;
    for (const track of usable) track.isKept = keepsAll || wanted.includes(track.language);
  }
}

/** What can be done with a track. Nothing, if it cannot be read. */
export function actions(track: TrackInfo): Action[] {
  return [
    ...(track.canCopy ? (['Copy'] as const) : []),
    ...(track.canConvert ? (['Opus', 'FLAC'] as const) : []),
  ];
}

export function newTrack(info: TrackInfo): Track {
  const possible = actions(info);
  // Sound without loss takes much room.
  const isLarge = info.kind === 'audio' && /FLAC|PCM/.test(info.codec);
  return {
    isKept: possible.length > 0,
    action: isLarge && possible.includes('Opus') ? 'Opus' : (possible[0] ?? 'Copy'),
    kbps: 128,
    name: info.name ?? '',
    language: info.language ?? 'und',
    isDefault: info.isDefault,
    isForced: info.isForced,
    delay: 0,
  };
}

export function newContainer(isMp4 = false): Container {
  return {
    isMp4,
    title: '',
    videoName: '',
    videoLanguage: 'und',
    chapters: 'source',
    chapterFile: '',
    tags: [],
    keepsOrigin: false,
    dropped: [],
    added: [],
  };
}

/** How many settings differ from the source. */
export function countChanges(file: FileInfo, container: Container, tracks: Track[]): number {
  const plain = newContainer(container.isMp4);
  const keys = ['title', 'videoName', 'videoLanguage', 'chapters', 'keepsOrigin'] as const;
  const general = keys.filter((key) => container[key] !== plain[key]).length;
  const lists = container.isMp4 ? 0 : container.dropped.length + container.added.length;
  const details = ['name', 'language', 'isDefault', 'isForced', 'delay'] as const;
  const perTrack = tracks.map((track, place) => {
    if (!track.isKept) return 0;
    const original = newTrack(file.tracks[place]);
    return details.filter((key) => track[key] !== original[key]).length;
  });
  return general + container.tags.length + lists + perTrack.reduce((sum, count) => sum + count, 0);
}

export function containerJob(
  file: FileInfo,
  container: Container,
  tracks: Track[],
): Pick<Job, 'tracks' | 'container'> {
  const language = (code: string) => (code === 'und' ? null : code);
  const used = tracks.flatMap((track, place) => {
    if (!track.isKept) return [];
    return [
      {
        index: file.tracks[place].index,
        action: track.action.toLowerCase() as 'copy' | 'opus' | 'flac',
        kbps: track.kbps,
        name: track.name || null,
        language: language(track.language),
        isDefault: track.isDefault,
        isForced: track.isForced,
        delay: track.delay || 0,
      },
    ];
  });
  return {
    tracks: used,
    container: {
      isMp4: container.isMp4,
      title: container.title || null,
      videoName: container.videoName || null,
      videoLanguage: language(container.videoLanguage),
      chapters:
        container.chapters === 'file' ? { file: container.chapterFile } : container.chapters,
      tags: container.tags,
      keepsOrigin: container.keepsOrigin,
      keptAttachments: file.attachments.map((_, i) => i).filter((i) => !container.dropped.includes(i)),
      addedAttachments: container.added,
    },
  };
}
