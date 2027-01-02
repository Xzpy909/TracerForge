<script lang="ts" module>
  const PATHS = {
    first: 'm11 6-6 6 6 6M19 6l-6 6 6 6',
    back: 'm15 6-6 6 6 6',
    play: 'M7 5v14l12-7z',
    pause: 'M8 5v14M16 5v14',
    next: 'm9 6 6 6-6 6',
    last: 'm5 6 6 6-6 6M13 6l6 6-6 6',
    start: 'M14.5 5h-5v14h5',
    end: 'M9.5 5h5v14h-5',
    trash: 'M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13',
    star: 'm12 3.5 2.6 5.4 5.9.8-4.3 4.1 1 5.9L12 16.9l-5.2 2.8 1-5.9L3.5 9.7l5.9-.8z',
    up: 'm6 15 6-6 6 6',
    down: 'm6 9 6 6 6-6',
    edit: 'M4 20h4L19 9l-4-4L4 16zM13 7l4 4',
    again: 'M19 12a7 7 0 1 1-2.2-5.1M19 4v4h-4',
    tick: 'm5 12.5 4.5 4.5L19 7.5',
    more: 'M6 12h.01M12 12h.01M18 12h.01',
    close: 'M6 6l12 12M18 6 6 18',
    minimize: 'M6 12h12',
    maximize: 'M7 7h10v10H7z',
  };
  export type IconName = keyof typeof PATHS;
</script>

<script lang="ts">
  let { name, size = 16, isFilled = false }: { name: IconName; size?: number; isFilled?: boolean } =
    $props();
</script>

<svg
  viewBox="0 0 24 24"
  width={size}
  height={size}
  fill={isFilled ? 'currentColor' : 'none'}
  aria-hidden="true"
>
  <path d={PATHS[name]} />
</svg>

<style>
  svg {
    display: block;
    flex: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>
