<script lang="ts">
  import { onMount } from 'svelte';

  // Draws a waveform as bars on the pixel grid of the screen. The seek slider around it
  // (PlayerBar) handles pointer, keys, and focus.
  interface Props {
    /** Peak heights, 0–255. */
    samples: number[];
    /** How much has been played, 0–100. */
    progress: number;
  }

  let { samples, progress }: Props = $props();

  /** Bar and gap widths in CSS px (scaled to whole device pixels when drawing). */
  const BAR = 2;
  const GAP = 1;
  /** Bars never get shorter than this (device px), so silence still shows a line. */
  const MIN_HEIGHT = 2;

  let canvas = $state<HTMLCanvasElement>();
  let box = $state({ width: 0, height: 0 });
  let ratio = $state(1);

  onMount(() => {
    if (!canvas?.parentElement) return;
    ratio = window.devicePixelRatio || 1;
    const observer = new ResizeObserver(([entry]) => {
      box = { width: entry.contentRect.width, height: entry.contentRect.height };
    });
    observer.observe(canvas.parentElement);
    // The ratio changes when the window moves to another screen or the page is zoomed; the
    // query only matches the current ratio, so it is made again after each change.
    let unwatch = () => {};
    const watch = () => {
      const query = window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
      const changed = () => {
        ratio = window.devicePixelRatio || 1;
        watch();
      };
      query.addEventListener('change', changed, { once: true });
      unwatch = () => query.removeEventListener('change', changed);
    };
    watch();
    return () => {
      observer.disconnect();
      unwatch();
    };
  });

  /** The canvas in whole device pixels, and the bars on that grid. */
  let layout = $derived.by(() => {
    const width = Math.round(box.width * ratio);
    const height = Math.round(box.height * ratio);
    const bar = Math.max(1, Math.round(BAR * ratio));
    const gap = Math.max(1, Math.round(GAP * ratio));
    const count = Math.floor((width + gap) / (bar + gap));
    // Centre the bars in the width left over.
    const offset = Math.max(0, Math.floor((width - (count * (bar + gap) - gap)) / 2));
    return { width, height, bar, gap, count, offset };
  });

  /** One height per bar: the mean of the samples in the bar's share of the track. */
  let bars = $derived.by(() => {
    const count = layout.count;
    if (count <= 0) return [];
    return Array.from({ length: count }, (_, i) => {
      const from = Math.floor((i * samples.length) / count);
      const to = Math.min(samples.length, Math.max(from + 1, Math.floor(((i + 1) * samples.length) / count)));
      let sum = 0;
      for (let j = from; j < to; j++) sum += samples[j];
      return sum / (to - from) / 255;
    });
  });

  $effect(() => {
    const { width, height, bar, gap, offset } = layout;
    if (!canvas || bars.length === 0) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    // Setting the size also clears the canvas. The CSS size is the bitmap's, so one canvas
    // pixel is one device pixel.
    canvas.width = width;
    canvas.height = height;
    canvas.style.width = `${width / ratio}px`;
    canvas.style.height = `${height / ratio}px`;
    // Colours come from the theme's variables each time, so they are always current.
    const style = getComputedStyle(canvas);
    const played = style.getPropertyValue('--accent').trim() || '#ff5500';
    const unplayed = style.getPropertyValue('--text-faint').trim() || '#888888';
    const playedBars = (progress / 100) * bars.length;
    bars.forEach((peak, i) => {
      const barHeight = Math.min(height, Math.max(MIN_HEIGHT, Math.round(peak * height)));
      const y = Math.floor((height - barHeight) / 2);
      const x = offset + i * (bar + gap);
      // The bar that holds the position is split: the played part in the accent colour.
      const fraction = Math.min(Math.max(playedBars - i, 0), 1);
      const split = x + Math.round(bar * fraction);
      ctx.fillStyle = played;
      if (split > x) ctx.fillRect(x, y, split - x, barHeight);
      ctx.fillStyle = unplayed;
      if (split < x + bar) ctx.fillRect(split, y, x + bar - split, barHeight);
    });
  });
</script>

<div class="wave">
  <canvas bind:this={canvas}></canvas>
</div>

<style>
  .wave {
    position: relative;
    width: 100%;
    height: 100%;
  }
  canvas {
    position: absolute;
    left: 0;
    top: 0;
    display: block;
    pointer-events: none;
  }
</style>
