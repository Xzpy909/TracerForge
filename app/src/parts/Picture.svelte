<script lang="ts">
  /* Draws a picture, or a part of it. */
  let {
    image,
    area,
  }: {
    image: ImageData;
    area?: { left: number; top: number; width: number; height: number };
  } = $props();

  let canvas: HTMLCanvasElement;

  $effect(() => {
    const { left, top, width, height } = area ?? { left: 0, top: 0, ...sizeOf(image) };
    // Setting a size clears the canvas, so do it only if it changes.
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    canvas.getContext('2d')?.putImageData(image, -left, -top);
  });

  const sizeOf = ({ width, height }: ImageData) => ({ width, height });
</script>

<canvas bind:this={canvas}></canvas>

<style>
  canvas {
    display: block;
    width: 100%;
    height: 100%;
  }
</style>
