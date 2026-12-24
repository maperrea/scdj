// The modal dialogs that are open, the topmost last: the global keyboard shortcuts stand still while any is.
const stack = $state<symbol[]>([]);

export const modal = {
  get open(): number {
    return stack.length;
  },
};

/** Registers a dialog until `close` is called (from `onMount`: in an `$effect` it would read and write the stack and loop). */
export function openModal(): { isTop: () => boolean; close: () => void } {
  const id = Symbol();
  stack.push(id);
  return {
    isTop: () => stack[stack.length - 1] === id,
    close: () => {
      stack.splice(stack.indexOf(id), 1);
    },
  };
}
