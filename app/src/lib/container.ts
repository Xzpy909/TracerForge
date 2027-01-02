/* The settings of the finished file. */
import type { FileInfo, Job, TrackInfo } from './api.ts';
import { baseName } from './format.ts';

export type Action = 'Copy' | 'Opus' | 'FLAC' | 'ASS';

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

/** Other codes for the same languages: short ones, and older ones that many files have. */
const OTHER_CODES: Record<string, string> = Object.fromEntries(
  (
    'ar:ara bg:bul zh:zho chi:zho hr:hrv cs:ces cze:ces da:dan nl:nld dut:nld en:eng fi:fin fr:fra fre:fra ' +
    'de:deu ger:deu el:ell gre:ell he:heb hi:hin hu:hun id:ind it:ita ja:jpn ko:kor no:nor nb:nor nob:nor ' +
    'pl:pol pt:por ro:ron rum:ron ru:rus sk:slk slo:slk es:spa sv:swe th:tha tr:tur uk:ukr vi:vie'
  )
    .split(' ')
    .map((pair) => pair.split(':')),
);

/** The code that the list has, also for one such as "ger" or "pt-BR". */
export function usualCode(code: string): string {
  const [language] = code.toLowerCase().split('-');
  return OTHER_CODES[language] ?? language;
}

/** Whether a track is in a wanted language. Portuguese is also that of Brazil, but not the
    other way around. */
export const isLanguage = (wanted: string, code: string) =>
  wanted === code || (!wanted.includes('-') && usualCode(wanted) === usualCode(code));

export const languageName = (code: string) =>
  LANGUAGES.find(([known]) => known === usualCode(code))?.[1] ?? code;

/** Such as "Japanese or English". */
export const languageNames = (codes: string[], word: 'and' | 'or') =>
  codes.map(languageName).join(', ').replace(/, ([^,]*)$/, ` ${word} $1`);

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
    it if nothing else is wanted, because it would be silent otherwise. */
export function keepLanguages(
  file: FileInfo,
  tracks: Track[],
  languages: Languages,
  otherwise: 'all' | 'first' | 'none' = 'all',
) {
  for (const kind of ['audio', 'subtitle'] as const) {
    const wanted = languages[kind];
    if (!wanted) continue;
    const usable = tracks.filter(
      (_, place) => file.tracks[place].kind === kind && actions(file.tracks[place]).length,
    );
    const isWanted = ({ language }: Track) => wanted.some((code) => isLanguage(code, language));
    const isFound = usable.some(isWanted);
    const isMissing = kind === 'audio' && wanted.length > 0 && !isFound;
    const spare = !isMissing ? [] : otherwise === 'all' ? usable : otherwise === 'first' ? usable.slice(0, 1) : [];
    for (const track of usable) track.isKept = spare.includes(track) || isWanted(track);
  }
}

/** The rule that leads to the tracks that are kept now. An old one stays if its result
    was not changed, because this file may not have all of its languages. */
export function ruleFor(
  file: FileInfo,
  tracks: Track[],
  before: Languages = {},
  otherwise?: 'all' | 'first' | 'none',
): Languages {
  const plain = file.tracks.map(newTrack);
  keepLanguages(file, plain, before, otherwise);
  const result: Languages = {};
  for (const kind of ['audio', 'subtitle'] as const) {
    const mine = tracks.flatMap((_, place) => (file.tracks[place].kind === kind ? [place] : []));
    const isSame = mine.every((place) => tracks[place].isKept === plain[place].isKept);
    // Keeping everything means that languages do not matter.
    const isAll = mine.every((place) => tracks[place].isKept);
    const rule = isSame ? before[kind] : isAll ? undefined : keptLanguages(file, tracks, kind);
    if (rule) result[kind] = rule;
  }
  return result;
}

/** Tells tracks apart, also those of added files. */
export const trackKey = ({ file, index }: TrackInfo) => `${index} ${file ?? ''}`;

/** What tells a track from others: its format, what it is for, and how much data
    it has. Names can say anything, so they only help with subtitles that would
    look the same without them. */
export function trackNotes(file: FileInfo, place: number): string[] {
  const notes = (info: TrackInfo): string[] => {
    const { kind, bytes, marks, isForced } = info;
    const rate = kind === 'audio' && !info.file && bytes ? bytes / 125 / file.video.duration : 0;
    return [
      info.codec,
      ...(rate > 0 && Number.isFinite(rate) ? [`${Math.round(rate)} kb/s`] : []),
      ...marks,
      ...(isForced ? ['Forced'] : []),
    ];
  };
  const info = file.tracks[place];
  const own = notes(info);
  if (info.file) return [...own, baseName(info.file)];
  const key = (other: TrackInfo) => [other.kind, other.language, ...notes(other)].join();
  const isSame = (other: TrackInfo) => other !== info && !other.file && key(other) === key(info);
  const needsName = info.kind === 'subtitle' && file.tracks.some(isSame);
  return needsName && info.name ? [...own, info.name] : own;
}

/** VobSub subtitles are two files. Leaves out the second of each pair. */
export function withoutPairs(paths: string[]): string[] {
  const all = paths.map((path) => path.toLowerCase());
  return paths.filter((_, i) => !all[i].endsWith('.sub') || !all.includes(all[i].replace(/sub$/, 'idx')));
}

/** Whether what becomes of a track can be in an MP4 file. */
export const fitsMp4 = ({ action }: Track, info: TrackInfo) =>
  action === 'Copy' ? info.fitsMp4 : action !== 'ASS';

/** What can be done with a track. Nothing, if it cannot be read. */
export function actions(track: TrackInfo): Action[] {
  const others = track.kind === 'audio' ? (['Opus', 'FLAC'] as const) : (['ASS'] as const);
  return [
    ...(track.canCopy ? (['Copy'] as const) : []),
    ...(track.canConvert ? others : []),
  ];
}

export function newTrack(info: TrackInfo): Track {
  const possible = actions(info);
  // Sound without loss takes much room. DTS and TrueHD stay as they are, because
  // they can have more in them than channels.
  const isLarge = info.kind === 'audio' && /FLAC|PCM|ALAC/.test(info.codec);
  return {
    isKept: possible.length > 0,
    action: isLarge && possible.includes('Opus') ? 'Opus' : (possible[0] ?? 'Copy'),
    kbps: 128,
    name: info.name ?? '',
    language: info.language ?? 'und',
    isDefault: info.isDefault,
    isForced: info.isForced,
    delay: info.delay,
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
        file: file.tracks[place].file,
        isSound: file.tracks[place].kind === 'audio',
        action: track.action.toLowerCase() as Job['tracks'][number]['action'],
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
