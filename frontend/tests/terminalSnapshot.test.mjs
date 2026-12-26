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

import {terminalCommands,commandExcerpt} from '../src/terminalSnapshot.js';

function terminal(lines, wrapped=[]) {
  return {buffer:{active:{baseY:0,cursorY:lines.length-1,getLine(i){
    if(i>=lines.length)return;
    return {isWrapped:wrapped.includes(i),translateToString:()=>lines[i]};
  }}}};
}
test('manual commands keep order, omit unrelated blocks and join wrapped output',()=>{
  const entries=terminalCommands(terminal(['banner','dev@box:~$ first','abc','def','dev@box:~$ ignored','private','dev@box:~$ last','  one','two','dev@box:~$ '],[3]));
  assert.equal(entries.length,3);
  assert.equal(commandExcerpt(entries,new Set([2,0])).text,'first\nabcdef\n\nlast\n  one\ntwo');
  assert.equal(commandExcerpt(entries,new Set([2]),new Set([1])).text,'last\ntwo');
  assert.throws(()=>commandExcerpt(entries,new Set([0,1]),new Set([0])));
});
test('status prompts, blank lines, unsubmitted input and unsupported prompts',()=>{
  const entries=terminalCommands(terminal(['[root@node ~]# date','today','','PS C:\\> dir','a','PS C:\\> draft']));
  assert.equal(entries.length,2);
  assert.equal(entries[0].lines.length,2);
  assert.equal(terminalCommands(terminal(['unrecognized prompt'])).length,0);
});
test('large selections do not silently drop output',()=>{
  assert.throws(()=>commandExcerpt([{command:'a',lines:['a'.repeat(64000)]}],new Set([0])));
});
