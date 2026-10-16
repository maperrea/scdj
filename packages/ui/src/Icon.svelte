<script lang="ts">
  // Small inline icons (Lucide-style strokes), so the app needs no icon font.
  type Name =
    | 'play'
    | 'pause'
    | 'stop'
    | 'skip-back'
    | 'skip-forward'
    | 'download'
    | 'link'
    | 'search'
    | 'heart'
    | 'list'
    | 'disc'
    | 'logout'
    | 'login'
    | 'folder'
    | 'refresh'
    | 'x'
    | 'user'
    | 'external'
    | 'settings'
    | 'activity'
    | 'inbox'
    | 'check'
    | 'dot'
    | 'tag'
    | 'chevron'
    | 'plus'
    | 'panel'
    | 'image'
    | 'volume'
    | 'volume-off'
    | 'columns'
    | 'star'
    | 'star-fill';

  let { name, size = 16 }: { name: Name; size?: number } = $props();

  const paths: Record<Name, string> = {
    play: 'M7 4.5v15l12-7.5z',
    pause: 'M7 4h3.5v16H7zM13.5 4H17v16h-3.5z',
    stop: 'M6 6h12v12H6z',
    'skip-back': 'M6 5h2v14H6zM19 5v14L9 12z',
    'skip-forward': 'M16 5h2v14h-2zM5 5v14l10-7z',
    download: 'M12 4v11m0 0-4.5-4.5M12 15l4.5-4.5M5 19h14',
    link: 'M10 14a4 4 0 0 0 5.66 0l3-3a4 4 0 0 0-5.66-5.66l-1 1M14 10a4 4 0 0 0-5.66 0l-3 3a4 4 0 0 0 5.66 5.66l1-1',
    search: 'M11 18a7 7 0 1 0 0-14 7 7 0 0 0 0 14zm9 2-4-4',
    heart: 'M12 20s-7-4.35-7-10a4 4 0 0 1 7-2.65A4 4 0 0 1 19 10c0 5.65-7 10-7 10z',
    list: 'M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01',
    disc: 'M12 21a9 9 0 1 0 0-18 9 9 0 0 0 0 18zm0-6a3 3 0 1 0 0-6 3 3 0 0 0 0 6z',
    logout: 'M15 4h4v16h-4M10 8l-4 4 4 4M6 12h10',
    login: 'M15 4h4v16h-4M10 8l4 4-4 4M14 12H4',
    folder: 'M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z',
    refresh: 'M20 11a8 8 0 0 0-14.9-3M4 5v3h3M4 13a8 8 0 0 0 14.9 3M20 19v-3h-3',
    x: 'M6 6l12 12M18 6 6 18',
    user: 'M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8zm-7 8a7 7 0 0 1 14 0',
    external: 'M14 4h6v6M20 4l-9 9M18 14v5H5V6h5',
    settings:
      'M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6zM19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z',
    activity: 'M22 12h-4l-3 9L9 3l-3 9H2',
    inbox: 'M3 13h5l2 3h4l2-3h5M5.5 5h13L21 13v6H3v-6z',
    check: 'M5 12.5 10 17.5 19 7',
    dot: 'M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z',
    tag: 'M3 12V4h8l10 10-8 8zM7.5 8.5h.01',
    chevron: 'M9 6l6 6-6 6',
    plus: 'M12 5v14M5 12h14',
    panel: 'M4 5h16v14H4zM15 5v14',
    image: 'M4 5h16v14H4zM4 16l5-5 4 4 2-2 5 5M15.5 9.5h.01',
    volume: 'M11 5 6 9H2v6h4l5 4zM15.5 8.5a5 5 0 0 1 0 7M19 5a10 10 0 0 1 0 14',
    'volume-off': 'M11 5 6 9H2v6h4l5 4zM22 9l-6 6M16 9l6 6',
    columns: 'M4 5h16v14H4zM9.5 5v14M14.5 5v14',
    star: 'M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9L12 16.9 6.8 19.7l1-5.9L3.5 9.7l5.9-.8z',
    'star-fill': 'M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.9L12 16.9 6.8 19.7l1-5.9L3.5 9.7l5.9-.8z',
  };
  const filled = new Set<Name>(['play', 'pause', 'stop', 'skip-back', 'skip-forward', 'dot', 'star-fill']);
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill={filled.has(name) ? 'currentColor' : 'none'}
  stroke={filled.has(name) ? 'none' : 'currentColor'}
  stroke-width="2"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <path d={paths[name]} />
</svg>
