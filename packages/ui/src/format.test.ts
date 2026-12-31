import { expect, test } from 'vitest';
import { splitPath } from './format';

test('a path is split so that its last folders can be kept', () => {
  expect(splitPath('/home/me/Music/Set')).toEqual(['/home/me', '/Music', '/Set']);
  expect(splitPath('/home/me/Music/Set/')).toEqual(['/home/me', '/Music', '/Set/']);
  expect(splitPath('Music/Set')).toEqual(['', 'Music', '/Set']);
  expect(splitPath('/Set')).toEqual(['', '', '/Set']);
  expect(splitPath('Set')).toEqual(['', '', 'Set']);
  expect(splitPath('C:\\Music\\Set')).toEqual(['C:', '\\Music', '\\Set']);
  for (const path of ['/', '', '//nas/a b/c', '/a//b/ c ']) expect(splitPath(path).join('')).toBe(path);
});
