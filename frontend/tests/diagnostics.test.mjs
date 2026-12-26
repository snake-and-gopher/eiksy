import { test } from 'node:test';
import assert from 'node:assert/strict';
import { continueDiagnostics } from '../src/diagnostics.ts';

test('feedback is opt-in and stops at approval or revocation', async()=>{
  const start={diagnostic_id:'first'};
  const fail=async()=>assert.fail('unexpected feedback');
  await continueDiagnostics(start,()=>false,fail);
  await continueDiagnostics({...start,pending:{}},()=>true,fail);
  await continueDiagnostics({},()=>true,fail);
  let enabled=true;
  await continueDiagnostics(start,()=>enabled,async(id)=>{
    assert.equal(id,'first');
    enabled=false;
    return {diagnostic_id:'second'};
  });
});

test('a single request sends at most the configured number of diagnostic results',async()=>{
  const seen=[];
  await continueDiagnostics({diagnostic_id:'0'},()=>true,async(id,step)=>{
    seen.push(id);
    return {diagnostic_id:String(step)};
  },3);
  assert.deepEqual(seen,['0','1','2']);
});

test('the hard limit applies even to a malformed provider loop', async()=>{
  let count=0;
  await continueDiagnostics({diagnostic_id:'start'},()=>true,async()=>{
    count++;
    return {diagnostic_id:String(count)};
  },1000);
  assert.equal(count,12);
});
