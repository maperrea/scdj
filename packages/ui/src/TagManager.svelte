<script lang="ts">
  // Creating, renaming, recolouring, moving, merging and deleting tags, a tree (a section of
  // the settings dialog). Tags are re-parented by dragging a row's grip onto another row.
  import { onDestroy } from 'svelte';
  import { errorMessage, type ScdjBackend } from '@scdj/backend';
  import type { TagDto } from '@scdj/types';
  import EditableName from './EditableName.svelte';
  import { chipStyle, TAG_COLORS, tags } from './tags.svelte';
  import { notify } from './toasts.svelte';

  let {
    backend,
    onchanged,
  }: {
    backend: ScdjBackend;
    /**
     * Called after each successful change; `remap` says which tag ids went where (`null`: removed).
     * `structural`: a tag was moved, merged or deleted.
     */
    onchanged?: (remap?: Map<string, string | null>, structural?: boolean) => void;
  } = $props();

  /** The drop target of the "Top level" strip. */
  const TOP = '@top';
  /** Pointer travel (px) before a press on a grip turns into a drag. */
  const DRAG_THRESHOLD = 5;

  /** Whose colour choices are open. */
  let picking = $state<string | null>(null);
  /** The delete or merge waiting for a yes. */
  let pending = $state<{ kind: 'delete' | 'merge'; id: string; targetId?: string } | null>(null);
  /** The tag whose more controls are open (one at a time). */
  let expanded = $state<string | null>(null);
  /** The tag a child is being typed for. */
  let addingTo = $state<string | null>(null);
  let childName = $state('');
  let newRoot = $state('');
  /** The tag being dragged (once the press travelled), where the pointer is, and where a drop would go. */
  let dragging = $state<{ id: string; x: number; y: number } | null>(null);
  let over = $state<string | null>(null);
  let press: { id: string; x: number; y: number } | null = null;

  /** Runs a change; a refusal shows as an error toast. The tags are read again either way. */
  async function run(
    change: () => Promise<unknown>,
    what: string,
    remap?: Map<string, string | null>,
    structural = false,
  ): Promise<boolean> {
    let ok = false;
    try {
      await change();
      ok = true;
    } catch (e) {
      notify('error', `Couldn't ${what}: ${errorMessage(e)}`);
    }
    // Told first: a view of a merged tag moves to the target before the source is gone.
    if (ok) onchanged?.(remap, structural);
    await tags.load(backend);
    return ok;
  }

  async function addChild(parent: TagDto) {
    const name = childName.trim();
    if (!name) return;
    if (await run(() => backend.createTag(parent.id, name, null), 'create the tag')) {
      childName = '';
      addingTo = null;
    }
  }

  async function addRoot() {
    const name = newRoot.trim();
    if (!name) return;
    if (await run(() => backend.createTag(null, name, null), 'create the tag')) newRoot = '';
  }

  function onEnter(e: KeyboardEvent, action: () => void) {
    if (e.key === 'Enter') {
      e.preventDefault();
      action();
    }
  }

  const focusOnMount = (node: HTMLInputElement) => node.focus();

  async function confirm() {
    const p = pending;
    pending = null;
    if (!p) return;
    if (p.kind === 'delete') {
      // The tag and everything below it go.
      const remap = new Map<string, string | null>([...tags.subtree(p.id)].map((id) => [id, null]));
      await run(() => backend.deleteTag(p.id), 'delete the tag', remap, true);
    } else if (p.targetId) {
      await run(
        () => backend.mergeTags(p.id, p.targetId!),
        'merge the tags',
        new Map([[p.id, p.targetId!]]),
        true,
      );
    }
  }

  function plural(n: number, word: string): string {
    return `${n} ${word}${n === 1 ? '' : 's'}`;
  }

  /** What the confirmation row says. */
  function question(p: NonNullable<typeof pending>): string {
    const tag = tags.tagById(p.id);
    if (p.kind === 'delete') {
      const below = tags.subtree(p.id).size - 1;
      const withChildren = below > 0 ? ` and its ${plural(below, 'tag')} below it` : '';
      const tracks = tag?.trackCount ?? 0;
      const untag =
        tracks > 0 ? ` ${below > 0 ? 'They are' : 'It is'} removed from ${plural(tracks, 'track')}.` : '';
      return `Delete ${tag?.name}${withChildren}?${untag}`;
    }
    const children = tags.children(p.id).length;
    const moved = children > 0 ? ` Its ${plural(children, 'child tag')} move under it.` : '';
    return `Merge ${tag?.name} into ${tags.path(p.targetId ?? '')}? Its ${plural(tag?.trackCount ?? 0, 'track')} get the other tag.${moved} ${tag?.name} is removed.`;
  }

  /** Which sibling of the tag has the number key, to show next to it. */
  function holder(tag: TagDto, digit: number): TagDto | undefined {
    return tags.children(tag.parentId).find((t) => t.hotkey === String(digit));
  }

  // ---- Drag to re-parent (pointer events: HTML5 drag and drop doesn't work in WebKitGTK) ----

  function startDrag(e: PointerEvent, tag: TagDto) {
    if (e.button !== 0 || !e.isPrimary) return;
    e.preventDefault();
    endDrag();
    press = { id: tag.id, x: e.clientX, y: e.clientY };
    window.addEventListener('pointermove', onMove, true);
    window.addEventListener('pointerup', onUp, true);
    window.addEventListener('pointercancel', onUp, true);
    window.addEventListener('keydown', onKey, true);
    window.addEventListener('blur', endDrag);
  }

  /** Where dropping on the element under the pointer would put the dragged tag; `null`: nowhere. */
  function targetAt(x: number, y: number, id: string): string | null {
    const target = document.elementFromPoint(x, y)?.closest<HTMLElement>('[data-tag-drop]')?.dataset.tagDrop;
    if (!target) return null;
    const current = tags.tagById(id)?.parentId ?? TOP;
    if (target === current) return null;
    // Not into itself or something below it.
    if (target !== TOP && tags.isInside(target, id)) return null;
    return target;
  }

  function onMove(e: PointerEvent) {
    if (!press) return;
    // The button was released somewhere we didn't hear about: no drag.
    if (!(e.buttons & 1)) {
      endDrag();
      return;
    }
    if (!dragging) {
      if (Math.hypot(e.clientX - press.x, e.clientY - press.y) < DRAG_THRESHOLD) return;
      window.getSelection()?.removeAllRanges();
    }
    dragging = { id: press.id, x: e.clientX, y: e.clientY };
    over = targetAt(e.clientX, e.clientY, press.id);
  }

  function onUp(e: PointerEvent) {
    const drop = dragging && e.type === 'pointerup' && e.button === 0 ? { id: dragging.id, to: over } : null;
    endDrag();
    if (drop?.to) {
      const parentId = drop.to === TOP ? null : drop.to;
      void run(() => backend.moveTag(drop.id, parentId), 'move the tag', undefined, true);
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    e.stopPropagation();
    endDrag();
  }

  function endDrag() {
    press = null;
    dragging = null;
    over = null;
    window.removeEventListener('pointermove', onMove, true);
    window.removeEventListener('pointerup', onUp, true);
    window.removeEventListener('pointercancel', onUp, true);
    window.removeEventListener('keydown', onKey, true);
    window.removeEventListener('blur', endDrag);
  }

  onDestroy(endDrag);
</script>

{#snippet colors(id: string, current: string | null, set: (color: string | null) => void)}
  <button
    class="swatch"
    class:none={!current}
    style={chipStyle(current)}
    title="Colour"
    aria-label="Colour"
    onclick={() => (picking = picking === id ? null : id)}
  ></button>
  {#if picking === id}
    <span class="palette">
      <button class="swatch none" title="No colour" aria-label="No colour" onclick={() => set(null)}></button>
      {#each TAG_COLORS as color (color)}
        <button
          class="swatch"
          style={chipStyle(color)}
          title={color}
          aria-label={color}
          onclick={() => set(color)}
        ></button>
      {/each}
    </span>
  {/if}
{/snippet}

{#snippet confirmRow(p: NonNullable<typeof pending>)}
  <div class="confirm" role="alert">
    <span>{question(p)}</span>
    <button class="button danger" onclick={confirm}>{p.kind === 'merge' ? 'Merge' : 'Delete'}</button>
    <button class="button" onclick={() => (pending = null)}>Cancel</button>
  </div>
{/snippet}

{#if tags.list.length === 0}
  <p class="hint">
    No tags yet. Tags form a tree: Set position can hold opener, peak and closer; Techno can hold Hard Techno.
  </p>
{/if}

<div class="tree" class:dragging={!!dragging}>
  <div class="strip" class:over={over === TOP} data-tag-drop={TOP}>Top level (drop a tag here)</div>

  {#each tags.preorder as tag (tag.id)}
    {@const depth = tags.ancestry(tag.id).length - 1}
    <div
      class="row"
      class:over={over === tag.id}
      class:dragged={dragging?.id === tag.id}
      style:padding-left="{Math.min(depth, 8) * 16}px"
      data-tag-drop={tag.id}
    >
      <div class="line main">
        <span
          class="grip"
          role="presentation"
          title="Drag onto another tag to move it there"
          onpointerdown={(e) => startDrag(e, tag)}>⋮⋮</span
        >
        {@render colors(tag.id, tag.color, (color) => {
          picking = null;
          void run(() => backend.setTagColor(tag.id, color), 'change the colour');
        })}
        <span class="name">
          <EditableName
            value={tag.name}
            label="Tag name"
            onsave={(name) => run(() => backend.renameTag(tag.id, name), 'rename the tag')}
          />
        </span>
        <span class="count" title="Tracks with this tag or a tag below it">{tag.trackCount}</span>
        {#if tag.parentId}
          <select
            class="key"
            title="Number key"
            aria-label="Number key"
            value={tag.hotkey ?? ''}
            onchange={async (e) => {
              const select = e.currentTarget;
              const ok = await run(
                () => backend.setTagHotkey(tag.id, select.value || null),
                'change the key',
              );
              // A refusal leaves the stored key: show it again.
              if (!ok) select.value = tag.hotkey ?? '';
            }}
          >
            <option value="">–</option>
            {#each [1, 2, 3, 4, 5, 6, 7, 8, 9] as digit (digit)}
              {@const other = holder(tag, digit)}
              <option value={String(digit)}
                >{digit}{other && other.id !== tag.id ? ` (${other.name})` : ''}</option
              >
            {/each}
          </select>
        {/if}
        <button
          class="mini"
          class:on={expanded === tag.id}
          title="More"
          aria-label="More"
          aria-expanded={expanded === tag.id}
          onclick={() => (expanded = expanded === tag.id ? null : tag.id)}>⋯</button
        >
      </div>
      {#if expanded === tag.id}
        {@const subtree = tags.subtree(tag.id)}
        <div class="line more">
          <label
            class="check"
            title="A track can have only one of this tag's children (e.g. opener, peak, closer)"
          >
            <input
              type="checkbox"
              checked={tag.childrenExclusive}
              onchange={async (e) => {
                const box = e.currentTarget;
                const ok = await run(
                  () => backend.setTagChildrenExclusive(tag.id, box.checked),
                  'change the tag',
                );
                if (!ok) box.checked = tag.childrenExclusive;
              }}
            />
            Only one child per track
          </label>
          <button
            class="button"
            onclick={() => {
              addingTo = addingTo === tag.id ? null : tag.id;
              childName = '';
            }}>Add child</button
          >
          <select
            title="Move under another tag"
            aria-label="Move under another tag"
            value=""
            onchange={(e) => {
              const select = e.currentTarget;
              const target = select.value;
              select.value = '';
              if (target)
                void run(
                  () => backend.moveTag(tag.id, target === TOP ? null : target),
                  'move the tag',
                  undefined,
                  true,
                );
            }}
          >
            <option value="">Move to…</option>
            {#if tag.parentId}<option value={TOP}>Top level</option>{/if}
            {#each tags.preorder.filter((t) => !subtree.has(t.id) && t.id !== tag.parentId) as target (target.id)}
              <option value={target.id}>{tags.path(target.id)}</option>
            {/each}
          </select>
          <select
            title="Merge into another tag"
            aria-label="Merge into another tag"
            value=""
            onchange={(e) => {
              const targetId = e.currentTarget.value;
              e.currentTarget.value = '';
              if (targetId) pending = { kind: 'merge', id: tag.id, targetId };
            }}
          >
            <option value="">Merge into…</option>
            {#each tags.preorder.filter((t) => !subtree.has(t.id)) as target (target.id)}
              <option value={target.id}>{tags.path(target.id)}</option>
            {/each}
          </select>
          <button
            class="button danger"
            title="Delete the tag"
            onclick={() => (pending = { kind: 'delete', id: tag.id })}>Delete</button
          >
        </div>
      {/if}
      {#if pending && pending.id === tag.id}{@render confirmRow(pending)}{/if}
      {#if addingTo === tag.id}
        <div class="line add">
          <input
            class="new"
            placeholder="New tag under {tag.name}"
            maxlength="64"
            spellcheck="false"
            bind:value={childName}
            use:focusOnMount
            onkeydown={(e) => {
              onEnter(e, () => void addChild(tag));
              if (e.key === 'Escape') {
                e.stopPropagation();
                addingTo = null;
              }
            }}
          />
          <button class="button" onclick={() => addChild(tag)}>Add</button>
        </div>
      {/if}
    </div>
  {/each}
</div>

<div class="line new-root">
  <input
    class="new"
    placeholder="New top-level tag"
    maxlength="64"
    spellcheck="false"
    bind:value={newRoot}
    onkeydown={(e) => onEnter(e, () => void addRoot())}
  />
  <button class="button" onclick={addRoot}>Add tag</button>
</div>

{#if dragging}
  <div class="ghost" style:left="{dragging.x + 12}px" style:top="{dragging.y + 8}px">
    {tags.tagById(dragging.id)?.name}
  </div>
{/if}

<style>
  .hint {
    margin: 0 0 10px;
    color: var(--text-dim);
    font-size: 12px;
  }
  .tree {
    margin-bottom: 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .tree.dragging {
    user-select: none;
    cursor: grabbing;
  }
  .row {
    padding-top: 2px;
    padding-bottom: 2px;
    padding-right: 6px;
    border-top: 1px solid transparent;
    border-bottom: 1px solid transparent;
  }
  .row.over,
  .strip.over {
    background: var(--accent-soft);
    outline: 1px solid var(--accent);
    outline-offset: -1px;
  }
  .row.dragged {
    opacity: 0.5;
  }
  .strip {
    padding: 4px 8px;
    font-size: 11px;
    color: var(--text-faint);
    border-bottom: 1px dashed var(--border);
  }
  .grip {
    flex: none;
    padding: 0 2px 0 6px;
    color: var(--text-faint);
    cursor: grab;
    user-select: none;
    touch-action: none;
    letter-spacing: -2px;
  }
  .grip:hover {
    color: var(--text);
  }
  .ghost {
    position: fixed;
    z-index: 100;
    padding: 3px 10px;
    border-radius: 11px;
    background: var(--bg-elev);
    border: 1px solid var(--accent);
    font-size: 12px;
    pointer-events: none;
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 2px 0;
  }
  .line.main {
    flex-wrap: nowrap;
  }
  .line.more,
  .line.add {
    padding-left: 24px;
  }
  .name {
    display: flex;
    flex: 1;
    min-width: 140px;
  }
  select.key {
    flex: none;
    width: 64px;
  }
  .mini.on {
    color: var(--text);
    background: var(--bg-hover);
  }
  .new-root {
    margin-top: 4px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--text-dim);
    cursor: pointer;
  }
  .count {
    flex: none;
    min-width: 28px;
    text-align: right;
    font-size: 12px;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  select {
    max-width: 120px;
    padding: 2px 4px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    font-size: 12px;
  }
  .swatch {
    --chip: transparent;
    width: 16px;
    height: 16px;
    padding: 0;
    flex: none;
    border-radius: 50%;
    border: 1px solid var(--border);
    background: var(--chip);
    cursor: pointer;
  }
  .swatch.none {
    background: repeating-linear-gradient(
      45deg,
      var(--bg-elev-2),
      var(--bg-elev-2) 3px,
      var(--border) 3px,
      var(--border) 4px
    );
  }
  .swatch:hover {
    border-color: var(--text);
  }
  .palette {
    display: flex;
    gap: 4px;
    padding: 0 4px;
  }
  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin: 4px 0;
    padding: 6px 8px;
    border-left: 3px solid var(--danger);
    background: rgba(255, 95, 95, 0.08);
    font-size: 12px;
  }
  .confirm span {
    flex: 1;
    min-width: 160px;
  }
  .new {
    flex: 1;
    min-width: 0;
    padding: 4px 8px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    outline: none;
  }
  .new:focus {
    border-color: var(--accent);
  }
  .button {
    padding: 4px 10px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-elev-2);
    font-size: 12px;
    cursor: pointer;
  }
  .button:hover {
    border-color: var(--accent);
  }
  .button.danger {
    border-color: var(--danger);
    color: var(--danger);
  }
  .mini {
    padding: 2px 7px;
    border-radius: var(--radius);
    border: none;
    background: none;
    color: var(--text-dim);
    cursor: pointer;
  }
  .mini:hover {
    color: var(--danger);
    background: var(--bg-hover);
  }
</style>
