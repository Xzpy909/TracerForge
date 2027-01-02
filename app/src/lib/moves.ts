/* How jobs change their places. */

export type Move = 'up' | 'down' | 'top' | 'bottom';

/** Moves some of a list, which keep their order among themselves. */
export function moved(ids: number[], picked: number[], where: Move): number[] {
  const isPicked = (id: number) => picked.includes(id);
  const mine = ids.filter(isPicked);
  const others = ids.filter((id) => !isPicked(id));
  if (where === 'top') return [...mine, ...others];
  if (where === 'bottom') return [...others, ...mine];
  const result = where === 'up' ? [...ids] : ids.toReversed();
  for (let place = 1; place < result.length; place++) {
    if (isPicked(result[place]) && !isPicked(result[place - 1])) {
      [result[place - 1], result[place]] = [result[place], result[place - 1]];
    }
  }
  return where === 'up' ? result : result.reverse();
}

/** Puts some of a list before the one at a place, or at the end. */
export function dropped(ids: number[], picked: number[], place: number): number[] {
  const mine = ids.filter((id) => picked.includes(id));
  const isOther = (id: number) => !picked.includes(id);
  return [...ids.slice(0, place).filter(isOther), ...mine, ...ids.slice(place).filter(isOther)];
}
