import {installSync} from './sync.js';
import './sync.css';
import {readLayout,writeLayout,addFolder,forget} from './layout';
import {openLogs,type Item,type LogSession} from './logs';
import {favoriteButton,sessionDirectory} from './sessionDirectory.js';
import './terminalPicker.css';
import {pickTerminal} from './terminalSnapshot.js';
import { databasePanel, type DatabaseProfile } from './database';
import { continueDiagnostics } from './diagnostics';
import { parentDirectory, join, fileSize, sortedEntries, FolderTree, type Entry } from './sftpPath';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import '@xterm/xterm/css/xterm.css';
import './style.css';

type Profile = { id: string; name: string; host: string; port: number; username: string; authentication: string; identity?:string; fileKey:boolean; hasPassphrase:boolean; jump?: string; last?: string };
type Overview = { profiles: Profile[]; storage: string; notice: string; setup?: boolean; history: {profile_name:string; launched_at:string}[] };
type Connect = {session?:string; profile?:string; mode?:string; trust?:{host:string;port:number;fingerprint:string};denied?:boolean;warning?:string};
type Limits={steps:number;timeout:number;share:boolean};
type FileProposal={action:'read'|'create'|'edit'|'download'|'upload',path:string,text?:string,find?:string};
type AgentResult = {file?:FileProposal;command?:string;limits:Limits;step:number;review_id?:string;preview?:string;diagnostic_id?:string;messages:{role:string;text:string}[];pending?:{id:string;command:string;target_label:string};audit:{target:string;operation_hash:string;outcome:string}[];last_result?:{status:number;stdout:string;stderr:string;truncated:boolean}};
type ShellEvent = {kind:string;bytes?:number[];text?:string;status?:number;error?:string};
type FileEvent = {kind:string;operation?:string;path?:string;entries?:Entry[];message?:string};
type Tab = {id:string;profile:string;mode:string;panel:HTMLElement;terminal?:Terminal;fit?:FitAddon;path:string;closed:boolean;polling:boolean;cleanup?:()=>void};
declare global { interface Window { __TAURI__?: {core:{invoke:<T>(command:string,args?:Record<string,unknown>)=>Promise<T>}} } }
const invoke = <T>(command:string,args:Record<string,unknown>={}) => {
  if (!window.__TAURI__) return Promise.reject(new Error('Run Eiksy in its desktop application.'));
  return window.__TAURI__.core.invoke<T>(command,args);
};
const app = document.querySelector<HTMLDivElement>('#app')!;
app.innerHTML = `
<aside>
  <div class="brand"><button id="about">About</button>Eiksy<span>SSH &amp; AI</span></div>
  <nav><button id="sessions">Sessions</button><button id="chat">AI</button></nav>
  <div id="directory">
    <div class="sidebar-head"><span>Connections</span>
      <button id="forward" title="Port forwarding" aria-label="Port forwarding">⚙</button>
      <button id="add" title="New session" aria-label="New session">+</button>
    </div>
    <input type="search" id="sessionSearch" autocomplete="off" aria-label="Search sessions" placeholder="Search sessions">
    <div class="layout-controls" hidden><select id="scope" aria-label="Show sessions"><option value="">All sessions</option><option value="favorites">Favorites</option><option value="recent">Recent</option></select><button id="folder" title="New folder">+ Folder</button></div>
    <small id="noMatches" role="status" hidden>No matching sessions</small>
    <div id="profiles"></div>
  </div>
  <div id="ai-side" hidden>
    <div class="sidebar-head"><span>AI chat</span><button id="provider" title="AI settings" aria-label="AI settings">⚙</button></div>
    <p>For commands, open AI inside a connected session.</p>
  </div>
  <div class="side-bottom"><button id="sync">Sync</button><button id="history">History</button><button id="vault">Unlock</button></div>
</aside>
<main>
  <header><div id="tabs"></div><div id="actions"></div></header>
  <div id="tools" hidden></div>
  <div id="views"><section id="db-view" hidden></section><section class="welcome" id="notice" hidden></section></div>
  <div id="status" role="status"></div>
</main><dialog id="modal"></dialog>`;
const el = <T extends HTMLElement=HTMLElement>(id:string) => document.getElementById(id) as T;
const button = (text:string,action:()=>void|Promise<void>) => {
  const b=document.createElement('button');b.textContent=text;b.onclick=()=>{void Promise.resolve().then(action).catch(report);};return b;
};
const status=(text:string)=>{el('status').textContent=text;};
const report=(error:unknown)=>status(String(error));
let overview: Overview={profiles:[],storage:'locked',notice:'',history:[]};

let selected:string|null=null;
let currentProfile:Profile|null=null;
let chatPanel:HTMLElement|null=null;
function field(label:string,type='text',value=''):HTMLInputElement {
  const wrapper=document.createElement('label');wrapper.textContent=label;
  const input=document.createElement('input');input.type=type;input.value=value;wrapper.append(input);el('modal').append(wrapper);return input;
}
el<HTMLDialogElement>('modal').onclose=()=>{
  const dialog=el<HTMLDialogElement>('modal');
  if(!dialog.open)dialog.replaceChildren();
};
function modal(title:string):HTMLDialogElement {
  const dialog=el<HTMLDialogElement>('modal');dialog.oncancel=null;dialog.replaceChildren();
  const h=document.createElement('h2');h.textContent=title;dialog.append(h);
  if(!dialog.open)dialog.showModal();return dialog;
}
el('about').onclick=async()=>{
  const dialog=modal('About Eiksy');
  const logo=new Image();
  logo.className='about-logo';logo.alt='';logo.src='/brand/logo-dark.svg';
  const version=document.createElement('p');
  const credit=document.createElement('p');
  credit.textContent='© 2026 Oleg Burenkov · Apache License 2.0';
  const footer=document.createElement('footer');
  const error=document.createElement('p');
  error.setAttribute('role','alert');
  footer.append(button('View on GitHub',async()=>{
    try { await invoke('open_project'); }
    catch { error.textContent='Open https://github.com/snake-and-gopher/eiksy in your browser.'; }
  }),button('Close',()=>dialog.close()));
  dialog.append(logo,version,credit,error,footer);
  version.textContent='Desktop · '+await invoke<string>('plugin:app|version').catch(()=> 'Version unavailable');
};
function modalButtons(dialog:HTMLDialogElement,label:string,action:()=>Promise<void>) {
  const footer=document.createElement('footer');
  const error=document.createElement('p');
  error.setAttribute('role','alert');
  error.hidden=true;
  const cancel=button('Cancel',()=>dialog.close());
  const submit=button(label,async()=>{
    submit.disabled=cancel.disabled=true;
    error.hidden=true;
    try {
      await action();
      dialog.close();
    } catch (reason) {
      error.textContent=String(reason);
      error.hidden=false;
    } finally {
      submit.disabled=cancel.disabled=false;
    }
  });
  dialog.oncancel=event=>{if(submit.disabled)event.preventDefault();};
  footer.append(cancel,submit);
  dialog.append(error,footer);
}
async function refresh() {
  overview=await invoke<Overview>('overview');renderProfiles();
  el('vault').textContent=overview.storage==='unlocked'?'Lock vault':'Unlock vault';
  if(overview.notice)status(overview.notice);
  await refreshDatabases();
}
type Mode='shell'|'sftp';
type View=Mode|'agent'|'logs';
type Workspace={
  key:string; profile:Profile; view:View; channels:Partial<Record<Mode,Tab>>;
  loading:boolean; errors:Partial<Record<Mode,string>>; logs?:LogPanel; anchor?:string; agent?:HTMLElement;
};
const groups=new Map<string,Workspace>();
let serial=0;
let lastSession:string|null=null;
let queue=Promise.resolve();
const search=el<HTMLInputElement>('sessionSearch');
search.oninput=()=>renderProfiles();
let layout=readLayout('{}');
let layoutReady=false;
const scope=el<HTMLSelectElement>('scope');
scope.onchange=()=>renderProfiles();
const collapsed=new Set<string>();
let pendingLayout=Promise.resolve();
function saveLayout(){
  if(!layoutReady)return;
  const data=writeLayout(layout);
  pendingLayout=pendingLayout.then(async()=>{await invoke('session_layout',{layout:data});}).catch(report);
}
function remember(id:string){
  if(!layoutReady)return;
  layout.recent=[id,...layout.recent.filter(key=>key!==id)].slice(0,20);
  saveLayout();
  if(scope.value==='recent')renderProfiles();
}
function moveSession(id:string){
  const d=modal('Move session');
  const target=document.createElement('select');
  target.add(new Option('All sessions · root',''));
  for(const path of layout.folders)target.add(new Option(path,path));
  target.value=layout.locations.get(id)??'';
  d.append(target);
  modalButtons(d,'Move',async()=>moveTo(id,target.value));
}
function moveTo(id:string,path:string){
  if(path)layout.locations.set(id,path);else layout.locations.delete(id);
  collapsed.delete(path);saveLayout();renderProfiles();
}
el('folder').onclick=()=>{
  const d=modal('New folder');
  const path=field('Folder path, e.g. Production / Europe');
  modalButtons(d,'Create',async()=>{
    addFolder(layout,path.value);scope.value=search.value='';
    saveLayout();renderProfiles();
  });
};
function folders(list:HTMLElement){
  const containers=new Map([['',list]]);
  function drop(node:HTMLElement,path:string){
    node.ondragover=e=>{if(e.dataTransfer?.types.includes('application/x-eiksy'))e.preventDefault();};
    node.ondrop=e=>{
      const id=e.dataTransfer?.getData('application/x-eiksy');
      if(id){e.stopPropagation();e.preventDefault();moveTo(id,path);}
    };
  }
  if(layoutReady)drop(el('folder'),'');
  for(const path of layout.folders){
    const index=path.lastIndexOf('/');
    const parent=containers.get(index<0?'':path.slice(0,index))!;
    const group=document.createElement('details');
    group.open=!collapsed.has(path);
    group.ontoggle=()=>{if(group.isConnected){if(group.open)collapsed.delete(path);else collapsed.add(path);}};
    const title=document.createElement('summary');
    title.textContent=path.slice(index+1);
    const remove=button('×',()=>{
      layout.folders=layout.folders.filter(f=>f!==path);
      for(const [id,f] of layout.locations)if(f===path)layout.locations.delete(id);
      saveLayout();renderProfiles();
    });
    remove.title='Remove empty folder';
    remove.hidden=layout.folders.some(f=>f.startsWith(path+'/'))||[...layout.locations.values()].includes(path);
    title.append(remove);drop(title,path);
    const content=document.createElement('div');
    group.append(title,content);parent.append(group);containers.set(path,content);
  }
  return containers;
}
const favoriteKey=(id:string)=>'favorite:'+id;
function pinned(id:string){
  if(id.startsWith('log:')||id.startsWith('db:'))return layout.favorites.has(id);
  try{return localStorage.getItem(favoriteKey(id))==='1';}catch{return false;}
}
function connectionState(g:Workspace){
  if(g.loading)return 'Connecting';
  if(g.channels.shell?.closed)return g.channels.sftp?'SFTP only':'Closed';
  if(g.channels.shell&&g.channels.sftp)return 'Online';
  if(g.channels.shell)return 'SSH only';
  return g.channels.sftp?'SFTP only':'Failed';
}
function renderProfiles(focusId?:string) {
  const list=el('profiles');list.replaceChildren();
  const entries:EntryButton[]=[];
  const states=new Map<string,Set<string>>();
  for(const g of groups.values()){
    const labels=states.get(g.profile.id)??new Set<string>();
    labels.add(connectionState(g));states.set(g.profile.id,labels);
  }
  for(const p of overview.profiles) {
    const b=button(p.name,()=>{currentProfile=p;showProfile(p);});
    b.title='Double-click to connect · '+p.username+'@'+p.host+':'+p.port;
    b.ondblclick=()=>startSession(p,'shell');
    b.onkeydown=e=>{if(e.key==='Enter'){e.preventDefault();startSession(p,'shell');}};
    const small=document.createElement('small');
    small.textContent=p.username+'@'+p.host+':'+p.port;
    b.append(small);b.className='profile';
    for(const label of states.get(p.id)??['Offline']){
      const badge=document.createElement('small');
      badge.dataset.state=label;badge.textContent=label;b.append(badge);
    }
    entries.push({id:p.id,name:p.name,detail:small.textContent,kind:'SSH',b});
  }
  for(const p of dbProfiles){
    const detail=p.engine+(p.jump?' via '+(overview.profiles.find(s=>s.id===p.jump)?.name??'missing SSH profile'):'');
    entries.push({id:'db:'+p.id,name:p.name,detail,kind:'DB',b:button(p.name,()=>openDatabase(p))});
  }
  for(const item of sources){
    const s=item.source;
    const detail=s.kind==='elk'?s.index+' · '+s.base:(overview.profiles.find(p=>p.id===s.profile)?.name??'Missing SSH profile')+' · '+s.path;
    entries.push({id:'log:'+item.name,name:item.name,detail,kind:s.kind==='elk'?'ELK':'SYS',b:button(item.name,()=>startLogs(s.kind,item))});
  }
  let visible=sessionDirectory(entries.map(e=>({...e,searchText:[e.kind,e.detail,layout.locations.get(e.id)].join(' ')})),search.value,pinned);
  if(scope.value==='favorites')visible=visible.filter(e=>pinned(e.id));
  if(scope.value==='recent')visible=visible.filter(e=>layout.recent.includes(e.id)).sort((a,b)=>layout.recent.indexOf(a.id)-layout.recent.indexOf(b.id));
  const containers=scope.value||search.value.trim()?new Map([['',list]]):folders(list);
  el('noMatches').hidden=!!visible.length||(!scope.value&&!search.value.trim());
  for(const {id,name,detail,kind,b} of visible){
    b.classList.add('profile');
    b.dataset.kind=kind;
    if(kind!=='SSH'){
      const small=document.createElement('small');
      small.textContent=detail;b.append(small);b.title=detail;
    }
    const star=favoriteButton(name,pinned(id),value=>{
      try{
        if(kind!=='SSH'){
          if(value)layout.favorites.add(id);else layout.favorites.delete(id);
          saveLayout();
        }else if(value)localStorage.setItem(favoriteKey(id),'1');
        else localStorage.removeItem(favoriteKey(id));
      }catch{status('Could not save favorite.');return;}
      renderProfiles(id);
    });
    const row=document.createElement('div');row.className='session-row';
    row.append(b,star);
    if(layoutReady){
      row.draggable=true;
      row.ondragstart=e=>e.dataTransfer?.setData('application/x-eiksy',id);
      row.oncontextmenu=e=>{e.preventDefault();moveSession(id);};
      b.title+=' · Right-click to move';
    }
    (containers.get(layout.locations.get(id)??'')??list).append(row);
    if(focusId===id)star.focus();
  }
}
type EntryButton={id:string,name:string,detail:string,kind:string,b:HTMLButtonElement};
type LogPanel=ReturnType<typeof openLogs>;
const logTabs=new Map<string,{panel:LogPanel,label:string,item?:Item}>();
let sources:Item[]=[];
function sshSessions():LogSession[]{
  const sessions:LogSession[]=[];
  for(const g of groups.values()){
    const tab=Object.values(g.channels).find(t=>!t.closed);
    if(tab)sessions.push([tab.id,g.profile.name+' · '+g.profile.username+'@'+g.profile.host,g.profile.id]);
  }
  return sessions;
}
async function refreshSources(){
  const data=overview.storage==='unlocked'?await invoke<Item[]>('log_sources'):[];
  if(layoutReady)for(const item of sources)if(!data.some(s=>s.name===item.name)){
    forget(layout,'log:'+item.name);saveLayout();
  }
  sources=data;
  renderProfiles();
}
function startLogs(kind:'ssh'|'elk'|'file',item?:Item){
  if(item)remember('log:'+item.name);
  if(item)for(const [id,t] of logTabs)if(t.item?.name===item.name){selectView(id);return;}
  const id='log-'+(++serial);
  const label={ssh:'Syslog',elk:'Elasticsearch',file:'Local log'}[kind];
  const panel=openLogs(invoke,kind,item,sshSessions,next=>{
    const tab=logTabs.get(id);
    if(tab){tab.item=next;tab.label=next?.name??label;}
    renderTabs();void refreshSources().catch(report);
  });
  logTabs.set(id,{panel,label:item?.name??label,item});
  el('views').append(panel.panel);
  selectView(id);
}
function newSession(){
  const d=modal('New session');
  const choices=document.createElement('div');choices.className='session-types';
  function choice(label:string,action:()=>void){
    choices.append(button(label,()=>{d.close();action();}));
  }
  choice('SSH · Terminal and SFTP',()=>editProfile(null));
  choice('Database · PostgreSQL, MySQL, MongoDB',()=>editDatabase());
  choice('Elasticsearch · ELK',()=>startLogs('elk'));
  choice('Syslog · SSH and journal',()=>startLogs('ssh'));
  choice('Local log file',()=>startLogs('file'));
  d.append(choices,button('Cancel',()=>d.close()));
}

type DatabaseTab=ReturnType<typeof databasePanel>&{profile:DatabaseProfile};
const databases=new Map<string,DatabaseTab>();
let dbId='';
let dbProfiles:DatabaseProfile[]=[];

async function refreshDatabases(){
  const unlocked=overview.storage==='unlocked';
  dbProfiles=unlocked?await invoke<DatabaseProfile[]>('database_profiles'):[];
  if(unlocked&&!layoutReady){
    layout=readLayout(await invoke<string>('session_layout',{layout:null}));
    layoutReady=true;
  }
  scope.parentElement!.hidden=!unlocked;
  if(!unlocked){
    scope.value='';layoutReady=false;layout=readLayout('{}');collapsed.clear();
    databases.clear();dbId='';dbProfiles=[];
    el('db-view').replaceChildren();
    for(const t of logTabs.values())t.panel.dispose();
    logTabs.clear();
    for(const g of groups.values()){
      g.logs?.dispose();g.logs=undefined;
      if(g.view==='logs')g.view='shell';
    }
    if(lastSession&&!groups.has(lastSession))lastSession=null;
    if(selected&&selected!=='chat'&&!groups.has(selected))showProfile(null);
    else selectView(selected);
  }
  renderProfiles();
  await refreshSources();
}

function editDatabase(p?:DatabaseProfile){
  if(overview.storage!=='unlocked'){el('vault').click();return;}
  const dialog=modal(p?'Edit database':'New database');
  const name=field('Name','text',p?.name);
  const engine=document.createElement('select');
  for(const type of ['PostgreSQL','MySQL','MongoDB'])engine.add(new Option(type,type));
  engine.value=p?.engine??'PostgreSQL';
  const label=document.createElement('label');label.textContent='Engine';label.append(engine);dialog.append(label);
  const uri=field(p?'Re-enter connection URI':'Connection URI','password');
  uri.autocomplete='off';
  const tls=field('Use TLS and verify the database certificate','checkbox');tls.checked=p?.tls??true;
  const route=document.createElement('label');route.textContent='SSH jump host';
  const jump=document.createElement('select');
  jump.add(new Option('Direct connection',''));
  for(const ssh of overview.profiles)jump.add(new Option(ssh.name+' · '+ssh.username+'@'+ssh.host+':'+ssh.port,ssh.id));
  if(p?.jump&&!overview.profiles.some(s=>s.id===p.jump))jump.add(new Option('Missing SSH profile',p.jump));
  jump.value=p?.jump??'';
  route.append(jump);
  const hint=document.createElement('small');
  dialog.append(route,hint);
  function hints(){
    uri.placeholder=engine.value.toLowerCase()+'://user:password@host/database';
    hint.textContent=jump.value?'Verify the jump host key in Sessions first. Use a single database host. '+
      (tls.checked&&engine.value!=='PostgreSQL'?'TLS requires a certificate valid for 127.0.0.1.':'')+
      (!tls.checked?'Traffic beyond the SSH host is unencrypted.':''):'Credentials are stored in the vault.';
  }
  engine.onchange=jump.onchange=tls.onchange=hints;hints();
  modalButtons(dialog,'Save',async()=>{
    const saved=await invoke<DatabaseProfile>('database_save',{profile:{id:p?.id??'',name:name.value,engine:engine.value,tls:tls.checked,jump:jump.value||null},uri:uri.value.trim()});
    uri.value='';
    databases.delete(saved.id);
    await refreshDatabases();
    openDatabase(saved);
  });
}

function openDatabase(profile:DatabaseProfile){
  remember('db:'+profile.id);
  dbId=profile.id;
  const fresh=!databases.has(dbId);
  if(fresh){
    const panel=databasePanel(invoke,profile,ai=>{
      if(ai)void aiSettings().catch(report);
      else editDatabase(profile);
    });
    databases.set(dbId,{...panel,profile});
  }
  selectView('db:'+dbId);
  if(fresh)databases.get(dbId)?.load();
}
function closeDatabase(id:string){
  if(dbId===id)el('db-view').replaceChildren();
  databases.delete(id);
  afterClose('db:'+id);
}
function afterClose(id:string){
  const next=groups.keys().next().value??logTabs.keys().next().value??(databases.size?'db:'+databases.keys().next().value:null);
  if(lastSession===id)lastSession=next;
  if(selected===id)selectView(next);else renderTabs();
}
function renderDatabaseTabs(){
  const root=el('tabs'),actions=el('actions'),view=el('db-view');
  for(const [id,tab] of databases){
    const wrap=document.createElement('div');wrap.className='tab';
    const open=button(tab.profile.name,()=>openDatabase(tab.profile));
    open.dataset.kind='DB';open.classList.toggle('active',selected==='db:'+id);
    const close=button('×',()=>closeDatabase(id));close.title='Close '+tab.profile.name;
    wrap.append(open,close);root.append(wrap);
  }
  if(!selected?.startsWith('db:'))return;
  const active=databases.get(dbId);
  if(!active)return;
  const p=active.profile;
  const connection=document.createElement('small');
  connection.textContent=(p.jump?'SSH · ':'')+(p.tls?'TLS':'No DB TLS');
  actions.append(connection);
  actions.append(button('Edit',()=>editDatabase(p)),button('Delete',async()=>{
    const d=modal('Delete database profile?');
    const text=document.createElement('p');text.textContent='Remove '+p.name+' from the vault? The database itself will be kept.';d.append(text);
    modalButtons(d,'Delete',async()=>{
      await invoke('database_remove',{id:p.id});
      forget(layout,'db:'+p.id);saveLayout();closeDatabase(p.id);await refreshDatabases();
    });
  }));
  if(view.firstChild!==active.panel)view.replaceChildren(active.panel);
}

function selectView(id:string|null) {
  el('db-view').hidden=!id?.startsWith('db:');
  if(id?.startsWith('db:'))dbId=id.slice(3);
  for(const [key,tab] of logTabs)tab.panel.show(id===key);
  selected=id;
  const group=id?groups.get(id):undefined;
  if(id!=='chat')lastSession=id;
  if(group)currentProfile=group.profile;
  for(const g of groups.values()){
    for(const t of Object.values(g.channels))t.panel.hidden=g!==group||g.view!==t.mode;
    g.logs?.show(g===group&&g.view==='logs');
    if(g.agent)g.agent.hidden=g!==group||g.view!=='agent';
  }
  const chat=id==='chat';
  el('sessions').classList.toggle('active',!chat);
  el('chat').classList.toggle('active',chat);
  el('directory').hidden=chat;
  el('ai-side').hidden=!chat;
  el('welcome').hidden=id!==null;
  el('notice').hidden=true;
  if(chatPanel)chatPanel.hidden=!chat;
  renderTabs();
  if(!group)return;
  if(group.view==='logs'){
    if(!group.logs){
      group.logs=openLogs(invoke,'ssh',undefined,()=>sshSessions().filter(t=>Object.values(group.channels).some(c=>c.id===t[0])),()=>{void refreshSources().catch(report);});
      el('views').append(group.logs.panel);
    }
    return;
  }
  if(group.view==='agent'&&group.anchor){
    if(!group.agent){
      group.agent=makeAgentPanel(group.anchor);
      group.agent.classList.add('full-chat');
      el('views').append(group.agent);
    }
    return;
  }
  const mode=group.view==='agent'?'shell':group.view;
  const tab=group.channels[mode];
  if(tab){
    if(mode==='shell')requestAnimationFrame(()=>{
      if(!tab.panel.hidden&&!tab.closed){tab.fit?.fit();tab.terminal?.focus();}
    });
    return;
  }
  const notice=el('notice');
  notice.hidden=false;
  const text=document.createElement('p');
  text.textContent=group.errors[mode]??(group.loading?'Connecting to '+group.profile.host+'…':'Connection unavailable');
  notice.replaceChildren(text);
  if(!group.loading){
    notice.append(button('Retry',()=>schedule(group,mode)));
    if(!group.anchor)notice.append(button('Authentication',async()=>{
      await closeGroup(group);
      authProfile(group.profile);
    }));
  }
}

async function closeGroup(g:Workspace){
  if(!groups.delete(g.key))return;
  renderProfiles();
  g.agent?.remove();g.logs?.dispose();
  const channels=Object.values(g.channels);
  for(const tab of channels){
    tab.closed=true;tab.cleanup?.();tab.terminal?.dispose();tab.panel.remove();
  }
  afterClose(g.key);
  if(selected)logTabs.get(selected)?.panel.show(true);
  await Promise.all(channels.map(t=>invoke('session_close',{id:t.id})));
}

function renderTabs(){

  const root=el('tabs');root.replaceChildren();
  for(const g of groups.values()){
    const wrap=document.createElement('div');wrap.className='tab';
    const open=button(g.profile.name,()=>selectView(g.key));
    open.dataset.kind='SSH';open.dataset.state=connectionState(g);
    open.title=g.profile.username+'@'+g.profile.host+' · '+open.dataset.state;
    if(selected===g.key)open.className='active';
    const close=button('×',()=>closeGroup(g));
    close.title='Close '+g.profile.name+' and its forwards';
    wrap.append(open,close);root.append(wrap);
  }
  const actions=el('actions');actions.replaceChildren();
  renderDatabaseTabs();
  for(const [key,t] of logTabs){
    const wrap=document.createElement('div');wrap.className='tab';
    const open=button(t.label,()=>selectView(key));open.dataset.kind='LOG';
    open.classList.toggle('active',selected===key);
    const close=button('×',()=>{t.panel.dispose();logTabs.delete(key);afterClose(key);});
    close.title='Close '+t.label;wrap.append(open,close);root.append(wrap);
  }
  if(!root.childElementCount)root.textContent=selected==='chat'?'AI chat':'Sessions';
  root.querySelector('.active')?.scrollIntoView({block:'nearest',inline:'nearest'});
  const current=selected?groups.get(selected):undefined;
  if(current){
    const detail=document.createElement('small');
    detail.textContent=current.profile.username+'@'+current.profile.host;
    actions.append(detail);
  }else if(currentProfile&&selected===null){
    const p=currentProfile;
    actions.append(button('Edit',()=>editProfile(p)),button('Authentication',()=>authProfile(p)),button('Delete',async()=>{
      if(!confirm('Delete this profile?'))return;
      await invoke('profile_remove',{id:p.id});forget(layout,p.id);saveLayout();if(pinned(p.id))localStorage.removeItem(favoriteKey(p.id));currentProfile=null;await refresh();showProfile(null);
    }));
  }
  const sub=el('tools');sub.replaceChildren();sub.hidden=!current;
  if(current){
    for(const [view,label] of [['shell','Terminal'],['sftp','SFTP'],['logs','Logs'],['agent','AI']] as const){
      const b=button(label,()=>{current.view=view;selectView(current.key);});
      b.classList.toggle('active',current.view===view);
      sub.append(b);
    }
    const gear=button('⚙',()=>current.view==='agent'?aiSettings():forwardSettings());
    gear.title=current.view==='agent'?'AI settings':'Port forwarding';
    sub.append(gear);
  }
}

function startSession(profile:Profile,mode:Mode){
  remember(profile.id);
  const group:Workspace={key:'workspace-'+(++serial),profile,view:mode,channels:{},errors:{},loading:false};
  groups.set(group.key,group);
  schedule(group,mode);
}

// Serialize trust prompts because the native workspace holds one pending host key.
function schedule(g:Workspace,first:Mode){
  if(g.loading)return;
  g.loading=true;g.errors={};renderProfiles();selectView(g.key);
  queue=queue.then(async()=>{
    for(const mode of [first,first==='shell'?'sftp':'shell'] as Mode[]){
      if(!groups.has(g.key)||g.channels[mode])continue;
      try{
        const tab=await connect(g,mode);
        if(!tab)break;
        g.channels[mode]=tab;
        g.anchor??=tab.id;
        if(mode==='shell')openShell(tab);else openFiles(tab);
      }catch(error){
        g.errors[mode]=String(error);
        if(!g.anchor){
          g.errors.shell=g.errors.sftp=String(error);
          break;
        }
      }
      if(selected===g.key)selectView(g.key);
    }
  }).catch(report).finally(()=>{
    g.loading=false;renderProfiles();
    if(selected===g.key)selectView(g.key);else renderTabs();
  });
}

function showProfile(profile:Profile|null) {
  let panel=el('welcome');
  if(!panel){panel=document.createElement('section');panel.id='welcome';panel.className='welcome';el('views').append(panel);}
  panel.replaceChildren();const heading=document.createElement('h1');heading.textContent=profile?.name??'Open a session';panel.append(heading);
  if(profile){const detail=document.createElement('p');detail.textContent=profile.username+'@'+profile.host+':'+profile.port+' · '+(profile.fileKey?'Private key · '+profile.identity:profile.authentication.replace('_',' '));panel.append(detail,button('Open terminal',()=>startSession(profile,'shell')),button('Browse files',()=>startSession(profile,'sftp')));}
  else{const p=document.createElement('p');p.textContent='Double-click SSH to connect or select a database or log source.';panel.append(p,button('New session',newSession));}
  selectView(null);
}
function editProfile(p:Profile|null) {
  const d=modal(p?'Edit SSH profile':'New SSH profile');const name=field('Name','text',p?.name),host=field('Host','text',p?.host),port=field('Port','number',String(p?.port??22)),username=field('Username','text',p?.username);
  const label=document.createElement('label');
  label.textContent='Jump host';
  const jump=document.createElement('select');
  jump.add(new Option('Direct connection',''));
  for(const candidate of overview.profiles) {
    if(candidate.id===p?.id || candidate.id.toLowerCase()==='none')continue;
    jump.add(new Option(candidate.name+' · '+candidate.username+'@'+candidate.host+':'+candidate.port,candidate.id));
  }
  // Never silently turn an unresolved imported route into a direct connection.
  const route=p?.jump?.trim();
  if(route && route.toLowerCase()!=='none') {
    jump.value=route;
    if(jump.selectedIndex<0)jump.add(new Option('Unavailable · '+route,route,true,true));
  }
  label.append(jump);d.append(label);
  modalButtons(d,'Save',async()=>{
    const id=await invoke<string>('profile_save',{id:p?.id??null,name:name.value,host:host.value,port:Number(port.value),username:username.value,jump:jump.value||null});
    await refresh();
    currentProfile=overview.profiles.find(x=>x.id===id)??null;
    showProfile(currentProfile);
  });
}
function authProfile(p:Profile) {
  const d=modal('SSH authentication');
  const method=document.createElement('select');
  if(p.identity)method.add(new Option('Private key · '+p.identity,'identity_file'));
  for(const [value,title] of [['agent','SSH agent'],['password','Password'],['private_key','Private key · choose file'],['gssapi','Kerberos']]){
    method.add(new Option(title,value));
  }
  method.value=p.fileKey?'identity_file':p.authentication;
  d.append(method);
  const secret=field('Password','password');
  const key=field('Key file','file');
  const pass=field('Private key passphrase','password');
  const clear=field('Remove saved passphrase','checkbox');
  const update=()=>{
    secret.parentElement!.hidden=method.value!=='password';
    key.parentElement!.hidden=method.value!=='private_key';
    pass.parentElement!.hidden=!['identity_file','private_key'].includes(method.value);
    clear.parentElement!.hidden=method.value!=='identity_file'||!p.hasPassphrase;
    pass.disabled=method.value==='identity_file'&&clear.checked;
  };
  clear.onchange=method.onchange=update;update();
  modalButtons(d,'Save',async()=>{
    let value=method.value==='password'?secret.value:'';
    const imported=method.value==='identity_file';
    if(imported&&p.fileKey&&!pass.value&&!clear.checked)return;
    if(method.value==='private_key'){
      const f=key.files?.[0];
      if(!f||f.size>1024*1024)throw new Error('Choose a private key up to 1 MiB');
      value=await f.text();
    }
    try{
      await invoke('profile_auth',{id:p.id,method:method.value,secret:value,
        passphrase:method.value==='private_key'||(imported&&!clear.checked)?pass.value:''});
    }finally{secret.value='';pass.value='';value='';}
    await refresh();
    currentProfile=overview.profiles.find(x=>x.id===p.id)??null;
    showProfile(currentProfile);
  });
}
async function connect(g:Workspace,mode:Mode) {
  const p=g.profile;
  let reply=await invoke<Connect>('session_connect',{id:p.id,mode,anchor:g.anchor??null});
  for(let i=0;reply.trust&&i<16;i++) {
    const key=reply.trust;
    const allow=groups.has(g.key)&&confirm('Unknown host key for '+key.host+':'+key.port+'\n'+key.fingerprint+'\nVerify the fingerprint independently. Trust this key?');
    reply=await invoke<Connect>('approve_host',{fingerprint:key.fingerprint,allow});
    if(!allow)throw new Error('Host key not approved.');
  }
  if(!reply.session)throw new Error('Connection not established');
  if(!groups.has(g.key)){await invoke('session_close',{id:reply.session});return;}
  const panel=document.createElement('section');panel.className='session-view';panel.hidden=true;el('views').append(panel);
  const tab:Tab={id:reply.session,profile:reply.profile??p.name,mode,panel,path:'.',closed:false,polling:false};
  if(reply.warning)status(reply.warning);
  return tab;
}
function openShell(tab:Tab) {
  const holder=document.createElement('div');holder.className='terminal';tab.panel.append(holder);
  const terminal=new Terminal({cursorBlink:true,scrollback:3000,theme:{cursor:'#f2c55c',background:'#080808',foreground:'#f4f1ea'},fontSize:14});
  const fit=new FitAddon();terminal.loadAddon(fit);terminal.open(holder);tab.terminal=terminal;tab.fit=fit;
  terminal.onData(data=>{if(!tab.closed)void invoke('shell_input',{id:tab.id,data}).catch(report);});
  terminal.onResize(({cols,rows})=>{if(!tab.closed)void invoke('shell_resize',{id:tab.id,columns:cols,rows}).catch(report);});
  const observer=new ResizeObserver(()=>{if(!tab.panel.hidden&&!tab.closed)try{fit.fit();}catch{/* layout not ready */}});observer.observe(holder);
  const timer=window.setInterval(async()=>{if(tab.closed||tab.polling)return;tab.polling=true;try{
    for(const event of await invoke<ShellEvent[]>('shell_poll',{id:tab.id})) {
      if(event.kind==='output'&&event.bytes)terminal.write(new Uint8Array(event.bytes));
      if(event.kind==='notice')terminal.writeln('\r\n['+event.text+']');
      if(event.kind==='closed'){terminal.writeln('\r\n[Connection closed '+(event.error??event.status??'')+']');tab.closed=true;window.clearInterval(timer);renderProfiles();renderTabs();}
    }
  }catch(error){report(error);}finally{tab.polling=false;}},100);
  tab.cleanup=()=>{observer.disconnect();window.clearInterval(timer);};
}
function openFiles(tab:Tab) {
  const tree=new FolderTree();
  function block(tag:string,cls:string,text=''){
    const node=document.createElement(tag);
    node.className=cls;
    node.textContent=text;
    return node;
  }
  const bar=block('div','filebar');
  const path=document.createElement('input');
  path.value=tab.path;
  path.setAttribute('aria-label','Remote path');
  const browser=block('div','file-browser');
  const folders=block('div','folder-tree');
  folders.setAttribute('aria-label','Remote folders');
  const list=block('div','filelist');
  const summary=block('div','file-summary','Loading…');
  summary.setAttribute('role','status');
  const load=async(p:string)=>{await invoke('sftp_list',{id:tab.id,path:p||'.'});};
  path.onkeydown=e=>{if(e.key==='Enter')void load(path.value).catch(report);};
  const filter=document.createElement('input');
  filter.type='search';filter.placeholder='Filter files and folders';filter.setAttribute('aria-label',filter.placeholder);
  const progress=document.createElement('progress');
  progress.hidden=true;progress.setAttribute('aria-label','File transfer');
  const upload=document.createElement('input');
  upload.type='file';upload.hidden=true;upload.multiple=true;
  let targetDir='',transferring=false;
  const queue: Array<{file:File,dir:string}>=[];
  function activity(label:string){
    summary.textContent=label;progress.hidden=!label;
  }
  async function nextUpload(){
    const next=queue.shift();
    if(!next){transferring=false;progress.hidden=true;return;}
    const {file,dir}=next;
    const destination=join(dir,file.name);
    activity('Uploading '+file.name+' · '+fileSize(file.size)+' · '+queue.length+' remaining');
    try{
      const bytes=new Uint8Array(await file.arrayBuffer());
      await invoke('sftp_upload',{id:tab.id,path:destination,bytes:Array.from(bytes)});
    }catch(error){finishTransfer(String(error));}
  }
  function finishTransfer(label:string){
    queue.length=0;transferring=false;progress.hidden=true;summary.textContent=label;status(label);
  }
  function confirmFiles(files:File[],dir:string){
    if(!files.length)return;
    if(transferring)return status('Wait for the current transfer.');
    if(files.some(f=>f.size>16*1024*1024))return status('File limit is 16 MiB per file.');
    const d=modal('Upload to '+dir+'?');
    const names=block('pre','transfer-list',files.map(f=>f.name+' · '+fileSize(f.size)).join('\n'));
    d.append(names,block('p','','Existing files will be kept. The queue stops on the first error.'));
    modalButtons(d,'Upload',async()=>{
      transferring=true;
      queue.push(...files.map(file=>({file,dir})));
      void nextUpload();
    });
  }
  function chooseUpload(dir:string){targetDir=dir;upload.click();}
  upload.onchange=()=>{confirmFiles(Array.from(upload.files??[]),targetDir);upload.value='';};
  browser.ondragover=e=>{e.preventDefault();browser.classList.add('drop-target');};
  browser.ondragleave=e=>{if(!browser.contains(e.relatedTarget as Node|null))browser.classList.remove('drop-target');};
  browser.ondrop=e=>{
    e.preventDefault();browser.classList.remove('drop-target');
    const row=(e.target as HTMLElement).closest<HTMLElement>('[data-directory]');
    confirmFiles(Array.from(e.dataTransfer?.files??[]),row?.dataset.directory??tab.path);
  };
  function download(remote:string){
    if(transferring)return status('Wait for the current transfer.');
    const d=modal('Download to Downloads?');
    d.append(block('pre','transfer-list',remote));
    modalButtons(d,'Download',async()=>{
      await invoke('sftp_download',{id:tab.id,path:remote});
      transferring=true;activity('Downloading '+remote+'…');
    });
  }
  async function edit(remote:string,proposal?:FileProposal){
    const fresh=proposal?.action==='create';
    const d=modal(fresh?'New text file':'Edit remote file');
    d.classList.add('file-editor');
    const name=document.createElement('input');
    name.value=remote;name.readOnly=!fresh;name.setAttribute('aria-label','Remote file path');
    const host=block('div','editor-host');
    const info=block('small','','Opening…');
    const controls=block('footer','');
    d.append(name,host,info,controls);
    let busy=false, original='',dirty=false;
    let view:ReturnType<typeof import('./fileEditor').editor>|undefined;
    function close(){
      if(busy)return;
      if(view&&view.text()!==original&&!dirty){
        dirty=true;info.textContent='Unsaved changes. Choose Discard to close.';
        cancel.textContent='Discard';return;
      }
      d.close();
    }
    const cancel=button('Close',close);
    controls.append(cancel);
    d.oncancel=e=>{e.preventDefault();close();};
    d.addEventListener('close',()=>{view?.destroy();d.classList.remove('file-editor');d.oncancel=null;},{once:true});
    try{
      const [{editor},old]=await Promise.all([import('./fileEditor'),fresh?'':invoke<string>('sftp_text',{id:tab.id,path:remote,original:null,content:null})]);
      if(!d.open||!host.isConnected)return;
      original=old;
      let draft=old;
      if(fresh)draft=proposal.text??'';
      if(proposal?.action==='edit'){
        const find=proposal.find??'',at=old.indexOf(find);
        if(!find||at<0||old.lastIndexOf(find)!==at)throw Error('Expected text is missing or ambiguous. No change made.');
        draft=old.slice(0,at)+(proposal.text??'')+old.slice(at+find.length);
      }
      const reviewing=proposal?.action==='edit'||!!draft&&fresh;
      view=editor(host,remote,old,draft,reviewing);
      info.textContent=reviewing?'Review the proposed changes before saving.':'UTF-8 · 1 MiB maximum';
      const diff=button('Diff',()=>{diff.classList.toggle('active',!!view?.toggle());});
      diff.classList.toggle('active',reviewing);
      const share=button('Attach to AI',()=>{
        const text=view!.excerpt();
        if(!text.trim()||Array.from(text).length>64000||/PRIVATE KEY/i.test(text)){
          info.textContent='Select up to 64,000 characters without private keys.';return;
        }
        const group=Array.from(groups.values()).find(g=>g.channels.sftp===tab);
        if(!group?.anchor||overview.storage!=='unlocked'){info.textContent='Unlock the vault and open a session first.';return;}
        if(view!.text()!==original){info.textContent='Save your changes before switching to AI.';return;}
        group.view='agent';selectView(group.key);
        if(group.agent?.dispatchEvent(new CustomEvent('file-excerpt',{detail:text,cancelable:true})))d.close();
        else info.textContent='Finish the current AI request or remove the existing attachment first.';
      });
      const save=button(fresh?'Create file':'Save changes',async()=>{
        const path=name.value;
        if(!path.trim()||path.endsWith('/')||/[\x00-\x1f]/.test(path)){info.textContent='Enter a file path.';return;}
        busy=true;host.inert=controls.inert=name.disabled=true;info.textContent='Saving…';
        try{
          await invoke('sftp_text',{id:tab.id,path,content:view!.text(),original:fresh?null:original});
          d.close();status('Saved '+path);void load(parentDirectory(path)).catch(report);
        }catch(e){info.textContent=String(e);}
        finally{busy=false;host.inert=controls.inert=name.disabled=false;}
      });
      host.oninput=()=>{dirty=false;cancel.textContent='Close';};
      controls.append(diff,share,save);
      if(fresh&&!proposal.text)name.focus();
    }catch(error){info.textContent=String(error);}
  }
  function newFile(dir:string){return edit(join(dir,''),{action:'create',path:dir});}
  function actions(e:Pick<MouseEvent,'clientX'|'clientY'>,remote:string,folder:boolean){
    const menu=document.createElement('dialog');menu.className='file-menu';
    const add=(label:string,fn:()=>void)=>menu.append(button(label,()=>{menu.close();fn();}));
    if(folder){
      add('Open folder',()=>void load(remote).catch(report));
      add('Upload here',()=>chooseUpload(remote));
      add('New text file',()=>void newFile(remote));
    }else{
      add('Edit text',()=>void edit(remote));
      add('Download',()=>download(remote));
    }
    menu.onclose=()=>menu.remove();
    menu.onclick=event=>{if(event.target===menu)menu.close();};
    document.body.append(menu);menu.showModal();
    menu.style.left=Math.max(0,Math.min(e.clientX,innerWidth-menu.offsetWidth))+'px';
    menu.style.top=Math.max(0,Math.min(e.clientY,innerHeight-menu.offsetHeight))+'px';
  }
  tab.panel.addEventListener('file-action',event=>{
    const file=(event as CustomEvent<FileProposal>).detail;
    if(file.action==='upload')chooseUpload(file.path);
    else if(file.action==='download')download(file.path);
    else void edit(file.path,file);
  });
  bar.append(button('↑ Up',()=>load(parentDirectory(tab.path))),path,button('Open',()=>load(path.value)),
    button('Refresh',()=>load(tab.path)),filter,button('New text file',()=>newFile(tab.path)),button('Upload',()=>chooseUpload(tab.path)),upload);
  browser.append(folders,list);
  tab.panel.append(bar,browser,progress,summary);
  filter.oninput=()=>{
    const needle=filter.value.trim().toLowerCase();
    for(const row of Array.from(list.querySelectorAll('button')))row.hidden=!row.title.toLowerCase().includes(needle);
  };

  function renderTree(){
    const scroll=folders.scrollTop;
    folders.replaceChildren(block('div','file-heading','Folders'));
    for(const row of tree.rows()){
      const branch=block('div','folder-node');
      branch.style.paddingLeft=8+row.depth*15+'px';
      const open=tree.expanded.has(row.path);
      const toggle=button(open?'▾':'▸',async()=>{
        if(!tree.children.has(row.path))return load(row.path);
        if(open)tree.expanded.delete(row.path);
        else tree.expanded.add(row.path);
        renderTree();
      });
      toggle.setAttribute('aria-expanded',String(open));
      toggle.setAttribute('aria-label',(open?'Collapse ':'Expand ')+row.name);
      if(tree.children.get(row.path)?.length===0)toggle.style.visibility='hidden';
      const label=button(row.name,()=>load(row.path));
      label.title=row.path;
      branch.dataset.directory=row.path;
      branch.oncontextmenu=e=>{e.preventDefault();actions(e,row.path,true);};
      if(row.path===tab.path)branch.classList.add('current');
      branch.append(toggle,label);
      folders.append(branch);
    }
    folders.scrollTop=scroll;
  }

  function directory(remotePath:string,entries:Entry[]){
    if(list.childElementCount&&tab.path!==remotePath)filter.value='';
    tab.path=path.value=remotePath;
    tree.visit(remotePath,entries);
    renderTree();
    list.replaceChildren();
    list.scrollTop=0;
    const heading=block('div','file-heading file-row');
    heading.append(block('span','','Name'),block('span','','Size'));
    list.append(heading);
    let count=0;
    for(const entry of entries){
      const remote=join(tab.path,entry.name);
      if(entry.dir)count++;
      const item=button('',async()=>{
        if(entry.dir)return load(remote);
        const rect=item.getBoundingClientRect();
        actions({clientX:rect.left+30,clientY:rect.top},remote,false);
      });
      if(entry.dir)item.dataset.directory=remote;
      item.oncontextmenu=e=>{e.preventDefault();actions(e,remote,entry.dir);};
      item.className='file-row';
      item.title=entry.name;
      item.append(block('span',entry.dir?'dir-name':'file-name',entry.name),
        block('span','file-size',entry.dir?'Folder':fileSize(entry.size)));
      list.append(item);
    }
    if(!entries.length)list.append(block('p','file-summary','Empty folder'));
    filter.dispatchEvent(new Event('input'));
    if(!transferring)summary.textContent=count+' folders  ·  '+(entries.length-count)+' files';
  }

  void load('.').catch(report);
  const timer=window.setInterval(async()=>{
    if(tab.closed||tab.polling)return;
    tab.polling=true;
    try{
      const ev=await invoke<FileEvent|null>('sftp_poll',{id:tab.id});
      if(!ev)return;
      if(ev.kind==='directory')directory(ev.path??'.',sortedEntries(ev.entries??[]));
      else if(ev.kind==='downloaded')finishTransfer('Saved to '+ev.path);
      else if(ev.kind==='uploaded'){if(queue.length)await nextUpload();else{finishTransfer('Upload complete');await load(tab.path);}}
      else if(ev.kind==='failed'){if(ev.operation==='list')summary.textContent=ev.message??'Cannot load folder';else finishTransfer(ev.message??'Transfer failed');path.value=tab.path;}
    }catch(error){if(transferring)finishTransfer(String(error));else report(error);}finally{tab.polling=false;}
  },180);
  tab.cleanup=()=>window.clearInterval(timer);
}
function makeAgentPanel(session:string|null) {
  const panel=document.createElement('div');panel.className='agent';
  const header=document.createElement('div');header.className='agent-head';header.textContent=session?'Eiksy · Session agent':'AI chat · tools disabled';
  if(overview.storage!=='unlocked'){
    const note=document.createElement('p');note.textContent='Unlock the vault to use AI and manage your provider.';
    panel.append(header,note,button('Unlock vault',()=>el('vault').click()));
    return panel;
  }
  const transcript=document.createElement('div');transcript.className='transcript';
  const request=document.createElement('textarea');request.placeholder=session?'Ask Eiksy or /run uptime':'Describe what you need…';
  const approvals=document.createElement('div');approvals.className='approvals';
  const preview=document.createElement('section');
  preview.hidden=true;
  const excerpt=document.createElement('textarea');
  excerpt.maxLength=64000;
  excerpt.spellcheck=false;
  excerpt.setAttribute('aria-label','Terminal excerpt');
  const note=document.createElement('small');
  const discard=()=>{preview.hidden=true;excerpt.value='';send.textContent='Send';};
  preview.append(note,excerpt,button('Remove',discard));
  const attach=button('Attach terminal text',()=>{
    const tab=Array.from(groups.values()).find(g=>g.anchor===session)?.channels.shell;
    if(!tab?.terminal||tab.closed)throw Error('Open the SSH terminal first.');
    pickTerminal(tab.terminal,({text,label})=>{
      note.textContent=label+' · Review for secrets. Sent once for analysis only.';
      excerpt.value=text;
      preview.hidden=false;
      send.textContent='Send with excerpt';
    });
  });
  let busy=false, stopped=false;
  panel.addEventListener('file-excerpt',event=>{
    if(busy||!preview.hidden){event.preventDefault();return;}
    note.textContent='File excerpt · Review for secrets. Sent once for analysis only.';
    excerpt.value=(event as CustomEvent<string>).detail;
    preview.hidden=false;send.textContent='Send with excerpt';
  });
  const stop=button('Stop after current step',()=>{stopped=true;stop.disabled=true;});
  stop.hidden=true;
  const send=button('Send',async()=>{
    if(!request.value.trim())return;
    await run(async()=>{
      const terminal=preview.hidden?null:excerpt.value;
      if(terminal!==null&&!terminal.trim())throw Error('Remove the empty excerpt or attach terminal text.');
      const result=await invoke<AgentResult>('ai_ask',{session,text:request.value,diagnostic:null,terminal});
      discard();
      request.value='';
      return result;
    });
  });
  const reset=button('New chat',async()=>{discard();await invoke('ai_reset',{session});render(await invoke<AgentResult>('ai_snapshot',{session}));});
  async function run(start:()=>Promise<AgentResult>){
    if(busy)return;
    busy=send.disabled=reset.disabled=request.disabled=true;
    attach.disabled=preview.inert=true;
    stop.hidden=!session;
    stop.disabled=stopped=false;
    try{
      const result=await start();
      render(result);
      if(session&&result.limits.share)await continueDiagnostics(result,
        ()=>panel.isConnected&&!panel.hidden&&!stopped,
        async diagnostic=>{
          send.textContent='Analyzing…';
          const answer=await invoke<AgentResult>('ai_ask',{session,text:'',diagnostic});
          render(answer);
          return answer;
        },result.limits.steps);
    }finally{
      attach.disabled=preview.inert=false;
      stop.hidden=true;
      busy=reset.disabled=request.disabled=false;
      send.textContent=preview.hidden?'Send':'Send with excerpt';
      send.disabled=!!approvals.querySelector('.pending');
    }
  }
  function render(result:AgentResult) {
    transcript.replaceChildren();approvals.replaceChildren();
    for(const message of result.messages){const item=document.createElement('div');item.className='message '+message.role;const label=document.createElement('strong');label.textContent=message.role;const text=document.createElement('pre');text.textContent=message.text;item.append(label,text);transcript.append(item);}
    if(result.last_result){const out=document.createElement('pre');out.className='output';out.textContent='$ '+result.command+' • exit '+String(result.last_result.status)+(result.last_result.truncated?' • truncated':'')+'\n'+result.last_result.stdout+'\n'+result.last_result.stderr;transcript.append(out);}
    send.disabled=busy||!!result.pending;
    if(result.file&&session){
      const file=result.file;
      approvals.append(button('Review SFTP '+file.action,()=>{
        const g=Array.from(groups.values()).find(g=>g.anchor===session);
        if(!g?.channels.sftp||g.channels.sftp.closed)throw Error('Connect SFTP in this session first.');
        g.view='sftp';selectView(g.key);
        g.channels.sftp.panel.dispatchEvent(new CustomEvent('file-action',{detail:file}));
      }));
    }else if(result.pending&&session){
      const desc=document.createElement('pre');
      desc.className='pending';
      desc.textContent=result.pending.target_label+'\n'+result.pending.command;
      const id=result.pending.id;
      const decide=(decision:string)=>run(()=>invoke<AgentResult>('ai_decide',{session,id,decision}));
      approvals.append(desc,button('Allow once',()=>decide('allow')),button('Deny',()=>decide('deny')),button('Permissions',()=>aiSettings(session)));
    }else if(result.review_id&&session){
      const preview=document.createElement('pre');
      preview.textContent=result.preview||'';
      approvals.append('Review filtered output before sharing with the AI provider',preview,
        button('Share and continue',()=>run(()=>invoke<AgentResult>('ai_ask',{session,text:'',diagnostic:result.review_id,reviewed:true}))),
        button('Keep local',()=>approvals.replaceChildren()));
    }else if(result.diagnostic_id&&session){
      approvals.append(button('Continue analysis',()=>run(()=>invoke<AgentResult>('ai_ask',{session,text:'',diagnostic:result.diagnostic_id}))));
    }else if(result.last_result&&session&&!result.limits.share){
      approvals.append('Output stays local. Enable diagnostic feedback in Tool permissions for future requests.');
    }
    transcript.scrollTop=transcript.scrollHeight;
  }
  panel.addEventListener('refresh-agent',()=>void invoke<AgentResult>('ai_snapshot',{session}).then(render).catch(report));
  panel.append(header,reset,transcript,approvals);if(session)panel.append(attach,preview);panel.append(request);panel.append(send,stop);void invoke<AgentResult>('ai_snapshot',{session}).then(render).catch(report);return panel;
}
function clearAgents(){
  chatPanel?.remove();chatPanel=null;
  for(const g of groups.values()){g.agent?.remove();g.agent=undefined;}
}
function openChat(){
  if(!chatPanel){chatPanel=makeAgentPanel(null);chatPanel.classList.add('full-chat');el('views').append(chatPanel);}
  selectView('chat');
}
type Provider={endpoint:string;model:string;cloud:boolean};
type Utility = {automatic:boolean;patterns:string[];name:string;group:string;blocked:boolean;};
type Permissions = {limits:Limits;tools:Utility[];pending:AgentResult['pending']};

function permissionTab(d:HTMLDialogElement, parent:HTMLElement, preferred?:string){
  const sessions=document.createElement('select');
  sessions.setAttribute('aria-label','SSH session');
  for(const g of groups.values()){
    if(g.anchor)sessions.add(new Option(g.profile.name+' · '+g.profile.username+'@'+g.profile.host+' · '+g.key,g.anchor));
  }
  if(preferred)sessions.value=preferred;
  const hint=document.createElement('p');
  hint.textContent='Only listed diagnostic patterns can run automatically. Other arguments always require confirmation. Ask revokes all grants for that utility. Block also rejects pending requests. Rules reset on new chat, provider change, lock or disconnect.';
  const body=document.createElement('div');
  const error=document.createElement('p');
  error.setAttribute('role','alert');
  parent.append(button('Close',()=>d.close()),sessions,hint,error,body);
  if(!sessions.length){
    sessions.hidden=true;
    hint.textContent='Open an SSH session to manage Eiksy tool permissions. Standalone chat cannot run commands.';
    return;
  }
  async function refreshRules(change?:[string,string],decision?:[string,string],limits?:Limits){
    const session=sessions.value;
    if(!decision&&!change)body.replaceChildren();
    sessions.disabled=true;
    body.inert=true;
    error.textContent='';
    try{
      if(decision){
        try{await invoke('ai_decide',{session,id:decision[0],decision:decision[1]});}
        catch(reason){error.textContent=String(reason);}
      }
      const data=await invoke<Permissions>('ai_permissions',{session,change:change??null,limits:limits??null});
      body.replaceChildren();
      const pending=data.pending;
      if(pending){
        const box=document.createElement('section');
        box.className='tool-request';
        const desc=document.createElement('pre');
        desc.textContent='Run on '+pending.target_label+'?\n'+pending.command;
        box.append(desc);
        for(const [title,action] of [['Allow once','allow'],['Deny','deny']]){
          box.append(button(title,()=>refreshRules(undefined,[pending.id,action])));
        }
        body.append(box);
      }
      const share=document.createElement('input');
      share.type='checkbox';share.checked=data.limits.share;
      const consent=document.createElement('label');
      consent.append(share,' Send filtered diagnostics to AI for follow-up steps in this session. Host and network details may be included. Logs and file output require review.');
      const steps=field('Max steps (1–12)','number',String(data.limits.steps));
      const timeout=field('Timeout in seconds (3–120)','number',String(data.limits.timeout));
      steps.min='1';steps.max='12';timeout.min='3';timeout.max='120';
      body.append(consent,steps.parentElement!,timeout.parentElement!,button('Apply agent settings',()=>refreshRules(undefined,undefined,{share:share.checked,steps:+steps.value,timeout:+timeout.value})));
      body.append(button('Enable all listed diagnostics',()=>refreshRules(['*','auto'])),
        button('Ask for all commands',()=>refreshRules(['*','ask'])));
      let group='';
      for(const tool of data.tools){
        if(group!==tool.group){
          group=tool.group;
          const heading=document.createElement('h3');
          heading.textContent=group;
          body.append(heading);
        }
        const row=document.createElement('div');
        row.className='tool-rule';
        const name=document.createElement('code');
        name.textContent=tool.name;
        const policy=document.createElement('select');
        policy.setAttribute('aria-label',tool.name+' permission');
        policy.add(new Option('Ask every time','ask'));
        if(tool.patterns.length)policy.add(new Option('Auto · listed diagnostics','auto'));
        policy.add(new Option('Block','block'));
        policy.value=tool.blocked?'block':tool.automatic?'auto':'ask';
        const previous=policy.value;
        policy.onchange=()=>{
          const next=policy.value;
          policy.value=previous;
          void refreshRules([tool.name,next]);
        };
        row.append(name,policy);
        if(tool.patterns.length){
          const grants=document.createElement('pre');
          grants.textContent=tool.patterns.join('\n');
          row.append(grants);
        }
        body.append(row);
      }
    }catch(reason){error.textContent=String(reason);}
    finally{
      if(change||decision||limits){
        for(const g of groups.values())if(g.anchor===session)g.agent?.dispatchEvent(new Event('refresh-agent'));
      }
      sessions.disabled=false;
      body.inert=false;
      if(d.open&&parent.isConnected&&decision)d.scrollTop=0;
    }
  }
  sessions.onchange=()=>void refreshRules();
  void refreshRules();
}

async function aiSettings(preferred?:string){
  const active=preferred??groups.get(selected??'')?.anchor;

  const d=modal('AI settings');

  if(overview.storage!=='unlocked'){
    const p=document.createElement('p');p.textContent='Unlock the vault to configure the provider.';
    d.append(p,button('Unlock vault',()=>{d.close();el('vault').click();}),button('Close',()=>d.close()));
    return;
  }
  const title=d.firstChild;
  const saved=await invoke<Provider|null>('ai_settings').catch(e=>{if(title===d.firstChild)d.close();throw e;});
  if(!d.open||title!==d.firstChild)return;
  const tabs=document.createElement('div');
  const provider=document.createElement('section');
  const permissions=document.createElement('section');
  const config=button('Provider',()=>show(false));
  const tools=button('Tool permissions',()=>show(true));
  tabs.append(config,tools);
  d.append(tabs);
  function show(review:boolean){
    provider.hidden=review;
    permissions.hidden=!review;
    config.classList.toggle('active',!review);
    tools.classList.toggle('active',review);
    if(review){
      permissions.replaceChildren();
      permissionTab(d,permissions,active);
    }
  }
  const endpoint=field('OpenAI-compatible base URL','text',saved?.endpoint??'http://127.0.0.1:11434/v1');
  const model=field('Model','text',saved?.model??'');
  const token=field(saved?'API token · leave blank to keep':'API token (optional)','password');
  const clear=saved?field('Clear saved token','checkbox'):null;
  const cloud=field('Allow remote HTTPS provider','checkbox');cloud.checked=saved?.cloud??false;
  modalButtons(d,'Save settings',async()=>{
    try{
      await invoke('ai_config',{endpoint:endpoint.value.trim(),model:model.value.trim(),cloud:cloud.checked,
        token:clear?.checked?'':token.value||(saved?null:'')});
    }finally{token.value='';}
    clearAgents();
    if(selected==='chat')openChat();else selectView(selected);
    status('AI settings saved.');
  });
  while(tabs.nextSibling)provider.append(tabs.nextSibling);
  d.append(provider,permissions);
  show(!!preferred);
}

type Rule={port:number;target:[string,number]|null;error?:string};
function forwardSettings(){
  const d=modal('Port forwarding');
  const session=document.createElement('select');
  for(const g of groups.values())if(g.anchor){
    session.add(new Option(g.profile.name+' · '+g.profile.host+' · '+g.anchor,g.anchor,false,g.key===selected));
  }
  const note=document.createElement('p');
  note.textContent=session.length?'Only this computer (127.0.0.1). Closing the session or locking the vault stops forwarding.':'Open a session first to start forwarding.';
  d.append(note);
  if(!session.length){d.append(button('Close',()=>d.close()));return;}
  const list=document.createElement('div');
  const type=document.createElement('select');
  type.add(new Option('Local · TCP','local'));type.add(new Option('Dynamic · SOCKS5','dynamic'));
  d.append(session,list,type);
  const local=field('Local port','number');
  const host=field('Destination host','text','127.0.0.1');
  const remote=field('Destination port','number');
  type.onchange=()=>{host.parentElement!.hidden=remote.parentElement!.hidden=type.value==='dynamic';};
  const error=document.createElement('p');error.setAttribute('role','alert');
  const update=async(action:string,port:number|null=null)=>{
    error.textContent='';
    const id=session.value;
    try{
      const target=action==='start'&&type.value==='local'?[host.value.trim(),Number(remote.value)]:null;
      const rules=await invoke<Rule[]>('port_rules',{session:id,action,port,target});
      if(session.value!==id)return;
      list.replaceChildren();
      for(const rule of rules){
        const row=document.createElement('p');
        row.textContent='127.0.0.1:'+rule.port+' → '+(rule.target?.join(':')??'SOCKS5')+' ';
        row.append(button('Stop',()=>update('stop',rule.port)));
        if(rule.error)row.append(' Last error: '+rule.error);
        list.append(row);
      }
    }catch(e){error.textContent=String(e);}
  };
  session.onchange=()=>{list.replaceChildren();void update('list');};
  d.append(error,button('Start',()=>update('start',Number(local.value))),button('Refresh',()=>update('list')),button('Close',()=>d.close()));
  void update('list');
}
el('sessions').onclick=()=>selectView(lastSession);
el('chat').onclick=openChat;
el('add').onclick=newSession;
el('provider').onclick=()=>void aiSettings().catch(report);
el('forward').onclick=forwardSettings;
el('vault').onclick=()=>{if(overview.storage==='unlocked'){void pendingLayout.then(()=>invoke('vault_lock')).then(()=>{clearAgents();if(selected==='chat')showProfile(currentProfile);else {const g=selected?groups.get(selected):null;if(g?.view==='agent')g.view=g.channels.shell?'shell':'sftp';selectView(selected);}return refresh();}).catch(report);return;}const d=modal('Secure storage');const password=field(overview.setup?'Create master password (minimum 8 bytes)':'Master password','password');const confirmation=overview.setup?field('Confirm master password','password'):null;modalButtons(d,'Unlock',async()=>{try{await invoke('vault_unlock',{password:password.value,confirmation:confirmation?.value??''});}finally{password.value='';if(confirmation)confirmation.value='';}await refresh();clearAgents();status('Vault unlocked.');if(selected==='chat')openChat();else selectView(selected);});};
el('history').onclick=()=>{
  const d=modal('Connection history');
  const list=document.createElement('div');
  list.textContent='Loading…';
  d.append(list,button('Close',()=>d.close()));
  void invoke<Overview>('overview').then(({history})=>{
    list.textContent=history.length?'':'No connections yet.';
    for(const item of history.reverse()){
      const p=document.createElement('p');
      p.textContent=item.profile_name+' · '+new Date(Number(item.launched_at)*1000).toLocaleString();
      list.append(p);
    }
  }).catch(error=>{list.textContent=String(error);});
};
showProfile(null);void refresh().catch(report);

installSync({
  button:el('sync'), notify:status,
  ready:()=>layoutReady&&overview.storage==='unlocked',
  call:(action,data)=>invoke('sync_request',{action,data}),
  async local(){
    const state=await invoke<Overview>('overview');
    if(state.storage!=='unlocked')throw Error('Unlock your vault to sync.');
    return state.profiles.map(p=>({
      id:p.id,name:p.name,host:p.host,port:p.port,user:p.username,
      favorite:pinned(p.id),folder:layout.locations.get(p.id)??''
    }));
  },
  async apply(rows){
    await pendingLayout;
    const next=readLayout(writeLayout(layout));
    for(const p of rows){
      if(p.folder)next.locations.set(p.id,addFolder(next,p.folder));
      else next.locations.delete(p.id);
    }
    const text=writeLayout(next);
    if(new TextEncoder().encode(text).length>262144)throw Error('Folder layout too large.');
    await invoke('sync_request',{action:'apply',data:rows});
    await invoke('session_layout',{layout:text});
    layout=next;
    for(const p of rows){
      if(p.favorite)localStorage.setItem(favoriteKey(p.id),'1');
      else localStorage.removeItem(favoriteKey(p.id));
    }
    await refresh();
  }
});
