import { expect, test } from 'vitest';
import { modal, openModal } from './modal.svelte';

test('the dialog opened last is the topmost one, in whatever order they close', () => {
  const settings = openModal();
  const log = openModal();
  expect([settings.isTop(), log.isTop()]).toEqual([false, true]);
  log.close();
  expect(settings.isTop()).toBe(true);
  const confirm = openModal();
  settings.close();
  expect(confirm.isTop()).toBe(true);
  confirm.close();
  expect(modal.open).toBe(0);
});
