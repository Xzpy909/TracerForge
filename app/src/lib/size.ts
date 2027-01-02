/* How large the finished file gets, besides its video. */
import type { FileInfo, TrackInfo } from './api.ts';
import type { Container, Track } from './container.ts';
import { MEGABYTE } from './format.ts';

/** Bytes that a file needs for each packet, besides what is in it. */
const PER_PACKET = 8;

/** Opus packets in a second. */
const OPUS_PACKETS = 50;

/** What FLAC usually leaves of sound that is not compressed. */
const FLAC_SHARE = 0.6;

/** The most that the encoders take, in kb/s. */
const HIGHEST_BITRATE = 1_000_000;

export interface Length {
  /** Frames of the source that stay, and all of them. */
  kept: number;
  frames: number;
  fps: number;
  /** How many pictures the filters make out of each one. */
  factor: number;
}

export interface Rest {
  bytes: number;
  /** Whether that is everything. Nobody knows how large some FLAC tracks get. */
  isComplete: boolean;
}

/** Bytes of a track in the finished file, or null if nothing tells. */
function trackSize(track: Track, info: TrackInfo, share: number, seconds: number): number | null {
  if (track.action === 'Opus') return (track.kbps * 125 + OPUS_PACKETS * PER_PACKET) * seconds;
  if (info.bytes == null) return null;
  const packets = (info.packets ?? 0) * PER_PACKET;
  if (track.action !== 'FLAC') return (info.bytes + packets) * share;
  // Sound with loss gets larger, and by how much depends on what is heard.
  if (!/FLAC|PCM|ALAC|TrueHD/.test(info.codec)) return null;
  return (info.bytes * (info.codec.includes('PCM') ? FLAC_SHARE : 1) + packets) * share;
}

/** Everything but the video: sound, subtitles, attachments, and what the format
    itself needs, also for the video. `addedSizes` has the bytes of added files. */
export function restOf(
  file: FileInfo,
  tracks: Track[],
  container: Container,
  addedSizes: Record<string, number>,
  { kept, frames, fps, factor }: Length,
): Rest {
  const share = frames ? kept / frames : 1;
  const sizes = tracks.flatMap((track, place) =>
    track.isKept ? [trackSize(track, file.tracks[place], share, kept / fps)] : [],
  );
  // MP4 has no place for attachments.
  const attached = container.isMp4
    ? []
    : [
        ...file.attachments.filter((_, i) => !container.dropped.includes(i)).map(({ size }) => size),
        ...container.added.map((path) => addedSizes[path] ?? 0),
      ];
  const bytes = [kept * factor * PER_PACKET, ...sizes, ...attached];
  return {
    bytes: bytes.reduce((sum: number, size) => sum + (size ?? 0), 0),
    isComplete: !sizes.includes(null),
  };
}

/** The bitrate of a video, in kb/s, that leads to a file with so many megabytes. */
export function bitrateFor(megabytes: number, rest: Rest, seconds: number): number {
  const rate = Math.round((megabytes * MEGABYTE - rest.bytes) / 125 / seconds);
  return Math.min(HIGHEST_BITRATE, Math.max(1, rate));
}
