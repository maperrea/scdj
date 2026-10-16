<script lang="ts">
  // Creating, renaming, recolouring, merging and deleting tag categories and tags
  // (a section of the settings dialog).
  import { errorMessage, type ScdjBackend } from '@scdj/backend';
  import type { TagCategoryDto, TagDto } from '@scdj/types';
  import EditableName from './EditableName.svelte';
  import { chipStyle, TAG_COLORS, tags } from './tags.svelte';
  import { notify } from './toasts.svelte';

  let {
    backend,
    onchanged,
  }: {
    backend: ScdjBackend;
    /** Called after each successful change; `remap` says which tag ids went where (`null`: removed). */
    onchanged?: (remap?: Map<string, string | null>) => void;
  } = $props();

  /** Whose colour choices are open (a category's or a tag's id). */
  let picking = $state<string | null>(null);
  /** The delete or merge waiting for a yes. */
  let pending = $state<{ kind: 'category' | 'tag' | 'merge'; id: string; targetId?: string } | null>(null);
  let newCategory = $state('');
  const newTags = $state<Record<string, string>>({});

  /** Runs a change; a refusal shows as an error toast. The tags are read again either way. */
  async function run(
    change: () => Promise<unknown>,
    what: string,
    remap?: Map<string, string | null>,
  ): Promise<boolean> {
    let ok = false;
    try {
      await change();
      ok = true;
    } catch (e) {
      notify('error', `Couldn't ${what}: ${errorMessage(e)}`);
    }
    await tags.load(backend);
    if (ok) onchanged?.(remap);
    return ok;
  }

  async function addCategory() {
    const name = newCategory.trim();
    if (!name) return;
    if (await run(() => backend.createTagCategory(name, null, false), 'create the category')) {
      newCategory = '';
    }
  }

  async function addTag(category: TagCategoryDto) {
    const name = (newTags[category.id] ?? '').trim();
    if (!name) return;
    if (await run(() => backend.createTag(category.id, name, null), 'create the tag')) {
      newTags[category.id] = '';
    }
  }

  function onEnter(e: KeyboardEvent, action: () => void) {
    if (e.key === 'Enter') {
      e.preventDefault();
      action();
    }
  }

  async function confirm() {
    const p = pending;
    pending = null;
    if (!p) return;
    if (p.kind === 'category') {
      const gone = tags.categories.find((c) => c.id === p.id)?.tags ?? [];
      const remap = new Map<string, string | null>(gone.map((t) => [t.id, null]));
      await run(() => backend.deleteTagCategory(p.id), 'delete the category', remap);
    } else if (p.kind === 'tag') {
      await run(() => backend.deleteTag(p.id), 'delete the tag', new Map([[p.id, null]]));
    } else if (p.targetId) {
      await run(() => backend.mergeTags(p.id, p.targetId!), 'merge the tags', new Map([[p.id, p.targetId!]]));
    }
  }

  function plural(n: number, word: string): string {
    return `${n} ${word}${n === 1 ? '' : 's'}`;
  }

  /** What the confirmation row says. */
  function question(p: NonNullable<typeof pending>): string {
    if (p.kind === 'category') {
      const category = tags.categories.find((c) => c.id === p.id);
      return `Delete category ${category?.name} and its ${plural(category?.tags.length ?? 0, 'tag')}? They are removed from all tracks.`;
    }
    const tag = tags.tagById(p.id);
    if (p.kind === 'tag') {
      return `Delete tag ${tag?.name}? It is removed from its ${plural(tag?.trackCount ?? 0, 'track')}.`;
    }
    return `Merge ${tag?.name} into ${tags.tagById(p.targetId ?? '')?.name}? Its ${plural(tag?.trackCount ?? 0, 'track')} get the other tag, and ${tag?.name} is removed.`;
  }

  /** Which tag of the category has the number key, to show next to it. */
  function holder(category: TagCategoryDto, digit: number): TagDto | undefined {
    return category.tags.find((t) => t.hotkey === String(digit));
  }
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

{#if tags.categories.length === 0}
  <p class="hint">No categories yet. A category groups tags, like Mood or Set position.</p>
{/if}

{#each tags.categories as category (category.id)}
  <div class="category">
    <div class="line">
      {@render colors(category.id, category.color, (color) => {
        picking = null;
        void run(() => backend.setTagCategoryColor(category.id, color), 'change the colour');
      })}
      <EditableName
        value={category.name}
        label="Category name"
        onsave={(name) => run(() => backend.renameTagCategory(category.id, name), 'rename the category')}
      />
      <label class="check" title="A track can have only one tag of this category (e.g. opener, peak, closer)">
        <input
          type="checkbox"
          checked={category.isExclusive}
          onchange={async (e) => {
            const box = e.currentTarget;
            const ok = await run(
              () => backend.setTagCategoryExclusive(category.id, box.checked),
              'change the category',
            );
            if (!ok) box.checked = category.isExclusive;
          }}
        />
        Only one tag per track
      </label>
      <button
        class="mini"
        title="Delete the category"
        aria-label="Delete the category"
        onclick={() => (pending = { kind: 'category', id: category.id })}>×</button
      >
    </div>
    {#if pending?.kind === 'category' && pending.id === category.id}{@render confirmRow(pending)}{/if}

    {#each category.tags as tag (tag.id)}
      <div class="line tag">
        {@render colors(tag.id, tag.color, (color) => {
          picking = null;
          void run(() => backend.setTagColor(tag.id, color), 'change the colour');
        })}
        <EditableName
          value={tag.name}
          label="Tag name"
          onsave={(name) => run(() => backend.renameTag(tag.id, name), 'rename the tag')}
        />
        <span class="count" title="Tracks with this tag">{tag.trackCount}</span>
        <select
          title="Number key"
          aria-label="Number key"
          value={tag.hotkey ?? ''}
          onchange={async (e) => {
            const select = e.currentTarget;
            const ok = await run(() => backend.setTagHotkey(tag.id, select.value || null), 'change the key');
            // A refusal leaves the stored key: show it again.
            if (!ok) select.value = tag.hotkey ?? '';
          }}
        >
          <option value="">no key</option>
          {#each [1, 2, 3, 4, 5, 6, 7, 8, 9] as digit (digit)}
            {@const other = holder(category, digit)}
            <option value={String(digit)}
              >{digit}{other && other.id !== tag.id ? ` (${other.name})` : ''}</option
            >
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
          {#each tags.categories.filter((c) => c.id === category.id || !c.isExclusive) as other (other.id)}
            <optgroup label={other.name}>
              {#each other.tags.filter((t) => t.id !== tag.id) as target (target.id)}
                <option value={target.id}>{target.name}</option>
              {/each}
            </optgroup>
          {/each}
        </select>
        <button
          class="mini"
          title="Delete the tag"
          aria-label="Delete the tag"
          onclick={() => (pending = { kind: 'tag', id: tag.id })}>×</button
        >
      </div>
      {#if pending && pending.kind !== 'category' && pending.id === tag.id}{@render confirmRow(pending)}{/if}
    {/each}

    <div class="line tag">
      <input
        class="new"
        placeholder="New tag"
        maxlength="64"
        spellcheck="false"
        bind:value={newTags[category.id]}
        onkeydown={(e) => onEnter(e, () => void addTag(category))}
      />
      <button class="button" onclick={() => addTag(category)}>Add</button>
    </div>
  </div>
{/each}

<div class="line new-category">
  <input
    class="new"
    placeholder="New category"
    maxlength="64"
    spellcheck="false"
    bind:value={newCategory}
    onkeydown={(e) => onEnter(e, () => void addCategory())}
  />
  <button class="button" onclick={addCategory}>Add category</button>
</div>

<style>
  .hint {
    margin: 0 0 10px;
    color: var(--text-dim);
    font-size: 12px;
  }
  .category {
    margin-bottom: 12px;
    padding: 8px;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    padding: 2px 0;
  }
  .line.tag {
    padding-left: 18px;
  }
  .new-category {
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
    min-width: 28px;
    text-align: right;
    font-size: 12px;
    color: var(--text-faint);
    font-variant-numeric: tabular-nums;
  }
  select {
    max-width: 110px;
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
