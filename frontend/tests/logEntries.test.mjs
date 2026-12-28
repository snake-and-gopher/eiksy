import {test} from 'node:test';
import assert from 'node:assert/strict';
import {parseSyslog,elasticEntry} from '../src/logEntries.ts';

test('syslog priorities override keywords and newest entries come first',()=>{
  const [newer,older]=parseSyslog('Jan  1 00:01:02 app nginx: error 500\r\n<14>1 2026-01-01T01:02:00Z api svc - - - no errors\n');
  assert.equal(newer.level,'info');
  assert.equal(newer.origin,'api');
  assert.equal(older.level,'error');
  assert.equal(older.origin,'app');
  assert.equal(parseSyslog('<132>Oct 10 13:00:00 host alert')[0].level,'warning');
});
test('raw text is retained and snapshots are bounded',()=>{
  const lines=parseSyslog('first\n'+'event\n'.repeat(499)+'<script>');
  assert.equal(lines.length,500);
  assert.equal(lines[0].message,'<script>');
  assert(!lines.some(l=>l.message==='first'));
});
test('accept nested and dotted ECS fields',()=>{
  const row=elasticEntry({'@timestamp':'now',host:{name:'edge'},'service.name':'api',log:{level:'WARN'},message:'short response'});
  assert.deepEqual(row,{time:'now',origin:'edge / api',level:'warning',message:'short response'});
});
