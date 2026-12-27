export type Style = '' | 'strong' | 'weak' | 'name' | 'good' | 'warning' | 'bad';

const STYLES: Record<string, Style> = {
  1: 'strong',
  2: 'weak',
  31: 'bad',
  32: 'good',
  33: 'warning',
  36: 'name',
  90: 'weak',
  91: 'bad',
  92: 'good',
  93: 'warning',
  96: 'name',
};

/** The codes that terminals take for colors and other commands. */
const CODES = /\x1b\[([\d;]*)([A-Za-z])/;

/** Splits a line of an encoder into parts that look the same. */
export function styled(line: string): { text: string; style: Style }[] {
  // Between the parts are the numbers and the letter of each code.
  const [first, ...rest] = line.split(CODES);
  const parts = [{ text: first, style: '' as Style }];
  for (let i = 0; i < rest.length; i += 3) {
    const [numbers, letter, text] = rest.slice(i, i + 3);
    const last = parts[parts.length - 1].style;
    const style = letter === 'm' ? (STYLES[numbers.split(';').at(-1) ?? ''] ?? '') : last;
    parts.push({ text, style });
  }
  return parts.filter((part) => part.text);
}

export const plain = (line: string) =>
  styled(line)
    .map((part) => part.text)
    .join('');
