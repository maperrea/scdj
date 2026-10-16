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

  /** The category a new tag is being typed for. */
  let adding = $state<string | null>(null);
  let newName = $state('');

  function stateOf(tag: TagDto): 'on' | 'partial' | 'off' {
    const have = targets.filter((t) => t.tagIds.includes(tag.id)).length;
    return have === 0 ? 'off' : have === targets.length ? 'on' : 'partial';
  }

  function startAdding(categoryId: string) {
    adding = categoryId;
    newName = '';
  }

  async function addTag(categoryId: string) {
    const name = newName.trim();
    adding = null;
    if (!name) return;
    try {
      await backend.createTag(categoryId, name, null);
    } catch (e) {
      notify('error', `Couldn't create the tag: ${errorMessage(e)}`);
    }
    await tags.load(backend);
  }

  function onAddKeydown(e: KeyboardEvent, categoryId: string) {
    if (e.key === 'Enter') {
      e.preventDefault();
      void addTag(categoryId);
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

  {#if tags.categories.length === 0}
    <p class="empty">Tags help you sort tracks by mood, set position, and more.</p>
    <button class="button" onclick={onmanage}>Create a category</button>
  {:else}
    {#each tags.categories as category (category.id)}
      {@const active = tags.active?.id === category.id}
      <div class="category" class:active>
        <div class="name">
          <button
            class="cat"
            title="Make this the category of the number keys"
            onclick={() => (tags.activeCategoryId = category.id)}>{category.name}</button
          >
          {#if category.isExclusive}<span class="marker" title="Only one tag per track">exclusive</span>{/if}
          {#if active && tags.categories.length > 1}
            <span class="marker hint" title="Switches the category of the number keys">
              {formatBinding(bindingFor('nextTagCategory'))}
            </span>
          {/if}
        </div>
        <div class="chips">
          {#each category.tags as tag (tag.id)}
            {@const state = stateOf(tag)}
            <button
              class="chip {state}"
              style={chipStyle(tag.color, category.color)}
              aria-pressed={state === 'on' ? 'true' : state === 'partial' ? 'mixed' : 'false'}
              onclick={() => ontoggle(tag)}
            >
              {#if tag.hotkey}<span class="digit">{tag.hotkey}</span>{/if}{tag.name}
            </button>
          {/each}
          {#if adding === category.id}
            <input
              class="new"
              placeholder="New tag"
              maxlength="64"
              spellcheck="false"
              bind:value={newName}
              use:focusOnMount
              onkeydown={(e) => onAddKeydown(e, category.id)}
              onblur={() => (adding = null)}
            />
          {:else}
            <button
              class="chip add"
              title="New tag"
              aria-label="New tag"
              onclick={() => startAdding(category.id)}>+</button
            >
          {/if}
        </div>
      </div>
    {/each}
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
  .category {
    padding: 6px 8px 8px;
    margin: 0 -8px 4px;
    border-radius: var(--radius);
    border: 1px solid transparent;
  }
  .category.active {
    border-color: var(--border);
    background: var(--bg-hover);
  }
  .name {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 6px;
  }
  .cat {
    background: none;
    border: none;
    padding: 0;
    color: var(--text-dim);
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
  }
  .active .cat {
    color: var(--text);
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
