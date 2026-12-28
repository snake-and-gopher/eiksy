import assert from 'node:assert/strict';
import {test} from 'node:test';
import {readLayout,writeLayout,addFolder,forget} from '../src/layout.ts';
import {sessionDirectory} from '../src/sessionDirectory.js';

test('nested folders and mixed session IDs survive a vault round trip',()=>{
  const layout=readLayout('{}');
  const path=addFolder(layout,' Production / Europe ');
  addFolder(layout,path);
  assert.deepEqual(layout.folders,['Production','Production/Europe']);
  assert.throws(()=>addFolder(layout,'Production//Other'));
  for(const id of ['1','db:1','log:1']){
    layout.locations.set(id,path);
    layout.favorites.add(id);
    layout.recent.push(id);
  }
  const restored=readLayout(writeLayout(layout));
  assert.deepEqual(restored,layout);
  forget(restored,'log:1');
  assert.deepEqual([...restored.locations.keys()],['1','db:1']);
  assert.deepEqual([...restored.favorites],restored.recent);
  assert.equal(restored.favorites.has('log:1'),false);
});

test('search combines folder, label and type while retaining favorite order',()=>{
  const entries=['SSH','DB','ELK'].map(id=>({name:'Edge',id,searchText:id+' Production/Europe'}));
  const ids=q=>sessionDirectory(entries,q,id=>id==='ELK').map(e=>e.id);
  assert.deepEqual(ids('Europe edge'),['ELK','SSH','DB']);
  assert.deepEqual(ids('db prod'),['DB']);
});
