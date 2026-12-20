import { parentDirectory } from './sftpPath';
import { Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import '@xterm/xterm/css/xterm.css';
import './style.css';

type Profile = { id: string; name: string; host: string; port: number; username: string; authentication: string; jump?: string; last?: string };
type Overview = { profiles: Profile[]; storage: string; notice: string; setup?: boolean; history: {profile_name:string; launched_at:string}[] };
type Connect = {session?:string; profile?:string; mode?:string; trust?:{host:string;port:number;fingerprint:string};denied?:boolean;warning?:string};
type AgentResult = {messages:{role:string;text:string}[];pending?:{id:string;command:string;target_label:string};audit:{target:string;operation_hash:string;outcome:string}[];last_result?:{status:number;stdout:string;stderr:string;truncated:boolean}};
type ShellEvent = {kind:string;bytes?:number[];text?:string;status?:number;error?:string};
type FileEvent = {kind:string;path?:string;entries?:{name:string;dir:boolean;size:number}[];message?:string};
type Tab = {id:string;profile:string;mode:string;panel:HTMLElement;terminal?:Terminal;fit?:FitAddon;path:string;closed:boolean;polling:boolean;cleanup?:()=>void;agent?:HTMLElement};
declare global { interface Window { __TAURI__?: {core:{invoke:<T>(command:string,args?:Record<string,unknown>)=>Promise<T>}} } }
const invoke = <T>(command:string,args:Record<string,unknown>={}) => {
  if (!window.__TAURI__) return Promise.reject(new Error('Run Eiksy in its desktop application.'));
  return window.__TAURI__.core.invoke<T>(command,args);
};
const app = document.querySelector<HTMLDivElement>('#app')!;
app.innerHTML = '<aside><div class="brand">Eiksy<span>SSH & AI</span></div><nav><button id="sessions">Sessions</button><button id="chat">AI</button></nav><div class="sidebar-head"><span>SSH profiles</span><button id="add" title="Add profile">+</button></div><div id="profiles"></div><div class="side-bottom"><button id="vault">Unlock</button><button id="provider">AI provider</button><button id="history">History</button></div></aside><main><header><div id="tabs"></div><div id="actions"></div></header><div id="views"></div><div id="status" role="status"></div></main><dialog id="modal"></dialog>';
const el = <T extends HTMLElement=HTMLElement>(id:string) => document.getElementById(id) as T;
const button = (text:string,action:()=>void|Promise<void>) => {
  const b=document.createElement('button');b.textContent=text;b.onclick=()=>{void Promise.resolve().then(action).catch(report);};return b;
};
const status=(text:string)=>{el('status').textContent=text;};
const report=(error:unknown)=>status(String(error));
let overview: Overview={profiles:[],storage:'locked',notice:'',history:[]};
const tabs=new Map<string,Tab>();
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
  const dialog=el<HTMLDialogElement>('modal');dialog.replaceChildren();
  const h=document.createElement('h2');h.textContent=title;dialog.append(h);
  if(!dialog.open)dialog.showModal();return dialog;
}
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
}
function renderProfiles() {
  const list=el('profiles');list.replaceChildren();
  for(const p of overview.profiles) {
    const b=button(p.name,()=>{currentProfile=p;showProfile(p);});
    const small=document.createElement('small');small.textContent=p.username+'@'+p.host+':'+p.port;b.append(small);b.className='profile';list.append(b);
  }
}
function selectView(id:string|null) {
  selected=id;
  for(const [key,tab] of tabs)tab.panel.hidden=key!==id;
  if(chatPanel)chatPanel.hidden=id!=='chat';
  const welcome=el('welcome');if(welcome)welcome.hidden=id!==null;
  renderTabs();
  if(id&&tabs.has(id))requestAnimationFrame(()=>tabs.get(id)?.fit?.fit());
}
function renderTabs() {
  const root=el('tabs');root.replaceChildren();
  for(const [id,tab] of tabs) {
    const wrap=document.createElement('div');wrap.className='tab';
    const open=button(tab.profile+(tab.mode==='sftp'?' · Files':''),()=>selectView(id));if(selected===id)open.className='active';
    wrap.append(open,button('×',async()=>{tab.closed=true;tab.cleanup?.();tab.terminal?.dispose();tab.panel.remove();tabs.delete(id);if(selected===id)selectView(tabs.keys().next().value??null);else renderTabs();await invoke('session_close',{id});}));root.append(wrap);
  }
  if(chatPanel)root.append(button('AI chat',()=>selectView('chat')));
  const actions=el('actions');actions.replaceChildren();
  if(selected&&tabs.has(selected)) {
    const tab=tabs.get(selected)!;
    actions.append(button('Agent',()=>{if(tab.agent){tab.agent.hidden=!tab.agent.hidden;}else{tab.agent=makeAgentPanel(tab.id);tab.panel.append(tab.agent);}}));
  } else if(currentProfile&&selected===null) {
    actions.append(button('Edit',()=>editProfile(currentProfile!)),button('Authentication',()=>authProfile(currentProfile!)),button('Delete',async()=>{if(!confirm('Delete this profile?'))return;await invoke('profile_remove',{id:currentProfile!.id});currentProfile=null;await refresh();showProfile(null);}));
  }
}
function showProfile(profile:Profile|null) {
  let panel=el('welcome');
  if(!panel){panel=document.createElement('section');panel.id='welcome';panel.className='welcome';el('views').append(panel);}
  panel.replaceChildren();const heading=document.createElement('h1');heading.textContent=profile?.name??'Connect to a host';panel.append(heading);
  if(profile){const detail=document.createElement('p');detail.textContent=profile.username+'@'+profile.host+':'+profile.port+' · '+profile.authentication;panel.append(detail,button('Open terminal',()=>connect(profile,'shell')),button('Browse files',()=>connect(profile,'sftp')));}
  else{const p=document.createElement('p');p.textContent='Select a saved SSH profile or create a new one.';panel.append(p,button('Add profile',()=>editProfile(null)));}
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
  const method=document.createElement('select');for(const [v,t] of [['agent','SSH agent'],['password','Password'],['private_key','Private key'],['gssapi','Kerberos']]){const opt=document.createElement('option');opt.value=v;opt.textContent=t;method.append(opt);}method.value=p.authentication;d.append(method);
  const secret=field('Password','password');const key=document.createElement('input');key.type='file';d.append(key);const pass=field('Private key passphrase','password');
  const update=()=>{secret.parentElement!.hidden=method.value!=='password';key.hidden=method.value!=='private_key';pass.parentElement!.hidden=method.value!=='private_key';};method.onchange=update;update();
  modalButtons(d,'Save',async()=>{let value=method.value==='password'?secret.value:''; if(method.value==='private_key'){const f=key.files?.[0];if(!f||f.size>1024*1024)throw new Error('Choose a private key up to 1 MiB');value=await f.text();}try{await invoke('profile_auth',{id:p.id,method:method.value,secret:value,passphrase:method.value==='private_key'?pass.value:''});}finally{secret.value='';pass.value='';value='';}await refresh();currentProfile=overview.profiles.find(x=>x.id===p.id)??null;showProfile(currentProfile);});
}
async function connect(p:Profile,mode:string) {
  let reply=await invoke<Connect>('session_connect',{id:p.id,mode});
  for(let i=0;reply.trust&&i<16;i++) {
    const key=reply.trust;
    const allow=confirm('Unknown host key for '+key.host+':'+key.port+'\n'+key.fingerprint+'\nVerify the fingerprint independently. Trust this key?');
    reply=await invoke<Connect>('approve_host',{fingerprint:key.fingerprint,allow});
    if(!allow)return;
  }
  if(!reply.session){status('Connection not established');return;}
  const panel=document.createElement('section');panel.className='session-view';el('views').append(panel);
  const tab:Tab={id:reply.session,profile:reply.profile??p.name,mode,panel,path:'.',closed:false,polling:false};
  tabs.set(tab.id,tab);if(mode==='shell')openShell(tab);else openFiles(tab);selectView(tab.id);if(reply.warning)status(reply.warning);
}
function openShell(tab:Tab) {
  const holder=document.createElement('div');holder.className='terminal';tab.panel.append(holder);
  const terminal=new Terminal({cursorBlink:true,scrollback:3000,theme:{background:'#11171f',foreground:'#d1dae5'},fontSize:14});
  const fit=new FitAddon();terminal.loadAddon(fit);terminal.open(holder);tab.terminal=terminal;tab.fit=fit;
  terminal.onData(data=>{if(!tab.closed)void invoke('shell_input',{id:tab.id,data}).catch(report);});
  terminal.onResize(({cols,rows})=>{if(!tab.closed)void invoke('shell_resize',{id:tab.id,columns:cols,rows}).catch(report);});
  const observer=new ResizeObserver(()=>{if(!tab.panel.hidden&&!tab.closed)try{fit.fit();}catch{/* layout not ready */}});observer.observe(holder);
  const timer=window.setInterval(async()=>{if(tab.closed||tab.polling)return;tab.polling=true;try{
    for(const event of await invoke<ShellEvent[]>('shell_poll',{id:tab.id})) {
      if(event.kind==='output'&&event.bytes)terminal.write(new Uint8Array(event.bytes));
      if(event.kind==='notice')terminal.writeln('\r\n['+event.text+']');
      if(event.kind==='closed'){terminal.writeln('\r\n[Connection closed '+(event.error??event.status??'')+']');tab.closed=true;window.clearInterval(timer);}
    }
  }catch(error){report(error);}finally{tab.polling=false;}},100);
  tab.cleanup=()=>{observer.disconnect();window.clearInterval(timer);};
}
function openFiles(tab:Tab) {
  const bar=document.createElement('div');bar.className='filebar';const path=document.createElement('input');path.value=tab.path;
  const list=document.createElement('div');list.className='filelist';
  const load=async(p:string)=>{await invoke('sftp_list',{id:tab.id,path:p});};
  bar.append(path,button('Open',()=>load(path.value)),button('Up',()=>load(parentDirectory(tab.path))));
  const upload=document.createElement('input');upload.type='file';
  upload.onchange=()=>{const f=upload.files?.[0];upload.value='';if(!f)return;if(f.size>16*1024*1024){status('File limit is 16 MiB');return;}const destination=join(tab.path,f.name);if(!confirm('Upload to '+destination+'? Existing file may be overwritten.'))return;void f.arrayBuffer().then(bytes=>invoke('sftp_upload',{id:tab.id,path:destination,bytes:Array.from(new Uint8Array(bytes))})).catch(report);};
  bar.append(upload);tab.panel.append(bar,list);void load('.').catch(report);
  const timer=window.setInterval(async()=>{if(tab.closed||tab.polling)return;tab.polling=true;try{
    const ev=await invoke<FileEvent|null>('sftp_poll',{id:tab.id});if(!ev)return;
    if(ev.kind==='directory'){tab.path=ev.path??'.';path.value=tab.path;list.replaceChildren();for(const entry of ev.entries??[]) {
      const name=entry.name;if(name==='.'||name==='..')continue;
      const remote=join(tab.path,name);
      const b=button((entry.dir?'📁 ':'')+name,async()=>{
        if(entry.dir)return load(remote);
        if(!confirm('Download '+remote+' to Downloads? Existing files will be kept.'))return;
        await invoke('sftp_download',{id:tab.id,path:remote});
        status('Downloading '+name+'…');
      });
      b.className='file';
      list.append(b);
    }}else if(ev.kind==='downloaded')status('Saved to '+ev.path);
    else if(ev.kind==='uploaded'){status('File uploaded');await load(tab.path);}
    else if(ev.kind==='failed')status(ev.message??'SFTP failed');
  }catch(error){report(error);}finally{tab.polling=false;}},180);
  tab.cleanup=()=>window.clearInterval(timer);
}
const join=(parent:string,name:string)=>parent.replace(/\/$/,'')+'/'+name;
function makeAgentPanel(session:string|null) {
  const panel=document.createElement('div');panel.className='agent';
  const header=document.createElement('div');header.className='agent-head';header.textContent=session?'Session agent':'AI chat · tools disabled';
  const transcript=document.createElement('div');transcript.className='transcript';
  const request=document.createElement('textarea');request.placeholder='Describe what you need…';
  const approvals=document.createElement('div');approvals.className='approvals';
  const send=button('Send',async()=>{if(!request.value.trim())return;send.disabled=true;try{const result=await invoke<AgentResult>('ai_ask',{session,text:request.value});request.value='';render(result);}finally{send.disabled=false;}});
  const reset=button('New chat',async()=>{await invoke('ai_reset',{session});transcript.replaceChildren();approvals.replaceChildren();});
  function render(result:AgentResult) {
    transcript.replaceChildren();approvals.replaceChildren();
    for(const message of result.messages){const item=document.createElement('div');item.className='message '+message.role;const label=document.createElement('strong');label.textContent=message.role;const text=document.createElement('pre');text.textContent=message.text;item.append(label,text);transcript.append(item);}
    if(result.last_result){const out=document.createElement('pre');out.className='output';out.textContent='SSH command result • exit '+String(result.last_result.status)+(result.last_result.truncated?' • truncated':'')+'\n'+result.last_result.stdout+'\n'+result.last_result.stderr;transcript.append(out);}
    if(result.pending&&session){const pending=result.pending;const desc=document.createElement('pre');desc.textContent=pending.target_label+'\n'+pending.command;approvals.append(desc);for(const [label,decision] of [['Allow once','allow'],['Always for this chat','always'],['Deny','deny']])approvals.append(button(label,async()=>{approvals.replaceChildren();const answer=await invoke<AgentResult>('ai_decide',{session,id:pending.id,decision});render(answer);}));}
    transcript.scrollTop=transcript.scrollHeight;
  }
  panel.append(header,reset,transcript,approvals,request,send);void invoke<AgentResult>('ai_snapshot',{session}).then(render).catch(report);return panel;
}
el('sessions').onclick=()=>showProfile(currentProfile);
el('chat').onclick=()=>{if(!chatPanel){chatPanel=makeAgentPanel(null);chatPanel.classList.add('full-chat');el('views').append(chatPanel);}selectView('chat');};
el('add').onclick=()=>editProfile(null);
el('provider').onclick=()=>{const d=modal('AI provider');const endpoint=field('OpenAI-compatible base URL','text','http://127.0.0.1:11434/v1'),model=field('Model'),token=field('API token (optional)','password'),cloud=field('Allow HTTPS remote provider','checkbox');modalButtons(d,'Save provider',async()=>{try{await invoke('ai_config',{endpoint:endpoint.value,model:model.value,cloud:cloud.checked,token:token.value});}finally{token.value='';}status('AI provider saved.');});};
el('vault').onclick=()=>{if(overview.storage==='unlocked'){void invoke('vault_lock').then(()=>{chatPanel?.remove();chatPanel=null;for(const tab of tabs.values()){tab.agent?.remove();tab.agent=undefined;}if(selected==='chat')showProfile(currentProfile);else renderTabs();return refresh();}).catch(report);return;}const d=modal('Secure storage');const password=field(overview.setup?'Create master password (minimum 8 bytes)':'Master password','password');const confirmation=overview.setup?field('Confirm master password','password'):null;modalButtons(d,'Unlock',async()=>{try{await invoke('vault_unlock',{password:password.value,confirmation:confirmation?.value??''});}finally{password.value='';if(confirmation)confirmation.value='';}await refresh();});};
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
