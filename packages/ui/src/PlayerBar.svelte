<script lang="ts">
  import type { PlaybackState, TrackRow } from '@scdj/types';
  import Icon from './Icon.svelte';
  import Waveform from './Waveform.svelte';
  import { artwork, clock } from './format';
  import { bindingFor, formatBinding, type ActionId } from './keybindings.svelte';

  interface Props {
    playback: PlaybackState;
    /** The track being played, if known in the current lists. */
    track: TrackRow | null;
    /** The track's waveform (peaks 0–255), once loaded; the plain bar shows without it. */
    waveform?: number[] | null;
    ontoggle: () => void;
    onstop: () => void;
    /** Play the previous / next track of the queue; the buttons are disabled without them. */
    onprevious?: () => void;
    onnext?: () => void;
    hasPrevious?: boolean;
    hasNext?: boolean;
    /** Jump to a position in the playing track. */
    onseek?: (positionMs: number) => void;
    onopen?: (url: string) => void;
    /** Volume, 0 to 100. */
    volume?: number;
    muted?: boolean;
    /** The volume slider moved (the caller unmutes). */
    onvolume?: (volume: number) => void;
    onmute?: (muted: boolean) => void;
  }

  let {
    playback,
    track,
    waveform = null,
    ontoggle,
    onstop,
    onprevious,
    onnext,
    hasPrevious = false,
    hasNext = false,
    onseek,
    onopen,
    volume = 100,
    muted = false,
    onvolume,
    onmute,
  }: Props = $props();

  // A muted player shows an empty slider; its level comes back on unmuting.
  let shownVolume = $derived(muted ? 0 : volume);

  function volumeFromKey(e: KeyboardEvent) {
    const step = e.key === 'ArrowRight' ? 5 : e.key === 'ArrowLeft' ? -5 : 0;
    if (!step) return;
    e.preventDefault();
    onvolume?.(Math.min(100, Math.max(0, shownVolume + step)));
  }

  let active = $derived(playback.status === 'playing' || playback.status === 'paused');
  let progress = $derived(
    playback.durationMs ? Math.min(100, (playback.positionMs / playback.durationMs) * 100) : 0,
  );
  let seekable = $derived(active && !!playback.durationMs && !!onseek);

  function seekTo(positionMs: number) {
    if (!seekable || !playback.durationMs) return;
    onseek?.(Math.round(Math.min(Math.max(positionMs, 0), playback.durationMs)));
  }

  // A preview plays 30 s of the track, but the waveform covers all of it.
  let showWaveform = $derived(!!waveform?.length && !playback.previewOnly);

  function seekFromPointer(e: PointerEvent) {
    if (e.button !== 0) return;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    if (rect.width <= 0 || !playback.durationMs) return;
    seekTo(((e.clientX - rect.left) / rect.width) * playback.durationMs);
  }

  function seekFromKey(e: KeyboardEvent) {
    const size = e.shiftKey ? 30_000 : 10_000; // as the global hotkeys
    const step = e.key === 'ArrowRight' ? size : e.key === 'ArrowLeft' ? -size : 0;
    if (!step) return;
    e.preventDefault();
    seekTo(playback.positionMs + step);
  }

  let statusText = $derived.by(() => {
    switch (playback.status) {
      case 'loading':
        return 'Loading…';
      case 'ended':
        return 'Finished';
      case 'error':
        return playback.error ?? 'Playback failed';
      default:
        return playback.stream ?? '';
    }
  });

  const keys = (...ids: ActionId[]) => ids.map((id) => formatBinding(bindingFor(id))).join(' ');
  /** A button title with its hotkey, if it has one. */
  const hotkeyTitle = (label: string, id: ActionId) => {
    const key = bindingFor(id);
    return key ? `${label} (${formatBinding(key)})` : label;
  };
  const seekTitle = $derived(
    `Seek (hotkeys: ${keys('seekBack', 'seekForward')} 10 s, ${keys('seekBackLong', 'seekForwardLong')} 30 s, ` +
      `${keys('jump25', 'jump50', 'jump75')} for 25 50 75 %, ${keys('skipIntro')} skips the intro)`,
  );
</script>

<footer class="player" class:empty={!playback.trackId}>
  <div class="now">
    <div class="art">
      {#if track?.artworkUrl}
        <img
          src={artwork(track.artworkUrl, 't67x67')}
          alt=""
          draggable="false"
          onerror={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = 'hidden')}
          onload={(e) => ((e.currentTarget as HTMLImageElement).style.visibility = '')}
        />
      {:else}
        <Icon name="disc" size={22} />
      {/if}
    </div>
    <div class="meta">
      {#if track}
        <button
          class="title"
          title="Open on SoundCloud"
          disabled={!track.permalinkUrl || !onopen}
          onclick={() => track.permalinkUrl && onopen?.(track.permalinkUrl)}>{track.title}</button
        >
        <span class="artist">{track.artist}</span>
      {:else if playback.trackId}
        <span class="title">Track {playback.trackId}</span>
      {:else}
        <span class="hint">Double-click a track to play it</span>
      {/if}
    </div>
  </div>

  <div class="transport">
    <div class="buttons">
      <button
        class="small"
        aria-label="Previous track"
        title={hotkeyTitle('Previous', 'previous')}
        disabled={!hasPrevious || !onprevious}
        onclick={onprevious}
      >
        <Icon name="skip-back" size={16} />
      </button>
      <button
        class="main"
        aria-label={playback.status === 'playing' ? 'Pause' : 'Play'}
        title={hotkeyTitle('Play / pause', 'playPause')}
        disabled={!playback.trackId && !track}
        onclick={ontoggle}
      >
        <Icon name={playback.status === 'playing' ? 'pause' : 'play'} size={18} />
      </button>
      <button
        class="small"
        aria-label="Next track"
        title={hotkeyTitle('Next', 'next')}
        disabled={!hasNext || !onnext}
        onclick={onnext}
      >
        <Icon name="skip-forward" size={16} />
      </button>
      <button
        class="small"
        aria-label="Stop"
        title="Stop"
        disabled={!active && playback.status !== 'loading'}
        onclick={onstop}
      >
        <Icon name="stop" size={14} />
      </button>
    </div>
    <div class="timeline">
      <span class="time">{clock(playback.positionMs)}</span>
      <div
        class="seek"
        class:seekable
        role="slider"
        aria-label="Seek"
        title={seekTitle}
        aria-valuenow={playback.positionMs}
        aria-valuemin={0}
        aria-valuemax={playback.durationMs ?? 0}
        aria-valuetext={clock(playback.positionMs)}
        aria-disabled={!seekable}
        tabindex={seekable ? 0 : -1}
        onpointerdown={seekFromPointer}
        onkeydown={seekFromKey}
      >
        {#if showWaveform && waveform}
          <Waveform samples={waveform} {progress} />
        {:else}
          <div class="bar"><div class="fill" style:width="{progress}%"></div></div>
        {/if}
      </div>
      <span class="time">{playback.durationMs ? clock(playback.durationMs) : '–:––'}</span>
    </div>
  </div>

  <div class="info" class:error={playback.status === 'error'} title={statusText}>
    {#if playback.previewOnly}<span class="badge">Preview</span>{/if}
    <span class="status">{statusText}</span>
    <div class="volume">
      <button
        class="small"
        aria-label={muted ? 'Unmute' : 'Mute'}
        title={muted ? 'Unmute' : 'Mute'}
        aria-pressed={muted}
        onclick={() => onmute?.(!muted)}
      >
        <Icon name={muted || volume === 0 ? 'volume-off' : 'volume'} size={16} />
      </button>
      <input
        type="range"
        min="0"
        max="100"
        step="1"
        aria-label="Volume"
        aria-valuetext="{shownVolume}%"
        title="{shownVolume}%"
        value={shownVolume}
        style="--level: {shownVolume / 100}"
        oninput={(e) => onvolume?.(e.currentTarget.valueAsNumber)}
        onkeydown={volumeFromKey}
      />
    </div>
  </div>
</footer>

<style>
  .player {
    height: 76px;
    flex: none;
    display: grid;
    grid-template-columns: minmax(220px, 1fr) minmax(320px, 1.4fr) minmax(220px, 1fr);
    align-items: center;
    gap: 24px;
    padding: 0 20px;
    background: var(--bg-elev);
    border-top: 1px solid var(--border);
  }
  .now {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }
  .art {
    width: 48px;
    height: 48px;
    flex: none;
    border-radius: 4px;
    overflow: hidden;
    background: var(--bg-elev-2);
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-faint);
  }
  .art img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
    gap: 3px;
  }
  .title {
    background: none;
    border: none;
    padding: 0;
    text-align: left;
    font-weight: 600;
    cursor: pointer;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .title:disabled {
    cursor: default;
  }
  .title:not(:disabled):hover {
    text-decoration: underline;
  }
  .artist,
  .hint {
    color: var(--text-dim);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .transport {
    display: flex;
    flex-direction: column;
    gap: 6px;
    align-items: stretch;
  }
  .buttons {
    display: flex;
    justify-content: center;
    gap: 10px;
    align-items: center;
  }
  .main {
    width: 36px;
    height: 36px;
    border-radius: 50%;
    border: none;
    background: var(--text);
    color: var(--bg);
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
  }
  .main:hover:not(:disabled) {
    background: var(--accent);
  }
  .small {
    background: none;
    border: none;
    color: var(--text-dim);
    cursor: pointer;
    display: flex;
    padding: 6px;
  }
  .small:hover:not(:disabled) {
    color: var(--text);
  }
  button:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .timeline {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .time {
    color: var(--text-dim);
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    min-width: 38px;
    text-align: center;
  }
  /* The slider has the same height with the waveform or the plain bar in it. */
  .seek {
    flex: 1;
    min-width: 0;
    height: 24px;
    display: flex;
    align-items: center;
  }
  .seek.seekable {
    cursor: pointer;
  }
  .bar {
    flex: 1;
    height: 4px;
    border-radius: 2px;
    background: var(--bg-elev-2);
    overflow: hidden;
  }
  .fill {
    height: 100%;
    background: var(--accent);
    transition: width 0.2s linear;
  }
  .info {
    display: flex;
    justify-content: flex-end;
    align-items: center;
    gap: 8px;
    color: var(--text-faint);
    font-size: 12px;
    min-width: 0;
  }
  .info.error {
    color: var(--danger);
  }
  .volume {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    margin-left: 8px;
  }
  /* Drawn by hand: the native WebKitGTK slider paints its fill a few pixels past
     the thumb at 100%. The fill ends at the thumb's center (6px in from either end). */
  .volume input {
    width: 90px;
    height: 16px;
    margin: 0;
    background: transparent;
    appearance: none;
    cursor: pointer;
  }
  .volume input::-webkit-slider-runnable-track {
    height: 4px;
    border-radius: 2px;
    background: linear-gradient(
      to right,
      var(--accent) calc(6px + (100% - 12px) * var(--level)),
      var(--bg-hover) 0
    );
  }
  .volume input::-webkit-slider-thumb {
    appearance: none;
    width: 12px;
    height: 12px;
    margin-top: -4px;
    border-radius: 50%;
    background: var(--text);
  }
  .volume input:focus-visible {
    outline: none;
  }
  .volume input:focus-visible::-webkit-slider-thumb {
    box-shadow: 0 0 0 3px var(--accent-soft);
  }
  .status {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .badge {
    font-size: 10px;
    text-transform: uppercase;
    padding: 2px 6px;
    border-radius: 4px;
    color: var(--warn);
    background: rgba(232, 177, 62, 0.12);
  }
</style>
