/* What the Rust side offers, see src-tauri/src/main.rs. */
import { invoke } from '@tauri-apps/api/core';
import type { SavedProject, Session } from './session.ts';

export interface FileInfo {
  path: string;
  name: string;
  title: string | null;
  video: VideoInfo;
  tracks: TrackInfo[];
  chapters: { frame: number; name: string }[];
  tags: [string, string][];
  /** What can be kept about the recording: names and values. */
  origin: [string, string][];
  attachments: { name: string; size: number }[];
}

export interface VideoInfo {
  track: number;
  codec: string;
  width: number;
  height: number;
  frames: number;
  fps: [number, number];
  isConstant: boolean;
  duration: number;
  isHdr: boolean;
  hdr: {
    /** The profile, and the one that is left in a new video, if it can stay. */
    dolbyVision: { profile: string; result: string | null } | null;
    hdr10Plus: boolean;
  };
  /** Frames to look at for black bars and interlacing. */
  samples: number[];
  /** What each encoder is told about the colors: options and their values. */
  colors: Record<EncoderId, [string, string][]>;
}

export interface TrackInfo {
  /** Its place in the video file, or in its own file. */
  index: number;
  /** The file that it is from, if it was added to the video. */
  file: string | null;
  kind: 'audio' | 'subtitle';
  codec: string;
  language: string | null;
  name: string | null;
  isDefault: boolean;
  isForced: boolean;
  canCopy: boolean;
  canConvert: boolean;
  fitsMp4: boolean;
  /** How much is in it, if that is known. */
  bytes: number | null;
  packets: number | null;
  /** What the file says about its purpose, such as "SDH". */
  marks: string[];
  /** How much later to play it, in milliseconds. */
  delay: number;
}

/** What the start of a file tells. */
export interface Opened {
  /** Such as "MKV". */
  container: string;
  codec: string;
  width: number;
  height: number;
  fps: [number, number] | null;
  duration: number | null;
  audio: number;
  subtitles: number;
  chapters: number;
  attachments: number;
}

/** What is new about a file that is being opened. */
export interface OpeningNews {
  phase?: 'contents' | 'frames' | 'hdr' | 'picture' | 'checks' | 'done';
  size?: number;
  contents?: Opened;
  read?: number;
  frames?: number;
  time?: number;
  damaged?: number;
  known?: 'before' | 'table';
  hdr?: string[];
  checked?: number;
  places?: number;
}

export interface Bars {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** What some frames of a video tell. */
export interface Findings {
  /** The black bars, unless all frames are dark. */
  bars: Bars | null;
  fields: Fields;
}

export interface Fields {
  isInterlaced: boolean;
  /** Whether the upper field is the earlier one, if that is known. */
  isTopFirst: boolean | null;
}

export type EncoderId = 'av1' | 'x264' | 'x265';

export interface Job {
  source: string;
  target: string;
  overwrite: boolean;
  script: string;
  keep: [number, number][];
  encoder: EncoderId;
  passes: string[][];
  tracks: {
    index: number;
    file: string | null;
    isSound: boolean;
    action: 'copy' | 'opus' | 'flac' | 'ass';
    kbps: number;
    name: string | null;
    language: string | null;
    isDefault: boolean;
    isForced: boolean;
    delay: number;
  }[];
  container: {
    isMp4: boolean;
    title: string | null;
    videoName: string | null;
    videoLanguage: string | null;
    chapters: 'source' | 'none' | { file: string };
    tags: [string, string][];
    keepsOrigin: boolean;
    keptAttachments: number[];
    addedAttachments: string[];
  };
  hdr: {
    dolbyVision: boolean;
    hdr10Plus: boolean;
    /** What is cut off at the left, top, right and bottom. */
    crop: [number, number, number, number];
  };
}

export type Phase =
  | 'waiting'
  | 'reading'
  | 'encoding'
  | 'writing'
  | 'done'
  | 'failed'
  | 'cancelled';

export interface JobState {
  id: number;
  name: string;
  target: string;
  phase: Phase;
  /** Whether it has its turn. Others wait until they are switched on. */
  isOn: boolean;
  done: number;
  frames: number;
  allFrames: number;
  pass: number;
  passes: number;
  frameRate: number;
  speed: number;
  seconds: number;
  bytes: number;
  sourceFrame: number;
  picture: number;
  error: string | null;
}

/** What happens after jobs. */
export interface Plan {
  /** Whether to pause when the job that runs is finished. */
  stopsAfterJob: boolean;
  whenDone: WhenDone;
}

export type WhenDone = 'nothing' | 'close' | 'sleep' | 'hibernate' | 'shutdown';

/** What only the window knows about a job. */
export interface JobSource {
  frames: number;
  fps: number;
  /** The encoder and its main settings, in a few words. */
  summary?: string;
  facts?: [string, string][];
  /** The name of the template. */
  template?: string;
  /** What is different from other files with that template. */
  notes?: string[];
  /** All that was set, to change it again. */
  saved?: SavedProject;
}

/** Paths of the programs, empty if one is not found. */
export interface Programs {
  python: string;
  filters: string;
  source: string;
  tracers: string;
  av1enc: string;
  x264: string;
  x265: string;
}

export type Versions = Record<string, string>;

export interface Tracers {
  /** Whether their code is there. */
  canUpdate: boolean;
  /** The name of each, and the branch, commit or folder that it comes from. */
  sources: [string, string][];
  /** The versions in use. */
  versions: Versions;
  /** After an update of TracerForge: the versions that are being built again for it. */
  rebuilding: Versions;
  /** Why that did not work. */
  rebuildError: string;
}

async function picture(command: string, args: Record<string, unknown>): Promise<ImageData | null> {
  const bytes = await invoke<ArrayBuffer>(command, args);
  const [width, height] = new Uint32Array(bytes, 0, 2);
  if (!width || !height) return null;
  return new ImageData(new Uint8ClampedArray(bytes, 8), width, height);
}

export const openFile = (path: string) => invoke<FileInfo>('open_file', { path });
/** Stops reading a file, so that `openFile` fails. */
export const stopOpening = (path: string) => invoke<void>('stop_opening', { path });
export const openSubtitles = (path: string) =>
  invoke<TrackInfo[]>('open_subtitles', { path });
/** Describes the sound in a file. */
export const openSound = (path: string) => invoke<TrackInfo[]>('open_sound', { path });
export const firstFiles = () => invoke<string[]>('first_files');
/** Puts the files of each folder in its place. */
export const filesIn = (paths: string[]) => invoke<string[]>('files_in', { paths });
export const exists = (path: string) => invoke<boolean>('exists', { path });

/** The size of a file in bytes, or null if it is not there. */
export const sizeOfFile = (path: string) => invoke<number | null>('size_of_file', { path });

export const previewOpen = (script: string) => invoke<unknown>('preview_open', { script });
export const previewFrame = (output: number, number: number) =>
  picture('preview_frame', { output, number });
export const examine = (path: string, script: string, samples: number[]) =>
  invoke<Findings>('examine', { path, script, samples });

/** Adds a job, or puts it in the place of one that waits. */
export const queueAdd = (job: Job, about: JobSource, replaces: number | null) =>
  invoke<number>('queue_add', { job, about, replaces });
/** Brings back the jobs of the last time. Gives what was said about each. */
export const queueLoad = () => invoke<[number, JobSource | null][]>('queue_load');
export const queueRun = (isRunning: boolean) => invoke<void>('queue_run', { isRunning });
/** Tells whether the window is going to add more jobs by itself. */
export const queueExpect = (expectsMore: boolean) => invoke<void>('queue_expect', { expectsMore });
/** Takes jobs off the list that do not run. */
export const queueRemove = (ids: number[]) => invoke<void>('queue_remove', { ids });
/** Brings back what was removed last. */
export const queueRestore = () => invoke<void>('queue_restore');
/** Puts the jobs that wait in this order. */
export const queueOrder = (ids: number[]) => invoke<void>('queue_order', { ids });
export const queueSwitch = (ids: number[], isOn: boolean) =>
  invoke<void>('queue_switch', { ids, isOn });
/** Lets jobs that are over wait again. */
export const queueAgain = (ids: number[]) => invoke<void>('queue_again', { ids });
/** Ends the job that runs. It can wait again, switched off. */
export const queueStop = (id: number, waitsAgain: boolean) =>
  invoke<void>('queue_stop', { id, waitsAgain });
export const queuePlan = (plan: Plan) => invoke<void>('queue_plan', { plan });
/** Does not do what was planned for the end. */
export const queueStay = () => invoke<void>('queue_stay');
export const restComputer = (how: WhenDone) => invoke<void>('rest_computer', { how });
export const showInFolder = (path: string) => invoke<void>('show_in_folder', { path });
export const queueState = () =>
  invoke<{
    isRunning: boolean;
    plan: Plan;
    /** What has to happen now, because all jobs are done. */
    due: WhenDone | null;
    jobs: JobState[];
  }>('queue_state');
export const jobText = (id: number, from: number) =>
  invoke<[string[], string]>('job_text', { id, from });
export const jobPicture = (id: number) => picture('job_picture', { id });

/** The programs in use, and those that the user chose. */
export const programs = () => invoke<[Programs, Programs]>('programs');
export const setPrograms = (own: Partial<Programs>) => invoke<void>('set_programs', { own });

export const tracers = () => invoke<Tracers>('tracers');
/** The versions that an update would get. */
export const checkTracers = (sources: Record<string, string>) =>
  invoke<Versions>('check_tracers', { sources });
export const updateTracers = (sources: Record<string, string>) =>
  invoke<Tracers>('update_tracers', { sources });

export interface Release {
  version: string;
  /** Such as "2027-01-04". */
  date: string;
  notes: string[];
  size: number;
  /** The tracers in use that are newer than those of this release, or from an own source. */
  newerTracers: string[];
}

/** What the updater remembers. */
export interface UpdateMemo {
  /** Whether to look for updates every day. */
  looks: boolean;
  when: 'ask' | 'close' | 'tell';
  /** When it last looked, as `Date.now` gives it. */
  looked: number;
  /** The newest version at that time. */
  found: string;
  /** The version that the user does not want. */
  skipped: string;
  /** The version that ran last. Only the Rust side needs it. */
  seen: string;
}

export interface About {
  version: string;
  /** Whether updates can be looked for at all. */
  canLook: boolean;
  isInstalled: boolean;
  /** Whether this is the first start after an update. */
  isUpdated: boolean;
  /** Whether an update is known from the last time. */
  isKnown: boolean;
  notes: string[];
  memo: UpdateMemo;
}

export const about = () => invoke<About>('about');
export const saveMemo = (memo: UpdateMemo) => invoke<void>('save_memo', { memo });
/** The newest release, if it is newer than this program. */
export const lookForUpdate = () => invoke<Release | null>('look_for_update');
export const downloadUpdate = () => invoke<void>('download_update');
/** Starts the installer. If this works, the program ends. With a session it opens again,
    and `takeSession` gives that back. */
export const installUpdate = (session: Session | null) =>
  invoke<void>('install_update', { session });
/** What was open before an update. */
export const takeSession = () => invoke<Session | null>('take_session');
export const openReleasePage = () => invoke<void>('open_release_page');

export const loadSettings = () => invoke<unknown>('load_settings');
export const saveSettings = (settings: unknown) => invoke<void>('save_settings', { settings });
