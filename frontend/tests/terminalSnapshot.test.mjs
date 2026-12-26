import { test } from 'node:test';
import assert from 'node:assert/strict';
import { terminalSnapshot } from '../src/terminalSnapshot.js';

test('selection takes priority and secrets are masked before preview',()=>{
  const snapshot=terminalSnapshot({getSelection:()=> 'total 3\nTOKEN=private\nready'});
  assert.equal(snapshot.text,'total 3\n[redacted]\nready');
  assert(snapshot.selected);
  assert.throws(()=>terminalSnapshot({getSelection:()=> '-----BEGIN OPENSSH PRIVATE KEY-----'}));
});
test('read only the visible rows and rejoin wrapped lines',()=>{
  const seen=[];
  const term={getSelection:()=>'',rows:3,buffer:{active:{viewportY:7,getLine(i){
    seen.push(i);
    return {isWrapped:i===8,translateToString:()=>String(i)};
  }}}};
  assert.equal(terminalSnapshot(term).text,'78\n9');
  assert.deepEqual(seen,[7,8,9]);
});
test('large excerpts keep the latest text',()=>{
  const snapshot=terminalSnapshot({getSelection:()=> 'line\n'.repeat(2000)+'done'});
  assert(snapshot.truncated);
  assert.equal(snapshot.text.length,8000);
  assert(snapshot.text.endsWith('done'));
});
