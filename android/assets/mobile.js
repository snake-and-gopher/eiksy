'use strict';
const $ = id => document.getElementById(id);
for(const image of document.querySelectorAll('img[data-label]')){
  const loaded=()=>{if(image.naturalWidth>0)image.alt=image.dataset.label;};
  image.addEventListener('load',loaded);
  if(image.complete)loaded();
}
let term, fit, ctrl=false, path='.', loaded=false;
let savedKey='',profileId='', font=Eiksy.fontSize();
let live=[];
function showTabs(value){
  live=JSON.parse(value);
  const bar=$('live');
  bar.replaceChildren();
  bar.hidden=!live.length||!$('login').hidden;
  function add(id,name){
    const button=document.createElement('button');
    button.textContent=name;
    if(id===(term?profileId:''))button.className='active';
    button.onclick=()=>{
      if(id===(term?profileId:'')){if(!id)mainTab(false);return;}
      Eiksy.switchSession(id);
    };
    bar.append(button);
  }
  if(term)add('','‹ Sessions');
  for(const [id,name] of live)add(id,'● '+name);
  const active=bar.querySelector('.active');
  if(active)bar.scrollLeft=Math.max(0,active.offsetLeft-100);
}
function mainTab(settings){
  $('bottom').hidden=false;
  $('sessions').hidden=settings;
  $('settings').hidden=!settings;
  $('settingsTab').classList.toggle('active',settings);
  $('homeTab').classList.toggle('active',!settings);
  if(settings){
    loadAI();
    syncPermissions();
    syncNotifications();
  }else $('token').value='';
}
function syncNotifications(){
  const button=$('notifications');
  button.disabled=!Eiksy.notificationsNeeded();
  button.textContent=button.disabled?'Session notifications enabled':'Enable session notifications';
}
$('notifications').onclick=()=>Eiksy.notifications();
$('settingsTab').onclick=()=>mainTab(true);
$('homeTab').onclick=()=>mainTab(false);
function showSessions(note=''){
  clearKey();
  $('login').hidden=true;
  mainTab(false);
  showTabs(Eiksy.sessions());
  savedProfiles=JSON.parse(Eiksy.profiles()).sort((a,b)=>a.name.localeCompare(b.name));
  renderProfiles();
  $('sessionNotice').textContent=note||(!savedProfiles.length?'Create a session to connect to your first host.':'');
}
let savedProfiles=[];
$('sessionSearch').oninput=()=>renderProfiles();
function renderProfiles(focusId){
  $('profiles').replaceChildren();
  const pinned=new Set(savedProfiles.filter(p=>p.favorite).map(p=>p.id));
  const query=$('sessionSearch').value||'';
  const profiles=sessionDirectory(savedProfiles,query,id=>pinned.has(id));
  $('noMatches').hidden=!!profiles.length||!query.trim();
  for(const p of profiles){
    const row=document.createElement('div');
    row.className='profile';
    row.textContent=p.name;
    const sub=document.createElement('small');
    sub.textContent=p.user+'@'+p.host+':'+p.port+' · '+(p.useKey?'Private key':'Password');
    const connect=document.createElement('button');
    const online=live.some(([id])=>p.id===id);
    connect.textContent=online?'Resume':'Connect';
    connect.onclick=()=>online?Eiksy.switchSession(p.id):edit(p,true);
    const settings=document.createElement('button');
    settings.textContent='Edit';
    settings.hidden=online;
    settings.onclick=()=>edit(p);
    const star=favoriteButton(p.name,p.favorite,value=>{
      Eiksy.favorite(p.id,value);
      p.favorite=value;
      renderProfiles(p.id);
    });
    row.prepend(star);
    const badge=document.createElement('small');
    badge.textContent=online?'Online':'Offline';
    badge.dataset.state=badge.textContent;
    connect.className='connect';
    row.append(sub,badge,connect,settings);
    $('profiles').append(row);
    if(focusId===p.id)star.focus();
  }
}
function edit(p={},connecting=false){
  $('details').hidden=$('save').hidden=$('saveHint').hidden=connecting;
  $('title').textContent=connecting?p.user+'@'+p.host+':'+p.port:(p.id?'Edit session':'New session');
  $('submit').textContent=connecting?'Continue':'Check Connection';
  $('login').classList.remove('automatic');
  $('bottom').hidden=$('live').hidden=true;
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
  $('rememberRow').hidden=connecting;
  if(p.useKey && p.keyLabel){
    receive('key',p.keyLabel+' · Saved on device');
    savedKey=profileId;
    $('rememberKey').checked=true;
  }
  const saved=profileId?Eiksy.profileSecret(profileId):'';
  $('secret').value=saved||'';
  $('remember').checked=!!saved;
  if(connecting && (p.useKey?savedKey:saved)){
    $('login').classList.add('automatic');
    submit(false);
  }
  if(!connecting||!$('submit').disabled)$('notice').textContent=saved===null?'Cannot unlock saved credentials. Enter them again.':'';
}
$('about').onclick=()=>{
  $('version').textContent='Android · '+Eiksy.version();
  $('aboutDialog').showModal();
};
$('closeAbout').onclick=()=>$('aboutDialog').close();
$('project').onclick=()=>Eiksy.openProject();
function goBack(){
  if($('pasteDialog').open){closePaste();return true;}
  if(selectionDialog.open){closeSelection();return true;}
  if($('aboutDialog').open){$('aboutDialog').close();return true;}
  const picker=document.querySelector('dialog.terminal-picker[open]');
  if(picker){picker.close();return true;}
  if(!$('settings').hidden){mainTab(false);return true;}
  if(!$('login').hidden){
    if(!$('submit').disabled)showSessions();
    return true;
  }
  if(!$('session').hidden){
    if(!$('files').hidden&&!$('filePane').hidden){leaveFile();return true;}
    if($('terminal').hidden)tab('terminal');else Eiksy.switchSession('');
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
  showSessions();
  Eiksy.toast('Session deleted.');
};
function zoom(delta){
  font=Math.min(22,Math.max(8,font+delta));
  $('size').textContent=font;
  $('smaller').disabled=font===8;
  $('larger').disabled=font===22;
  if(delta)Eiksy.setFontSize(font);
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

  for(const key of ['terminal','files','ai']){
    $(key).hidden=id!==key;
    $(key+'Tab').classList.toggle('active',id===key);
  }
  if(id==='terminal')requestAnimationFrame(fitTerminal);
  if(id==='ai')$('chat').scrollTop=$('chat').scrollHeight;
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
// Freeze rendered output only. The live PTY keeps receiving data beneath the dialog.
const selectionDialog=$('selection'), outputText=$('outputText');
let press;
function cancelPress(){
  clearTimeout(press?.timer);
  press=null;
}
function closeSelection(){
  cancelPress();
  outputText.value='';
  if(selectionDialog.open)selectionDialog.close();
}
function selectOutput(row){
  if(!term||selectionDialog.open)return;
  const buffer=term.buffer.active;
  let text='',start=0,end=null,logicalStart=0;
  const target=buffer.viewportY+(row??0);
  for(let i=0;i<buffer.length;i++){
    const line=buffer.getLine(i);
    if(!line)break;
    if(i&&!line.isWrapped){text+='\n';logicalStart=text.length;}
    const wraps=buffer.getLine(i+1)?.isWrapped;
    text+=line.translateToString(!wraps);
    if(i===target)start=logicalStart;
    if(i>=target&&!wraps&&end===null)end=text.length;
  }
  outputText.value=text.replace(/\n+$/,'');
  outputText.style.fontSize=font+'px';
  $('selectionHint').textContent='Hold text to select it. Drag the handles to adjust.';
  selectionDialog.showModal();
  outputText.focus();
  outputText.setSelectionRange(start,row===undefined?start:(end??text.length));
  const lines=text.slice(0,start).split('\n').length-1;
  outputText.scrollTop=Math.max(0,lines-(row??0))*parseFloat(getComputedStyle(outputText).lineHeight);
  outputText.scrollLeft=0;
}
$('exitSelection').onclick=closeSelection;
selectionDialog.oncancel=closeSelection;
$('selectAllOutput').onclick=()=>{outputText.focus();outputText.select();};
$('copyOutput').onclick=()=>{
  const {selectionStart:start,selectionEnd:end}=outputText;
  if(start===end){$('selectionHint').textContent='Select text to copy first.';return;}
  outputText.focus();
  outputText.setSelectionRange(start,end);
  $('selectionHint').textContent=document.execCommand('copy')?'Copied to clipboard.':'Use Copy in the Android selection menu.';
};
function closePaste(){
  $('pasteText').value='';
  if($('pasteDialog').open)$('pasteDialog').close();
}
function pasteText(text){
  if(!term||!text)return;
  if(/[^\t\r\n\P{Cc}]/u.test(text)){
    Eiksy.toast('Cannot paste terminal control characters.');
    return;
  }
  control(false);
  term.focus();
  term.paste(text);
}
function pasteClipboard(){
  if(!term)return;
  const text=Eiksy.clipboardText();
  if(!text){Eiksy.toast('No text available in the clipboard.');return;}
  if(/[\r\n\t]/.test(text)){
    $('pasteText').value=text;
    $('pasteDialog').showModal();
    return;
  }
  pasteText(text);
}
$('pasteDialog').oncancel=closePaste;
$('cancelPaste').onclick=closePaste;
$('confirmPaste').onclick=()=>{
  const text=$('pasteText').value;
  closePaste();
  pasteText(text);
};
const screenArea=$('screen');
screenArea.addEventListener('pointerdown',event=>{
  cancelPress();
  if(!term||!event.isPrimary||event.button!==0)return;
  const {clientX:x,clientY:y,pointerId:id}=event;
  press={id,x,y};
  if(event.pointerType==='mouse')return;
  const rect=screenArea.querySelector('.xterm-screen').getBoundingClientRect();
  const row=Math.floor((y-rect.top)*term.rows/rect.height);
  if(row>=0&&row<term.rows)press.timer=setTimeout(()=>{
    cancelPress();
    selectOutput(row);
  },450);
},true);
screenArea.addEventListener('pointermove',event=>{
  if(press&&Math.hypot(event.clientX-press.x,event.clientY-press.y)>10)cancelPress();
},true);
screenArea.addEventListener('pointercancel',cancelPress,true);
// A synthetic tap after a long press would collapse the selected line.
screenArea.addEventListener('touchend',event=>{
  if(selectionDialog.open&&event.cancelable)event.preventDefault();
},{passive:false});
screenArea.addEventListener('contextmenu',event=>event.preventDefault());
screenArea.addEventListener('pointerup',event=>{
  if(!term||press?.id!==event.pointerId)return;
  cancelPress();
  if(term.hasSelection())return;
  term.focus();
  term.scrollToBottom();
  Eiksy.keyboard();
},true);
for(const key of document.querySelectorAll('#zoom button,#keys button')){
  key.addEventListener('pointerdown',e=>e.preventDefault());
}
function busy(value){
  for(const id of ['rememberKey','remember','submit','host','user','port','secret','auth','choose','back','save','delete','name'])$(id).disabled=value;
}
function clearKey(){
  savedKey='';
  $('rememberKey').checked=false;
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
  $('keyRow').hidden=!key||$('details').hidden;
  clearKey();
};
for(const id of ['host','port'])$(id).oninput=()=>{$('secret').value='';};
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
    if($('rememberKey').checked && $('keyPath').hidden){
      $('notice').textContent='Select a private key first.';
      return;
    }
    const savedId=Eiksy.saveProfile(profileId,$('name').value.trim()||host,host,port,user,$('auth').selectedIndex===1,$('remember').checked?$('secret').value:'',$('rememberKey').checked,!!savedKey);
    if(savedId){
      $('sessionSearch').value='';
      showSessions();
      Eiksy.toast('Session saved.');
    }
    else $('notice').textContent='Could not save session.';
    return;
  }
  busy(true);
  const checkOnly=!$('details').hidden;
  $('notice').dataset.state='Connecting';
  $('notice').textContent=checkOnly?'Checking…':'Connecting…';
  Eiksy.connect(host,port,user,$('secret').value,$('auth').selectedIndex===1,80,24,checkOnly,savedKey,profileId,$('name').value.trim()||host);

};
$('disconnect').onclick=()=>{
  if(dirty()||working){
    tab('files');
    $('fileStatus').textContent=working?'Wait for the file operation to finish.':'Save or discard changes before disconnecting.';
    return;
  }
  Eiksy.disconnect();
};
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
    if(key.id==='pasteOutput'){pasteClipboard();return;}
    if(key.id==='selectOutput'){selectOutput();return;}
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
  $('count').textContent=entries.length>=1000?'First 1000 entries':entries.length+' entries';
  $('listing').replaceChildren();
  entries.sort((a,b)=>Number(b[1])-Number(a[1])||a[0].localeCompare(b[0]));
  for(const [name,folder,size] of entries){
    const row=document.createElement('button');
    row.textContent=name;
    const detail=document.createElement('small');
    detail.textContent=folder?'›':size.toLocaleString()+' B';
    row.append(detail);
    const full=dir.replace(/\/$/,'')+'/'+name;
    row.onclick=()=>folder?list(full):selectFile(full,name);
    $('listing').append(row);
  }
  $('files').scrollTop=0;
}
let selectedFile='',baseline='',working=false;
function fileStatus(note,busy=false){
  working=busy;
  $('fileStatus').textContent=note;
  $('editor').readOnly=busy;
  for(const id of ['openText','download','returnFiles'])$(id).disabled=busy;
  $('saveFile').disabled=busy||$('editor').value===baseline;
}
function selectFile(full,name){
  selectedFile=full;
  $('filename').textContent=name;
  $('fileBrowser').hidden=true;
  $('filePane').hidden=false;
  $('files').scrollTop=0;
  fileStatus('');
}
function dirty(){
  return !$('editPane').hidden && $('editor').value!==baseline;
}
function leaveFile(force=false){
  if(!force && working)return;
  if(!force && dirty() && $('returnFiles').textContent!=='Discard changes'){
    $('returnFiles').textContent='Discard changes';
    return;
  }
  Eiksy.closeEditor();
  $('returnFiles').textContent='‹ Files';
  $('filePane').hidden=$('editPane').hidden=true;
  $('fileBrowser').hidden=$('fileActions').hidden=false;
  $('editor').value=selectedFile=baseline=$('filename').textContent='';
  fileStatus('');
}
$('returnFiles').onclick=()=>leaveFile();
$('openText').onclick=()=>{
  fileStatus('Opening…',true);
  Eiksy.editFile(selectedFile);
};
$('download').onclick=()=>{
  fileStatus('Choose destination…',true);
  Eiksy.download(selectedFile);
};
$('editor').oninput=()=>{
  $('returnFiles').textContent='‹ Files';
  fileStatus('');
};
$('saveFile').onclick=()=>{
  fileStatus('Saving…',true);
  Eiksy.saveFile($('editor').value);
};
$('trustNew').checked=Eiksy.trustNew();
$('trustNew').onchange=()=>Eiksy.trustNewHosts($('trustNew').checked);
const utilities=JSON.parse(Eiksy.utilities());
let policy;
function syncPermissions(){
  policy={auto:false,share:false,allow:'',deny:'',steps:5,timeout:20,...JSON.parse(Eiksy.permissions())};
  for(const key of ['auto','share','steps','timeout']){
    const field=$(key);
    if(field.type==='checkbox')field.checked=policy[key];
    else field.value=policy[key];
    field.onchange=()=>{
      if(field.type==='number')field.value=Math.max(+field.min,Math.min(+field.max,Math.round(+field.value)));
      policy[key]=field.type==='checkbox'?field.checked:Number(field.value);
      Eiksy.setPermissions(JSON.stringify(policy));
      if(key==='auto')syncPermissions();
    };
  }
  $('rules').replaceChildren();
  const blocked=new Set(policy.deny.split(/[,\s]+/).filter(Boolean));
  const allowed=new Set(policy.allow.trim()?policy.allow.split(/[,\s]+/):Object.keys(utilities));
  for(const [name,patterns] of Object.entries(utilities)){
    const row=document.createElement('label');
    row.textContent=name;
    const select=document.createElement('select');
    select.add(new Option('Ask every time','ask'));
    if(patterns.length)select.add(new Option('Auto · listed diagnostics','auto'));
    select.add(new Option('Block','block'));
    select.value=blocked.has(name)?'block':policy.auto&&patterns.length&&allowed.has(name)?'auto':'ask';
    select.onchange=()=>{
      if(select.value==='block')blocked.add(name);else blocked.delete(name);
      if(select.value==='auto'){
        if(!policy.auto)allowed.clear();
        policy.auto=true;
        allowed.add(name);
      }else allowed.delete(name);
      policy.allow=Array.from(allowed).join(',')||'-';
      policy.deny=Array.from(blocked).join(',');
      Eiksy.setPermissions(JSON.stringify(policy));
      syncPermissions();
    };
    row.append(select);
    const examples=document.createElement('code');
    examples.textContent=patterns.join('\n');
    row.append(examples);
    $('rules').append(row);
  }
}
function loadAI(){
  const settings=JSON.parse(Eiksy.aiSettings());
  $('endpoint').value=settings.base||'';
  $('model').value=settings.model||'';
  $('token').value=settings.token||'';
}
$('endpoint').oninput=()=>{$('token').value='';};
$('saveAI').onclick=()=>{
  const base=$('endpoint').value.trim(),model=$('model').value.trim();
  if(base||model||$('token').value){
    try{
      const url=new URL(base);
      if(url.protocol!=='https:'||url.username||url.password||url.search||url.hash||!model)throw Error();
    }catch{
      $('aiNote').textContent='Enter an HTTPS base URL and model.';
      return;
    }
  }
  if(!Eiksy.saveAI(base,model,$('token').value)){
    $('aiNote').textContent='Could not save settings.';
    return;
  }
  $('aiNote').textContent='';
  Eiksy.toast('AI settings saved.');
};
let historyItems=[],turnScope='';
function remember(kind,value){
  historyItems.push([kind,value,turnScope]);
  while(historyItems.length>100||JSON.stringify(historyItems).length>120000)historyItems.shift();
  if(!Eiksy.saveChat(profileId,JSON.stringify(historyItems)))warn('Unable to save chat history.');
  $('clearChat').hidden=false;
  $('clearChat').textContent='Clear chat';
}
function restoreChat(){
  historyItems=JSON.parse(Eiksy.chat(profileId));
  $('clearChat').hidden=!historyItems.length;
  $('clearChat').textContent='Clear chat';
  for(const [kind,value] of historyItems){
    if(kind==='command')recordCommand(value);
    else message(kind,value);
  }
}
$('clearChat').onclick=()=>{
  if(pending)return;
  if($('clearChat').textContent==='Clear chat'){
    $('clearChat').textContent='Confirm clear';
    return;
  }
  if(!Eiksy.saveChat(profileId,'[]'))return warn('Could not clear chat.');
  $('chat').replaceChildren();
  discardExcerpt();
  historyItems=[];
  $('clearChat').hidden=true;
};
function warn(text){
  $('warning').textContent=text;
  $('warning').hidden=false;
}
$('warning').onclick=()=>{$('warning').hidden=true;};
function message(kind,text){
  const item=document.createElement('div');
  item.className='message '+kind;
  const who=document.createElement('small');
  who.textContent=kind==='user'?'You':'Eiksy';
  const content=document.createElement(kind==='command'?'pre':'div');
  content.textContent=text;
  item.append(who,content);
  $('chat').append(item);
  $('chat').scrollTop=$('chat').scrollHeight;
  return item;
}
function discardExcerpt(){
  $('preview').hidden=true;
  $('excerpt').value='';
  $('ask').textContent='Send';
}
$('removeExcerpt').onclick=discardExcerpt;
$('attach').onclick=()=>{
  if(!term)return;
  try{
    pickTerminal(term,({text,label})=>{
      $('excerptNote').textContent=label+' · Check for secrets. One request, analysis only.';
      $('excerpt').value=text;
      $('preview').hidden=false;
      $('ask').textContent='Send with text';
    });
  }catch(error){warn(error.message);}
};
let pending;
$('ask').onclick=()=>{
  const question=$('question').value.trim();
  if(!question)return;
  const {base,model,token}=JSON.parse(Eiksy.aiSettings());
  const target=[profileId,$('host').value,$('port').value,$('user').value];
  const localScope=JSON.stringify(target);
  const excerpt=$('preview').hidden?'':$('excerpt').value;
  if(!$('preview').hidden&&!excerpt.trim())return warn('Remove the empty excerpt or attach terminal text.');
  if(excerpt&&(!base||!model))return warn('Configure an AI provider in Settings first.');
  const request=excerpt?question:repeatDiagnostic(historyItems,question,localScope,cmd=>Eiksy.safeDiagnostic(cmd));
  const local=!excerpt&&Eiksy.localRequest(request);
  turnScope=local?localScope:base&&model?JSON.stringify([...target,base,model]):'';
  const context=local?[]:chatContext(historyItems,turnScope);
  remember('user',question);
  message('user',question);
  $('question').value='';
  $('ask').disabled=true;
  $('ask').hidden=true;
  $('stop').hidden=false;
  pending=message('agent','Working…');
  Eiksy.ask(base||'',model||'',token||'',request,JSON.stringify(context),excerpt);
  discardExcerpt();
};
$('stop').onclick=()=>Eiksy.stopAgent();
function recordCommand(value){
  const [cmd,output,ms]=JSON.parse(value);
  const entry=document.createElement('details');
  entry.className='message command';
  entry.open=true;
  const title=document.createElement('summary');
  title.textContent='$ '+cmd+' · '+ms+' ms';
  const body=document.createElement('pre');
  body.textContent=output;
  entry.append(title,body);
  $('chat').insertBefore(entry,pending||null);
  $('chat').scrollTop=$('chat').scrollHeight;
};
function receive(event,value){
  switch(event){
    case 'notificationsChanged': syncNotifications();break;
    case 'warning': warn(value);break;
    case 'resumeSpace':
    case 'tabs':
      if(!$('settings').hidden)syncNotifications();
      showTabs(value);
      font=Eiksy.fontSize();
      zoom(0);
      if(term){
        term.options.fontSize=font;
        requestAnimationFrame(fitTerminal);
      }else if(!$('sessions').hidden)showSessions($('sessionNotice').textContent);
      break;
    case 'key':
      savedKey='';
      if(!$('keyPath').hidden)$('secret').value='';
      $('keyPath').textContent=value;
      $('keyPath').hidden=false;
      $('choose').textContent='Change private key';
      $('notice').textContent='';
      break;
    case 'open':
      delete $('notice').dataset.state;
      clearKey();
      $('login').hidden=true;
      $('session').hidden=$('disconnect').hidden=false;
      $('address').textContent=value;
      tab('terminal');
      term=new Terminal({fontSize:font,scrollback:1500,cursorBlink:true,theme:{cursor:'#f2c55c',background:'#080808',foreground:'#f4f1ea'}});
      fit=new FitAddon.FitAddon();
      term.loadAddon(fit);
      term.open($('screen'));
      term.onData(send);
      showTabs(Eiksy.sessions());
      restoreChat();
      fitTerminal();
      break;
    case 'output':
      term?.write(Uint8Array.from(atob(value),c=>c.charCodeAt(0)));
      break;
    case 'closed':{
      const connected=!!term;
      discardExcerpt();
      document.querySelector('dialog.terminal-picker[open]')?.close();
      closeSelection();
      closePaste();
      term?.dispose();
      term=null;
      $('screen').replaceChildren();
      leaveFile(true);
      $('listing').replaceChildren();
      $('question').value='';
      $('chat').replaceChildren();
      pending=null;
      $('login').classList.remove('automatic');
      $('stop').hidden=true;
      $('ask').hidden=false;
      delete $('notice').dataset.state;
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
    case 'editor':
      $('fileActions').hidden=true;
      $('editPane').hidden=false;
      $('editor').value=value;
      baseline=$('editor').value;
      fileStatus('');
      break;
    case 'saved':
      baseline=$('editor').value;
      $('returnFiles').textContent='‹ Files';
      list(path);
      fileStatus(value);
      break;
    case 'fileStatus': fileStatus(value);break;
    case 'files': files(JSON.parse(value));break;
    case 'fileError': $('count').textContent=value;break;
    case 'command': remember(event,value);recordCommand(value);break;
    case 'answer':
      pending?.remove();
      pending=null;
      if(value){remember(event,value);message(event,value);}
      $('stop').hidden=true;
      $('ask').hidden=false;
      $('ask').disabled=false;
      break;
  }
}

showSessions();
