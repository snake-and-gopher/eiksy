import { test } from 'node:test';
import assert from 'node:assert/strict';
import { preview } from '../src/database.ts';

test('preview quotes schema and table independently',()=>{
  const item={schema:'a.b',name:'x"; DROP TABLE y;--',columns:[]};
  assert.equal(preview('PostgreSQL',item),'SELECT * FROM "a.b"."x""; DROP TABLE y;--" LIMIT 100;');
  assert.equal(preview('MySQL',{...item,name:'a`b'}),'SELECT * FROM `a.b`.`a``b` LIMIT 100;');
  assert.deepEqual(JSON.parse(preview('MongoDB',item)),{find:item.name,filter:{},limit:100});
});
