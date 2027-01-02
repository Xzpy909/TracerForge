/* Names in a list that are almost the same, such as the episodes of a series. */

/** What a name shares with others before its own part, that part, and what follows. */
export type NameParts = [before: string, own: string, after: string];

/** Less than this in common is a coincidence. */
const LEAST = 6;

const wordsOf = (name: string) => name.split(/([\s_.]+)/);

/** A checksum is different in every name, but nobody reads it. */
const isSame = (a: string, b: string) => a === b || (isChecksum(a) && isChecksum(b));
const isChecksum = (word: string) => /^\[[0-9a-f]{8}\]$/i.test(word);

function shared(a: string[], b: string[]): number {
  let count = 0;
  while (count < a.length && count < b.length && isSame(a[count], b[count])) count++;
  return count;
}

/** The place of an episode number in a name that has no others like it. A year or a number in
    a title is not one. */
const episodeIn = (words: string[]) =>
  words.findIndex(
    (word, i) =>
      i > 0 && (/^s\d+e\d+/i.test(word) || (words[i - 2] === '-' && /^\d{1,3}(v\d)?$/i.test(word))),
  );

const lengthOf = (words: string[]) => words.reduce((sum, word) => sum + word.length, 0);

/** Finds what tells each name from the ones that are like it. */
export function splitNames(names: string[]): Map<string, NameParts> {
  const all = [...new Set(names)].map((name) => ({ name, words: wordsOf(name) }));
  return new Map(
    all.map(({ name, words }): [string, NameParts] => {
      // Who made a file says nothing about what is in it.
      const maker = /^\[.*\]$/.test(words[0]) ? 2 : 0;
      const length = (count: number) => lengthOf(words.slice(maker, count));
      const others = all
        .filter((other) => other.name !== name)
        .map((other) => ({ words: other.words, start: shared(words, other.words) }));
      const longest = length(Math.max(0, ...others.map(({ start }) => start)));
      if (longest < LEAST) {
        const place = episodeIn(words);
        if (place < 0) return [name, ['', name, '']];
        const after = words.slice(place + 1).join('');
        return [name, [words.slice(0, place).join(''), words[place], after]];
      }
      const family = others.filter(({ start }) => length(start) >= longest / 2);
      let start = Math.min(...family.map(({ start }) => start));
      // The parts of one episode share its number, but it has to stay in view.
      const number = words.slice(0, start).findIndex((word) => /^(s\d+)?e?\d+$/i.test(word));
      if (number > 0) start = number;
      const rest = words.slice(start).reverse();
      const ends = family.map((other) => shared(rest, other.words.slice(start).reverse()));
      const end = words.length - Math.min(rest.length - 1, ...ends);
      const parts = [words.slice(0, start), words.slice(start, end), words.slice(end)];
      return [name, parts.map((part) => part.join('')) as NameParts];
    }),
  );
}

/** As people count: 2 comes before 10. */
export const byName = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true });
