<script lang="ts">
  // A folder path in one line. When there is no room for all of it, the start is cut first, then
  // the folder above the last one: the last folder tells the most. The tooltip has the full path.
  import { splitPath } from './format';

  let { path, title = path }: { path: string; title?: string } = $props();

  let [rest, parent, last] = $derived(splitPath(path));
</script>

<span class="path" {title}>
  <span class="rest" class:long={rest.length > 2}>{rest}</span><span class="parent">{parent}</span><span
    class="last">{last}</span
  >
</span>

<style>
  .path {
    display: flex;
    min-width: 0;
  }
  .path > span {
    min-width: 0;
    white-space: pre;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* Each part gives way only once the one before is as short as it gets. */
  .path > .rest {
    flex: 0 1000000 auto;
  }
  /* Keeps the "…". */
  .path > .rest.long {
    min-width: 1.2em;
  }
  .path > .parent {
    flex: 0 1 auto;
  }
  /* Never shrinks (even a fraction of a pixel would cut it), but leaves room for the "…" before. */
  .path > .last {
    flex: none;
    max-width: calc(100% - 2.4em);
  }
</style>
