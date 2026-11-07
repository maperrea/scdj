<script lang="ts">
  // The user's tags on the selected tracks: click a chip to toggle it. Shown in the detail panel.
  import { errorMessage, type ScdjBackend } from '@scdj/backend';
  import type { TagDto, TrackRow } from '@scdj/types';
  import { bindingFor, formatBinding } from './keybindings.svelte';
  import { chipStyle, tags } from './tags.svelte';
  import { notify } from './toasts.svelte';

  interface Props {
    backend: ScdjBackend;
    /** The tracks the panel acts on: the selection, or the playing track. */
    targets: TrackRow[];
    /** Tags the tag on all targets, or removes it when they all have it. */
    ontoggle: (tag: TagDto) => void;
    /** Opens the tag manager. */
    onmanage: () => void;
  }

  let { backend, targets, ontoggle, onmanage }: Props = $props();

  /** The block a new tag is being typed for: a parent's id, or `TOP` for the top level. */
  const TOP = '';
  /** The deepest level that is still indented further. */
  const MAX_INDENT = 6;
  /** Identifies the "+" row being typed in (a block can hold several rows), and the block's parent. */
  let adding = $state<string | null>(null);
  let addingGroup = TOP;
  let newName = $state('');

  type Segment = { leaves: TagDto[] } | { parent: TagDto };

  /** A block's children in order: runs of consecutive leaves flow in one row, parents get their own line. */
  function segments(parentId: string | null): Segment[] {
    const out: Segment[] = [];
    for (const tag of tags.children(parentId)) {
      if (tags.children(tag.id).length > 0) {
        out.push({ parent: tag });
        continue;
      }
      const last = out[out.length - 1];
      if (last && 'leaves' in last) last.leaves.push(tag);
      else out.push({ leaves: [tag] });
    }
    return out;
  }

  function onChipClick(tag: TagDto) {
    if (tag.parentId) tags.activeParentId = tag.parentId;
    ontoggle(tag);
  }

  function stateOf(tag: TagDto): 'on' | 'partial' | 'off' {
    const have = targets.filter((t) => t.tagIds.includes(tag.id)).length;
    return have === 0 ? 'off' : have === targets.length ? 'on' : 'partial';
  }

  function startAdding(key: string, group: string) {
    adding = key;
    addingGroup = group;
    newName = '';
  }

  async function addTag() {
    const group = addingGroup;
    const name = newName.trim();
    adding = null;
    if (!name) return;
    try {
      await backend.createTag(group === TOP ? null : group, name, null);
    } catch (e) {
      notify('error', `Couldn't create the tag: ${errorMessage(e)}`);
    }
    await tags.load(backend);
  }

  function onAddKeydown(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      e.preventDefault();
      void addTag();
    } else if (e.key === 'Escape') {
      e.stopPropagation();
      adding = null;
    }
  }

  const focusOnMount = (node: HTMLInputElement) => node.focus();
</script>

<section class="tagpanel">
  <h3>
    Tags
    {#if targets.length > 1}<span class="selected">{targets.length} tracks selected</span>{/if}
    <button class="link manage" onclick={onmanage}>Manage tags</button>
  </h3>

  {#if tags.list.length === 0}
    <p class="empty">Tags help you sort tracks by mood, set position, and more.</p>
    <button class="button" onclick={onmanage}>Create a tag</button>
  {:else}
    {#snippet chip(tag: TagDto, numbered: boolean, dim: boolean)}
      {@const state = stateOf(tag)}
      <button
        class="chip {state}"
        style={chipStyle(tags.colorOf(tag.id))}
        aria-pressed={state === 'on' ? 'true' : state === 'partial' ? 'mixed' : 'false'}
        onclick={() => onChipClick(tag)}
      >
        {#if numbered && tag.hotkey}<span class="digit" class:dim>{tag.hotkey}</span>{/if}{tag.name}
      </button>
    {/snippet}
    {#snippet adder(key: string, group: string)}
      {#if adding === key}
        <input
          class="new"
          placeholder="New tag"
          maxlength="64"
          spellcheck="false"
          bind:value={newName}
          use:focusOnMount
          onkeydown={onAddKeydown}
          onblur={() => (adding = null)}
        />
      {:else}
        <button class="chip add" title="New tag" aria-label="New tag" onclick={() => startAdding(key, group)}
          >+</button
        >
      {/if}
    {/snippet}
    {#snippet block(parentId: string | null, depth: number)}
      {@const segs = segments(parentId)}
      {@const group = parentId ?? TOP}
      {@const numbered = parentId !== null}
      {@const active = parentId !== null && tags.active?.id === parentId}
      <div class="block" class:indent={depth >= 1 && depth <= MAX_INDENT} class:active>
        {#each segs as seg, i (i)}
          {#if 'leaves' in seg}
            <div class="chips">
              {#each seg.leaves as tag (tag.id)}
                {@render chip(tag, numbered, !active)}
              {/each}
              {@render adder(`${group}|${i}`, group)}
            </div>
          {:else}
            {@const parent = seg.parent}
            {@const isActive = tags.active?.id === parent.id}
            <div class="chips">
              {@render chip(parent, numbered, !active)}
              {#if parent.childrenExclusive}<span class="marker" title="Only one of these per track"
                  >only one</span
                >{/if}
              {#if isActive && tags.parents.length > 1}
                <span class="marker hint" title="Switches the parent tag of the number keys">
                  {formatBinding(bindingFor('nextTagCategory'))}
                </span>
              {/if}
            </div>
            {@render block(parent.id, depth + 1)}
          {/if}
        {/each}
        {#if !segs.some((s) => 'leaves' in s)}
          <div class="chips">{@render adder(`${group}|end`, group)}</div>
        {/if}
      </div>
    {/snippet}
    {@render block(null, 0)}
  {/if}
</section>

<style>
  .tagpanel {
    margin-top: 18px;
  }
  h3 {
    display: flex;
    align-items: baseline;
    gap: 8px;
    margin: 0 0 8px;
    font-size: 11px;
    font-weight: 600;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--text-faint);
  }
  .selected {
    text-transform: none;
    letter-spacing: 0;
    font-weight: 400;
    color: var(--accent);
  }
  .manage {
    margin-left: auto;
    text-transform: none;
    letter-spacing: 0;
    font-weight: 400;
  }
  .link {
    background: none;
    border: none;
    padding: 0;
    color: var(--accent);
    font-size: 12px;
    cursor: pointer;
  }
  .link:hover {
    text-decoration: underline;
  }
  .empty {
    margin: 0 0 8px;
    font-size: 12px;
    color: var(--text-dim);
    line-height: 1.5;
  }
  .button {
    padding: 6px 10px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    font-size: 12px;
    cursor: pointer;
  }
  .button:hover {
    border-color: var(--accent);
  }
  .block {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin-bottom: 5px;
  }
  .block.indent {
    margin-left: 14px;
    padding: 4px 0 4px 8px;
    border-left: 2px solid transparent;
  }
  .block.active {
    border-left-color: var(--accent);
    background: var(--bg-hover);
    border-radius: 0 var(--radius) var(--radius) 0;
  }
  .marker {
    font-size: 10px;
    color: var(--text-faint);
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }
  .marker.hint {
    font-family: var(--mono);
    text-transform: none;
    padding: 0 4px;
    border: 1px solid var(--border);
    border-radius: 3px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 5px;
  }
  .chip {
    --chip: var(--text-faint);
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 9px;
    border-radius: 11px;
    font-size: 12px;
    color: var(--text-dim);
    background: transparent;
    border: 1px solid color-mix(in srgb, var(--chip) 45%, transparent);
    cursor: pointer;
  }
  .chip:hover {
    color: var(--text);
    border-color: var(--chip);
  }
  .chip.partial {
    color: var(--text);
    background: transparent;
    border-style: dashed;
    border-color: var(--chip);
  }
  /* Filled with the colour (darkened a little so the white text stays readable). */
  .chip.on {
    color: #fff;
    font-weight: 600;
    background: color-mix(in srgb, var(--chip) 70%, #000);
    border-color: var(--chip);
  }
  .chip.on:hover {
    color: #fff;
  }
  .chip.on .digit {
    color: rgba(255, 255, 255, 0.75);
  }
  .chip.add {
    padding: 2px 8px;
    border-style: dashed;
    border-color: var(--border);
    color: var(--text-faint);
  }
  .digit {
    font-family: var(--mono);
    font-size: 10px;
    color: var(--text-faint);
  }
  .digit.dim {
    opacity: 0.5;
  }
  .new {
    width: 110px;
    padding: 2px 8px;
    border-radius: 11px;
    border: 1px solid var(--accent);
    background: var(--bg-elev-2);
    font-size: 12px;
    outline: none;
  }
</style>
