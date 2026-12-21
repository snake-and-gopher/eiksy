import { test } from 'node:test';
import assert from 'node:assert/strict';
import { parentDirectory } from '../src/sftpPath.ts';

test('Up preserves paths relative to the SSH login directory', () => {
  for (const [path, parent] of [
    ['.', '..'], ['..', '../..'], ['../..', '../../..'],
    ['./data', '.'], ['data/', '.'], ['../logs', '..'], ['data/.', '.'],
    ['/', '/'], ['/home/', '/'], ['/home/user', '/home']
  ]) assert.equal(parentDirectory(path), parent, path);
});
