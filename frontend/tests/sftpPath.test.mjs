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

import { FolderTree, sortedEntries, fileSize } from '../src/sftpPath.ts';
const dir=name=>({name,dir:true,size:0});
const file=name=>({name,dir:false,size:15});

test('directories precede naturally sorted files, excluding traversal entries',()=>{
  const entries=sortedEntries([file('a10'),dir('logs'),dir('.'),file('a2'),dir('..'),dir('a/b')]);
  assert.deepEqual(entries.map(e=>e.name),['logs','a2','a10']);
  assert.deepEqual([0,1024,1572864,null].map(fileSize),['0 B','1 KiB','1.5 MiB','—']);
});

test('nested navigation, collapse and refresh preserve the correct folder rows',()=>{
  const tree=new FolderTree();
  tree.visit('.',[dir('logs'),file('README')]);
  tree.visit('./logs',[dir('archive')]);
  tree.expanded.delete('./logs');
  assert.deepEqual(tree.rows().map(r=>r.path),['.','./logs']);
  tree.visit('./logs/archive',[]);
  assert.deepEqual(tree.rows().map(r=>r.depth),[0,1,2]);
  tree.visit('./logs',[]);
  assert.deepEqual(tree.rows().map(r=>r.path),['.','./logs']);
});

test('manual paths and parents outside the current tree reset the root',()=>{
  const tree=new FolderTree();
  tree.visit('..',[dir('logs')]);
  tree.visit('../logs',[]);
  assert.equal(tree.root,'..');
  tree.visit('/',[dir('var')]);
  tree.visit('/var',[dir('lib')]);
  assert.deepEqual(tree.rows().map(r=>r.path),['/','/var','/var/lib']);
  tree.visit('/opt/test',[]);
  assert.equal(tree.root,'/opt/test');
});
