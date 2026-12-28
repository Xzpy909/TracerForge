export interface MenuItem {
  text: string;
  /** Text at the right side. */
  note?: string;
  isTicked?: boolean;
  isDisabled?: boolean;
  /** Whether a line separates it from the items before. */
  hasLine?: boolean;
  items?: MenuItem[];
  /** Whether the menu stays open, to choose several items. */
  staysOpen?: boolean;
  run?: () => void;
}

/** Puts items with the names of submenus into those submenus. */
export function grouped(list: { path: string[]; item: MenuItem }[]): MenuItem[] {
  const root: MenuItem[] = [];
  for (const { path, item } of list) {
    let level = root;
    for (const text of path) {
      let menu = level.find((other) => other.items && other.text === text);
      if (!menu) level.push((menu = { text, items: [] }));
      menu.isTicked ||= item.isTicked;
      level = menu.items!;
    }
    level.push(item);
  }
  return root;
}
