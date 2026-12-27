import assert from 'node:assert/strict';
import {sessionDirectory} from '../src/sessionDirectory.js';
const profiles=[
  {id:'1',name:'Office',username:'Alice',host:'db.example',port:22},
  {id:'2',name:'Office VPN',user:'Bob',host:'vpn.example',port:2200},
  {id:'3',name:'Дом',user:'Kim',host:'10.0.0.1',port:22}
];
const ids=q=>sessionDirectory(profiles,q,id=>id!=='1').map(p=>p.id);
assert.deepEqual(ids(' '),['2','3','1']);
assert.deepEqual(ids('OFFICE  example'),['2','1']);
assert.deepEqual(ids('alice@DB'),['1']);
assert.deepEqual(ids('bob  2200'),['2']);
assert.deepEqual(ids('дом'),['3']);
assert.deepEqual(ids('missing'),[]);
assert.equal(profiles[0].id,'1');
