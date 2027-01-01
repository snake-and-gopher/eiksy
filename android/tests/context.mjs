import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';

const store=new Map(),calls=[];
let endpoint='https://example.org/v1';
function boot(profile){
  const fields={},toasts=[];
  const create=()=>({children:[],classList:{toggle(){},remove(){},add(){}},
    addEventListener(){},replaceChildren(){this.children=[]},remove(){},
    append(...items){this.children.push(...items)},insertBefore(){},querySelector(){return null}});
  const get=id=>fields[id]??=create();
  const Eiksy={
     version:()=>'0.2.1',utilities:()=>'{}',fontSize:()=>11,profiles:()=>'[]',sessions:()=>'[]',trustNew:()=>false,
    toast:value=>toasts.push(value),saveAI:()=>true,notificationsNeeded:()=>false,permissions:()=>'{}',
    forgetKey(){},profileSecret:()=>'',chat:id=>store.get(id)||'[]',
    saveChat(id,value){store.set(id,value);return true},
    aiSettings:()=>JSON.stringify({base:endpoint,model:'test'}),
    ask(...args){calls.push(args)},safeDiagnostic:cmd=>cmd==='uptime',
    localRequest:cmd=>cmd==='uptime'||cmd.startsWith('/run ')
  };
  const ctx=vm.createContext({URL,Eiksy,document:{getElementById:get,createElement:create,querySelectorAll:()=>[]},
    window:{addEventListener(){}},requestAnimationFrame(){},cancelAnimationFrame(){}});
  vm.runInContext(fs.readFileSync(new URL('../../frontend/src/sessionDirectory.js',import.meta.url),'utf8').replace(/^export function /gm,'function '),ctx);
  for(const file of ['chatContext.js','mobile.js'])
    vm.runInContext(fs.readFileSync(new URL('../assets/'+file,import.meta.url),'utf8'),ctx);
  assert.equal(get('address').textContent,'0.2.1');
  get('settingsTab').onclick();
  const notifications=get('notifications');
  assert.equal(notifications.disabled,true);
  assert.equal(notifications.textContent,'Session notifications enabled');
  for(const needed of [true,true,false,true]){
    Eiksy.notificationsNeeded=()=>needed;
    ctx.receive('notificationsChanged','');
    assert.equal(notifications.disabled,!needed);
    assert(!notifications.hidden);
    assert.equal(notifications.textContent,needed?'Enable session notifications':'Session notifications enabled');
  }
  get('saveAI').onclick();
  assert.deepEqual(toasts,['AI settings saved.']);
  assert.equal(get('settings').hidden,false);
  assert.equal(get('sessions').hidden,true);
  get('homeTab').onclick();
  assert(!get('sessionNotice').textContent.includes('AI settings'));
  ctx.edit({id:profile,name:'test',host:'server',port:22,user:'test'},true);
  ctx.restoreChat();
  get('preview').hidden=true;
  return {
    attach(text){get('preview').hidden=false;get('excerpt').value=text;},
    ask(q){get('question').value=q;get('ask').onclick();return JSON.parse(calls.at(-1)[4]);},
    answer(text){ctx.receive('answer',text)},
    command(cmd){ctx.receive('command',JSON.stringify([cmd,'PRIVATE OUTPUT',12]))},
    clear(){get('clearChat').onclick();get('clearChat').onclick()}
  };
}
let chat=boot('one');
assert.deepEqual(chat.ask('Проверь память'),[]);
chat.command('free -h');
chat.answer('Свободно 2 ГБ');
chat=boot('one');
const context=chat.ask('Повтори ещё раз');
assert.deepEqual(context.map(m=>m.role),['user','assistant']);
assert.equal(context[0].content,'Проверь память');
assert.match(context[1].content,/Свободно 2 ГБ/);
assert.match(context[1].content,/free -h/);
assert(!JSON.stringify(context).includes('PRIVATE OUTPUT'));
chat.answer('Готово');
assert.deepEqual(boot('two').ask('test'),[]);
endpoint='https://different.example.org/v1';
assert.deepEqual(chat.ask('test'),[]);
chat.answer('OK');
endpoint='https://example.org/v1';
chat.clear();
assert.deepEqual(chat.ask('uptime'),[]);
chat.command('uptime');chat.answer('');
chat=boot('one');
assert.deepEqual(chat.ask('повтори еще раз'),[]);
assert.equal(calls.at(-1)[3],'uptime');
chat.command('uptime');chat.answer('');
assert.deepEqual(chat.ask('Новая задача'),[]);
for(let i=0;i<20;i++){
  chat.answer('x'.repeat(2000));
  const previous=chat.ask('next');
  assert(previous.length<=24);
  assert(previous.reduce((n,m)=>n+m.content.length,0)<=16000);
}
console.log('Context, reconnect, profile isolation, local repeat, clear and limits passed');

chat=boot('snapshot');
chat.attach('status: manual output');
chat.ask('Explain it');
assert.equal(calls.at(-1)[5],'status: manual output');
chat.answer('Analysis');
const next=chat.ask('Follow up');
assert.equal(calls.at(-1)[5],'');
assert(!JSON.stringify(next).includes('manual output'));
assert(!store.get('snapshot').includes('manual output'));
