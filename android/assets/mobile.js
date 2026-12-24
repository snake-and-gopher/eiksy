'use strict';
const $ = id => document.getElementById(id);
let term, fit, ctrl=false, path='.', loaded=false;
let profileId='', font=Eiksy.fontSize();
function showSessions(note=''){
  clearKey();
  $('login').hidden=true;
  $('sessions').hidden=false;
  $('profiles').replaceChildren();
  const profiles=JSON.parse(Eiksy.profiles()).sort((a,b)=>a.name.localeCompare(b.name));
  for(const p of profiles){
    const row=document.createElement('div');
    row.className='profile';
    row.textContent=p.name;
    const sub=document.createElement('small');
    sub.textContent=p.user+'@'+p.host+':'+p.port+' · '+(p.useKey?'Private key':'Password');
    const connect=document.createElement('button');
    connect.textContent='Connect';
    connect.onclick=()=>edit(p,true);
    const settings=document.createElement('button');
    settings.textContent='Edit';
    settings.onclick=()=>edit(p);
    row.append(sub,connect,settings);
    $('profiles').append(row);
  }
  $('sessionNotice').textContent=note||(!profiles.length?'Create a session to connect to your first host.':'');
}
function edit(p={},connecting=false){
  $('details').hidden=$('save').hidden=$('saveHint').hidden=connecting;
  $('title').textContent=connecting?p.user+'@'+p.host+':'+p.port:(p.id?'Edit session':'New session');
  $('submit').textContent=connecting?'Continue':'Check Connection';
  profileId=p.id||'';
  $('sessions').hidden=true;
  $('login').hidden=false;
  $('login').scrollTop=0;
  $('delete').hidden=connecting||!profileId;
  $('delete').textContent='Delete';
  $('name').value=p.name||'';
  $('host').value=p.host||'';
  $('user').value=p.user||'';
  $('port').value=p.port||22;
  $('auth').selectedIndex=p.useKey?1:0;
  $('auth').onchange();
  $('notice').textContent='';
}
function goBack(){
  if(!$('login').hidden){
    if(!$('submit').disabled)showSessions();
    return true;
  }
  if(!$('session').hidden){
    tab('terminal');
    return true;
  }
  return false;
}
$('back').onclick=()=>showSessions();
$('newSession').onclick=()=>edit();
$('delete').onclick=()=>{
  if($('delete').textContent==='Delete'){
    $('delete').textContent='Confirm deletion';
    return;
  }
  Eiksy.deleteProfile(profileId);
  showSessions('Session deleted.');
};
function zoom(delta){
  font=Math.min(22,Math.max(8,font+delta));
  $('size').textContent=font;
  $('smaller').disabled=font===8;
  $('larger').disabled=font===22;
  if(term){
    term.options.fontSize=font;
    Eiksy.setFontSize(font);
    requestAnimationFrame(fitTerminal);
  }
}
$('smaller').onclick=()=>zoom(-1);
$('larger').onclick=()=>zoom(1);
zoom(0);
function fitTerminal(){
  if(!term || $('terminal').hidden || $('session').hidden)return;
  fit.fit();
  term.scrollToBottom();
  Eiksy.resize(term.cols,term.rows);
}
function tab(id){
  $('zoom').hidden=id!=='terminal';
  for(const key of ['terminal','files','ai']){
    $(key).hidden=id!==key;
    $(key+'Tab').classList.toggle('active',id===key);
  }
  if(id==='terminal')requestAnimationFrame(fitTerminal);
  if(id==='files'&&!loaded)list('.');
}
for(const key of ['terminal','files','ai'])$(key+'Tab').onclick=()=>tab(key);
let frame;
function layout(){
  cancelAnimationFrame(frame);
  frame=requestAnimationFrame(()=>{
    const viewport=window.visualViewport;
    document.body.style.height=Math.floor(Math.min(window.innerHeight,viewport?.height??window.innerHeight))+'px';
    fitTerminal();
  });
}
window.addEventListener('resize',layout);
window.visualViewport?.addEventListener('resize',layout);
if(window.ResizeObserver)new ResizeObserver(fitTerminal).observe($('screen'));
layout();
$('screen').addEventListener('pointerup',()=>{
  if(!term)return;
  term.focus();
  term.scrollToBottom();
  Eiksy.keyboard();
},true);
for(const key of document.querySelectorAll('#zoom button,#keys button')){
  key.addEventListener('pointerdown',e=>e.preventDefault());
}
function busy(value){
  for(const id of ['submit','host','user','port','secret','auth','choose','back','save','delete','name'])$(id).disabled=value;
}
function clearKey(){
  $('keyPath').hidden=true;
  $('keyPath').textContent='';
  $('choose').textContent='Select private key';
  $('secret').value='';
  Eiksy.forgetKey();
}
$('auth').onchange=()=>{
  const key=$('auth').selectedIndex===1;
  $('secretLabel').textContent=key?'Key passphrase (optional)':'Password';
  $('choose').hidden=!key;
  clearKey();
};
$('choose').onclick=()=>Eiksy.chooseKey();
$('save').onclick=()=>submit(true);
$('submit').onclick=()=>submit(false);
function submit(save){
  const port=Number($('port').value);
  const host=$('host').value.trim(),user=$('user').value.trim();
  if(!user||!host||!Number.isInteger(port)||port<1||port>65535){
    $('notice').textContent='Enter a host, username and valid port.';
    return;
  }
  if(save){
    profileId=Eiksy.saveProfile(profileId,$('name').value.trim()||host,host,port,user,$('auth').selectedIndex===1);
    if(profileId)showSessions('Session saved.');
    else $('notice').textContent='Could not save session.';
    return;
  }
  busy(true);
  const checkOnly=!$('details').hidden;
  $('notice').textContent=checkOnly?'Checking…':'Connecting…';
  Eiksy.connect(host,port,user,$('secret').value,$('auth').selectedIndex===1,80,24,checkOnly);
  if(!$('auth').selectedIndex)$('secret').value='';
};
$('disconnect').onclick=()=>Eiksy.disconnect();
function control(on){
  ctrl=on;
  $('ctrl').classList.toggle('active',on);
}
function send(data){
  if(ctrl){
    if(/^[a-z]$/i.test(data))data=String.fromCharCode(data.toUpperCase().charCodeAt(0)-64);
    control(false);
  }
  Eiksy.send(data);
}
const codes={Esc:'\x1b',Tab:'\t','↑':'\x1b[A','↓':'\x1b[B','←':'\x1b[D','→':'\x1b[C'};
for(const key of $('keys').children){
  key.onmousedown=e=>e.preventDefault();
  key.onclick=()=>{
    if(key.id==='ctrl')control(!ctrl);
    else send(codes[key.textContent]);
    term.focus();
  };
}
function list(dir){
  $('count').textContent='Loading…';
  Eiksy.list(dir);
}
$('refresh').onclick=()=>list(path);
$('up').onclick=()=>list(path.replace(/\/[^/]*$/,'')||'/');
function files([dir,entries]){
  loaded=true;
  path=dir;
  $('path').textContent=dir;
  $('count').textContent=entries.length>=1000?'First 1000 entries':entries.length+' entries · Read only';
  $('listing').replaceChildren();
  entries.sort((a,b)=>Number(b[1])-Number(a[1])||a[0].localeCompare(b[0]));
  for(const [name,folder,size] of entries){
    const row=document.createElement(folder?'button':'div');
    row.textContent=name;
    const detail=document.createElement('small');
    detail.textContent=folder?'›':size.toLocaleString()+' B';
    row.append(detail);
    if(folder)row.onclick=()=>list(dir.replace(/\/$/,'')+'/'+name);
    $('listing').append(row);
  }
  $('files').scrollTop=0;
}
$('ask').onclick=()=>{
  const base=$('endpoint').value.trim(), model=$('model').value.trim(), question=$('question').value.trim();
  if(!base.startsWith('https://')||!model||!question){
    $('answer').textContent='Enter an HTTPS provider, model and question.';
    return;
  }
  $('settings').open=false;
  $('ask').disabled=true;
  $('answer').textContent='Waiting for provider…';
  Eiksy.ask(base,model,$('token').value,question);
};
$('endpoint').oninput=()=>{$('token').value='';};
function receive(event,value){
  switch(event){
    case 'key':
      if(!$('keyPath').hidden)$('secret').value='';
      $('keyPath').textContent=value;
      $('keyPath').hidden=false;
      $('choose').textContent='Change private key';
      $('notice').textContent='';
      break;
    case 'open':
      clearKey();
      $('login').hidden=true;
      $('session').hidden=$('disconnect').hidden=false;
      $('address').textContent=value;
      tab('terminal');
      term=new Terminal({fontSize:font,scrollback:1500,cursorBlink:true,theme:{background:'#0a1118',foreground:'#dfebf4'}});
      fit=new FitAddon.FitAddon();
      term.loadAddon(fit);
      term.open($('screen'));
      term.onData(send);
      fitTerminal();
      break;
    case 'output':
      term?.write(Uint8Array.from(atob(value),c=>c.charCodeAt(0)));
      break;
    case 'closed':{
      const connected=!!term;
      term?.dispose();
      term=null;
      $('screen').replaceChildren();
      $('listing').replaceChildren();
      $('token').value=$('question').value=$('answer').textContent='';
      busy(false);
      $('ask').disabled=$('login').hidden=false;
      $('session').hidden=$('disconnect').hidden=true;
      $('address').textContent='Android preview';
      $('notice').textContent=value;
      $('path').textContent=path='.';
      loaded=false;
      control(false);
      if(connected)showSessions(value);
      break;
    }
    case 'files': files(JSON.parse(value));break;
    case 'fileError': $('count').textContent=value;break;
    case 'answer': $('answer').textContent=value;$('ask').disabled=false;break;
  }
}

showSessions();
