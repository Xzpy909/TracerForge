<script lang="ts">
  /* A number with a slider next to it, if its range is known. */
  let {
    label,
    value,
    range,
    slider = range,
    hasSlider = true,
    onchange,
  }: {
    label: string;
    value: number;
    range?: number[];
    /** What the slider covers, if not the whole range. */
    slider?: number[];
    hasSlider?: boolean;
    onchange: (value: number) => void;
  } = $props();

  const [low, high, step] = $derived(range ?? []);

  function type(event: Event & { currentTarget: HTMLInputElement }) {
    const number = event.currentTarget.valueAsNumber;
    const limited = Math.min(high ?? Infinity, Math.max(low ?? -Infinity, number));
    if (Number.isFinite(number)) onchange(limited);
    // Shows the value that counts, even if it is the same as before.
    event.currentTarget.value = String(Number.isFinite(number) ? limited : value);
  }
</script>

<div class={{ slider: hasSlider }}>
  {#if hasSlider}
    <input
      type="range"
      aria-label={label}
      min={slider?.[0]}
      max={slider?.[1]}
      step={slider?.[2]}
      {value}
      oninput={(event) => onchange(event.currentTarget.valueAsNumber)}
    />
  {/if}
  <input
    class="mono"
    type="number"
    aria-label={label}
    min={low}
    max={high}
    step={step ?? 'any'}
    {value}
    onchange={type}
  />
</div>

<style>
  div {
    display: grid;
    grid-template-columns: 96px;
    align-items: center;
    gap: 10px;
  }

  .slider {
    grid-template-columns: minmax(0, 1fr) 62px;
  }
</style>
