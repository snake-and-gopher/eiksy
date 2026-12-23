'use strict';
const $ = id => document.getElementById(id);
let term, fit, ctrl=false, path='.', loaded=false;
function fitTerminal(){
  if(!term || $('terminal').hidden || $('session').hidden)return;
  fit.fit();
  Eiksy.resize(term.cols,term.rows);
}
function tab(id){
  for(const key of ['terminal','files','ai']){
    $(key).hidden=id!==key;
    $(key+'Tab').classList.toggle('active',id===key);
  }
  if(id==='terminal')requestAnimationFrame(fitTerminal);
  if(id==='files'&&!loaded)list('.');
}
for(const key of ['terminal','files','ai'])$(key+'Tab').onclick=()=>tab(key);
window.addEventListener('resize',fitTerminal);
$('auth').onchange=()=>{
  const key=$('auth').selectedIndex===1;
  $('secretLabel').textContent=key?'Key passphrase (optional)':'Password';
  $('choose').hidden=!key;
  $('choose').textContent='Select private key';
  $('secret').value='';
  Eiksy.forgetKey();
};
$('choose').onclick=()=>Eiksy.chooseKey();
$('connect').onclick=()=>{
  const port=Number($('port').value);
  const host=$('host').value.trim(),user=$('user').value.trim();
  if(!user||!host||!Number.isInteger(port)||port<1||port>65535){
    $('notice').textContent='Enter a host, username and valid port.';
    return;
  }
  $('connect').disabled=true;
  $('notice').textContent='Connecting…';
  Eiksy.connect(host,port,user,$('secret').value,$('auth').selectedIndex===1,80,24);
  $('secret').value='';
  $('choose').textContent='Select private key';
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
    case 'key': $('choose').textContent=value;break;
    case 'open':
      $('login').hidden=true;
      $('session').hidden=$('disconnect').hidden=false;
      $('address').textContent=value;
      tab('terminal');
      term=new Terminal({fontSize:13,scrollback:1500,cursorBlink:true,theme:{background:'#0a1118',foreground:'#dfebf4'}});
      fit=new FitAddon.FitAddon();
      term.loadAddon(fit);
      term.open($('screen'));
      term.onData(send);
      fitTerminal();
      break;
    case 'output':
      term?.write(Uint8Array.from(atob(value),c=>c.charCodeAt(0)));
      break;
    case 'closed':
      term?.dispose();
      term=null;
      $('screen').replaceChildren();
      $('listing').replaceChildren();
      $('token').value=$('question').value=$('answer').textContent='';
      $('ask').disabled=$('login').hidden=$('connect').disabled=false;
      $('session').hidden=$('disconnect').hidden=true;
      $('address').textContent='Android preview';
      $('notice').textContent=value;
      $('path').textContent=path='.';
      loaded=false;
      control(false);
      break;
    case 'files': files(JSON.parse(value));break;
    case 'fileError': $('count').textContent=value;break;
    case 'answer': $('answer').textContent=value;$('ask').disabled=false;break;
  }
}
