/* Numbers as people read them. */

const two = (value: number) => String(Math.floor(value)).padStart(2, '0');

export function clock(seconds: number, withParts = false): string {
  const rounded = Math.max(0, withParts ? Math.round(seconds * 1000) / 1000 : seconds);
  const text = `${two(rounded / 3600)}:${two((rounded / 60) % 60)}:${two(rounded % 60)}`;
  const parts = Math.round((rounded % 1) * 1000) % 1000;
  return withParts ? `${text}.${String(parts).padStart(3, '0')}` : text;
}

export function duration(seconds: number): string {
  if (!Number.isFinite(seconds)) return '–';
  if (seconds >= 3600) return `${Math.floor(seconds / 3600)}h ${Math.floor((seconds / 60) % 60)}m`;
  if (seconds >= 60) return `${Math.floor(seconds / 60)}m ${Math.floor(seconds % 60)}s`;
  return `${Math.ceil(seconds)}s`;
}

/** As Windows counts, so that sizes are the same there. */
export const MEGABYTE = 1024 ** 2;

export function fileSize(bytes: number): string {
  if (bytes >= 1024 * MEGABYTE) return `${(bytes / 1024 / MEGABYTE).toFixed(2)} GB`;
  if (bytes >= MEGABYTE) return `${(bytes / MEGABYTE).toFixed(1)} MB`;
  return `${Math.round(bytes / 1024)} kB`;
}

export const frameRate = ([n, d]: [number, number]) => String(+(n / d).toFixed(3));

/** The name of a file without its folder. */
export const baseName = (path: string) => path.split(/[\\/]/).pop() ?? path;
