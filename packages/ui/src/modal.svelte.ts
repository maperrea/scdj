// How many modal dialogs are open: the global keyboard shortcuts stand still while any is.
export const modal = $state({ open: 0 });

/** Marks a dialog as open until the returned function is called (use it with `onMount`: in an `$effect` it would read and write `modal.open` and loop). */
export function trackModal(): () => void {
  modal.open++;
  return () => {
    modal.open--;
  };
}
