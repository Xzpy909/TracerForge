/* What HDR video says about each of its pictures, and whether that can stay. */
import type { EncoderId, FileInfo, Job } from './api.ts';
import type { Crop } from './filters.ts';

export interface Hdr {
  dolbyVision: boolean;
  hdr10Plus: boolean;
}

export type HdrKind = keyof Hdr;

export interface HdrRow {
  kind: HdrKind;
  label: string;
  /** Which kind it is, or why it cannot stay. */
  note: string;
  canKeep: boolean;
}

/** What the new video is like. */
interface Target {
  encoder: EncoderId;
  isEightBit: boolean;
  /** Whether a filter changes the colors. */
  isToneMapped: boolean;
}

/** The kinds that a file has. */
export function hdrRows(file: FileInfo, target: Target): HdrRow[] {
  const { dolbyVision, hdr10Plus } = file.video.hdr;
  let obstacle = '';
  if (target.encoder === 'x264') obstacle = 'Not with x264';
  else if (target.isToneMapped) obstacle = 'Not with tone mapping';
  else if (target.isEightBit) obstacle = 'Needs 10 bits';
  const rows: HdrRow[] = [];
  if (dolbyVision) {
    const { profile, result } = dolbyVision;
    const known = profile === result ? `Profile ${profile}` : `Profile ${profile} to ${result}`;
    const note = result ? obstacle || known : `Profile ${profile} cannot stay`;
    const canKeep = !obstacle && result !== null;
    rows.push({ kind: 'dolbyVision', label: 'Dolby Vision', note, canKeep });
  }
  if (hdr10Plus) {
    rows.push({ kind: 'hdr10Plus', label: 'HDR10+', note: obstacle, canKeep: !obstacle });
  }
  return rows;
}

export function hdrJob(rows: HdrRow[], hdr: Hdr, crop: Crop): Job['hdr'] {
  const isKept = (kind: HdrKind) =>
    hdr[kind] && rows.some((row) => row.kind === kind && row.canKeep);
  return {
    dolbyVision: isKept('dolbyVision'),
    hdr10Plus: isKept('hdr10Plus'),
    crop: crop.isOn ? [crop.left, crop.top, crop.right, crop.bottom] : [0, 0, 0, 0],
  };
}
