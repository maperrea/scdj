// The value filter (BPM, key, energy, rating limits) the track table is filtered by: one
// global filter, kept across views until cleared, like the tag filter in the tag store.
import { activeFields, emptyValueFilter, filterKey, type ValueFilterState } from './valueFilter';

class ValueFilterStore {
  filter = $state<ValueFilterState>(emptyValueFilter());
  /** Where the filter popover is open (`null`: closed); it outlives the button that opens it. */
  popover = $state<{ x: number; y: number } | null>(null);
  /** The fields with a limit set. */
  fields = $derived(activeFields(this.filter));
  /** How many fields are limited. */
  activeCount = $derived(this.fields.length);
  /** A string that changes when the filter does (empty: no filter). */
  filterKey = $derived(filterKey(this.filter));

  clear() {
    this.filter = emptyValueFilter();
  }
}

export const valueFilter = new ValueFilterStore();
