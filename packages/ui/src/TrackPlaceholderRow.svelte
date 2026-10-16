<script lang="ts">
  import type { ColumnDef } from './trackColumns';

  interface Props {
    /** Position in the list, shown as the row number. */
    index: number;
    columns: ColumnDef[];
    /** The `grid-template-columns` shared with the header. */
    template: string;
  }

  let { index, columns, template }: Props = $props();
</script>

<div class="row placeholder" role="row" aria-busy="true" style:grid-template-columns={template}>
  <span class="num"><span class="index">{index + 1}</span></span>
  <span class="art"></span>
  {#each columns as column (column.id)}
    {#if column.id === 'title'}
      <span class="title"><span class="bar"></span><span class="bar short"></span></span>
    {:else}
      <span></span>
    {/if}
  {/each}
</div>

<style>
  .row {
    display: grid;
    align-items: center;
    gap: 10px;
    height: 44px;
    border-radius: var(--radius);
    margin: 0 6px;
    padding: 0 10px;
    cursor: default;
    outline: none;
  }
  .row:hover {
    background: var(--bg-hover);
  }
  .placeholder .bar {
    display: block;
    height: 9px;
    width: 55%;
    border-radius: 4px;
    background: var(--bg-elev-2);
  }
  .placeholder .bar.short {
    width: 30%;
    margin-top: 5px;
  }
  .num {
    color: var(--text-faint);
    text-align: center;
    font-variant-numeric: tabular-nums;
    display: flex;
    justify-content: center;
  }
  .row:hover .index {
    display: none;
  }
  .art {
    width: 34px;
    height: 34px;
    border-radius: 4px;
    background: var(--bg-elev-2);
    overflow: hidden;
  }
  .title {
    display: flex;
    flex-direction: column;
    min-width: 0;
    gap: 2px;
  }
</style>
