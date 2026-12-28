import {parseSyslog,elasticEntry,type LogEntry} from './logEntries';
import './logs.css';

import {reviewLogs,type Invoke} from './logReview';
export type Source={kind:'ssh',profile:string,path:string}|{kind:'elk',base:string,index:string,minutes:number};
export type Item={name:string,source:Source,hasKey:boolean};
export type LogSession=[string,string,string];
export function openLogs(invoke:Invoke,kind:Source['kind']|'file',initial:Item|undefined,
  sessions:()=>LogSession[],changed:(item?:Item)=>void){
  const d=document.createElement('section');
  let disposed=false;
  d.className='logs';
  d.setAttribute('aria-label','Logs');
  d.innerHTML=`
    <div class="log-filters log-saved">
      <small>Experimental</small>
      <input placeholder="Source name" aria-label="Source name">
      <button disabled>Save source</button><button disabled>Delete</button>
      <small></small>
    </div>
    <form>
      <fieldset data-source="ssh">
        <label>Session<select name="session"></select></label>
        <label>Read from<select name="path"><option value="syslog">/var/log/syslog</option><option value="messages">/var/log/messages</option><option value="journal">systemd journal</option></select></label>
      </fieldset>
      <fieldset data-source="elk">
        <label>Endpoint<input name="base" type="url" placeholder="https://es.example.org:9200" required></label>
        <label>Index<input name="index" value="logs-*" required></label>
        <label>API key (optional)<input name="token" type="password" autocomplete="off"></label>
        <label>Period<select name="minutes"><option value="15">15 minutes</option><option value="60">1 hour</option><option value="1440">24 hours</option><option value="10080">7 days</option></select></label>
        <label>Message phrase<input name="query" placeholder="Optional"></label>
      </fieldset>
      <fieldset data-source="file"><label>Syslog or text file<input name="local" type="file" required></label></fieldset>
      <button type="submit">Load logs</button>
    </form>
    <small class="log-hint"></small>
    <div class="log-filters">
      <input type="search" aria-label="Filter loaded events" placeholder="Filter loaded events">
      <select aria-label="Severity"><option value="">All levels</option></select>
      <small role="status"></small>
    </div>
    <div class="log-filters log-actions"><button>Live Tail · 15s</button><button disabled>Analyze with Eiksy</button><button disabled>Clear selection</button><small></small></div>
    <div class="log-list"></div>`;
  const form=d.querySelector('form')!;
  const field=(name:string)=>form.elements.namedItem(name) as HTMLInputElement|HTMLSelectElement;
  const session=field('session') as HTMLSelectElement;
  let activeSessions:LogSession[]=[];
  function updateSessions(){
    const next=sessions();
    if(session.options.length&&JSON.stringify(next)===JSON.stringify(activeSessions))return;
    const old=session.value;
    activeSessions=next;
    session.replaceChildren();
    for(const [id,label] of next)session.add(new Option(label,id));
    if(!next.length)session.add(new Option('Open an SSH session first',''));
    if(old||saved?.source.kind==='ssh'){
      const target=next.find(t=>t[0]===old)??next.find(t=>saved?.source.kind==='ssh'&&t[2]===saved.source.profile);
      session.value=target?.[0]??'';
      if(old!==session.value)reset();
    }
    controls();
  }
  const load=form.querySelector('button')!;
  const list=d.querySelector<HTMLElement>('.log-list')!;
  const status=d.querySelector<HTMLElement>('[role=status]')!;
  const hint=d.querySelector<HTMLElement>('.log-hint')!;
  const search=d.querySelector<HTMLInputElement>('[type=search]')!;
  const level=d.querySelector<HTMLSelectElement>('[aria-label=Severity]')!;
  let events:LogEntry[]=[];
  let saved=initial;
  const name=d.querySelector<HTMLInputElement>('.log-saved input')!;
  const [save,remove,tail,analyze,clear]=Array.from(d.querySelectorAll<HTMLButtonElement>('.log-saved button,.log-actions button'));
  const notice=d.querySelector<HTMLElement>('.log-saved small:last-child')!;
  const update=d.querySelector<HTMLElement>('.log-actions small')!;
  const token=field('token') as HTMLInputElement;
  const selected=new Set<LogEntry>();
  const value=(key:string)=>field(key).value.trim();

  let revision=0, timer=0;
  let live=false, busy=false, vault=true;
  function controls(){
    const local=kind==='file';
    const unavailable=kind==='ssh'&&!session.value;
    load.disabled=busy||unavailable||!!selected.size;
    tail.hidden=local;
    tail.disabled=unavailable||!!selected.size||(busy&&!live);
    tail.textContent=live?'Pause Live Tail':'Live Tail · 15s';
    analyze.disabled=clear.disabled=!selected.size;
    analyze.textContent=selected.size?'Review '+selected.size+' with Eiksy':'Analyze with Eiksy';
    save.disabled=!vault||local||unavailable||!!saved||!name.value.trim();
    save.textContent=token.value?'Save with API key':'Save source';
    remove.disabled=!vault||!saved;
    name.hidden=save.hidden=local||!!saved;
    remove.hidden=!saved;
  }
  function pause(){
    window.clearTimeout(timer);
    live=false;
    controls();
  }
  function reset(){
    revision++;
    busy=false;
    selected.clear();
    pause();
    update.textContent='';
    const source=kind;
    for(const group of Array.from(form.querySelectorAll('fieldset')))group.disabled=group.hidden=group.dataset.source!==source;
    hint.textContent=source==='ssh'?'Separate SSH connection per read. Last 32 KB or 150 journal entries. No sudo.':
      source==='elk'?'Up to 200 events by @timestamp. Use a read-only key. Saved keys are encrypted.':
      'Last 500 lines from the final 1 MiB. Select events to share with AI.';
    events=[];status.textContent='';search.value='';level.options.length=1;
    list.textContent=load.disabled?'Open the linked SSH session to read logs.':'Load a snapshot to inspect events.';
  }
  name.oninput=controls;
  async function persist(item?:Item){
    vault=false;
    form.inert=true;
    controls();
    notice.textContent='';
    const key=item?value('token'):'';
    try{
      await invoke('change_log_source',{name:item?.name??saved?.name,source:item?.source??null,token:key});
      if(disposed)return;
      saved=item;
      token.value='';
      token.placeholder=item?.hasKey?'Saved API key':'';
      remove.textContent='Delete';
      changed(item);
    }catch(error){notice.textContent=String(error);}
    finally{form.inert=false;vault=true;controls();}
  }
  save.onclick=()=>{
    if(!form.reportValidity())return;
    const source:Source=kind==='ssh'
      ?{kind:'ssh',profile:activeSessions[session.selectedIndex][2],path:value('path')}
      :{kind:'elk',base:value('base'),index:value('index'),minutes:Number(value('minutes'))};
    void persist({name:name.value.trim(),source,hasKey:!!value('token')});
  };
  remove.onclick=()=>{
    if(remove.textContent==='Delete'){remove.textContent='Confirm delete';return;}
    void persist();
  };
  form.oninput=event=>{
    const key=(event.target as HTMLInputElement).name;
    if(['base','index'].includes(key))token.value='';
    if(!['query','minutes','local'].includes(key)&&saved){
      saved=undefined;
      name.value=token.placeholder='';
      remove.textContent='Delete';
      changed();
    }
    reset();
  };
  function render(){
    const needle=search.value.trim().toLowerCase();
    const rows=events.filter(e=>(!level.value||level.value===e.level)&&
      [e.time,e.origin,e.message,e.level].some(s=>s.toLowerCase().includes(needle)));
    status.textContent=rows.length+' of '+events.length+' events · newest first';
    list.replaceChildren();
    if(!rows.length){list.textContent=events.length?'No matching events.':'No events returned.';return;}
    list.innerHTML='<div class="log-head"><span></span><span>Time</span><span>Level</span><span>Host / service</span><span>Message</span></div>';
    for(const e of rows){
      const row=document.createElement('div');
      row.dataset.level=e.level;
      const box=document.createElement('input');
      box.type='checkbox';
      box.checked=selected.has(e);
      box.setAttribute('aria-label','Select event '+e.time+' '+e.origin);
      box.onchange=()=>{
        if(box.checked)selected.add(e);else selected.delete(e);
        if(busy){revision++;busy=false;}
        if(live)update.textContent='Live Tail paused';
        pause();
      };
      row.append(box);
      for(const text of [e.time,e.level,e.origin,e.message]){
        const span=document.createElement('span');
        span.textContent=text||'—';
        row.append(span);
      }
      list.append(row);
    }
  }
  search.oninput=level.onchange=()=>{render();list.scrollTop=0;};
  clear.onclick=()=>{selected.clear();render();controls();};
  analyze.onclick=()=>void reviewLogs(invoke,events.filter(e=>selected.has(e)));
  async function refresh(){
    if(busy||selected.size||disposed||d.hidden)return;
    const id=++revision;
    busy=true;
    controls();
    update.textContent='Loading…';
    try{
      let rows:LogEntry[];
      if(kind==='elk'){
        const data=await invoke<unknown[]>('search_elastic',{base:value('base'),index:value('index'),
          saved:saved?.name??null,token:value('token'),minutes:Number(value('minutes')),query:value('query')});
        rows=data.map(elasticEntry);
      }else if(kind==='ssh'){
        rows=parseSyslog(await invoke<string>('read_syslog',{session:session.value,source:value('path')}));
      }else{
        const file=(field('local') as HTMLInputElement).files![0];
        rows=parseSyslog(await file.slice(-1048576).text());
      }
      if(id!==revision)return;
      events=rows;
      const current=level.value, top=list.scrollTop;
      level.options.length=1;
      for(const label of new Set([...events.map(e=>e.level),...(current?[current]:[])]))level.add(new Option(label,label));
      level.value=current;
      render();
      list.scrollTop=top;
      update.textContent='Updated '+new Date().toLocaleTimeString();
      if(live)timer=window.setTimeout(refresh,15000);
    }catch(error){
      if(id===revision){pause();update.textContent=String(error);}
    }finally{if(id===revision){busy=false;controls();}}
  }
  form.onsubmit=event=>{event.preventDefault();window.clearTimeout(timer);void refresh();};
  tail.onclick=()=>{
    if(live){pause();return;}
    if(form.reportValidity()){live=true;void refresh();}
  };
  if(initial?.source.kind==='elk'){
    const {base,index,minutes}=initial.source;
    field('base').value=base;
    field('index').value=index;
    field('minutes').value=String(minutes);
    token.placeholder=initial.hasKey?'Saved API key':'';
  }else if(initial?.source.kind==='ssh')field('path').value=initial.source.path;
  if(kind==='ssh')updateSessions();
  reset();
  return {
    panel:d,
    show(visible:boolean){
      d.hidden=!visible;
      if(!visible){if(live)update.textContent='Live Tail paused';pause();}
      else if(kind==='ssh')updateSessions();
    },
    dispose(){
      disposed=true;revision++;pause();token.value='';events=[];selected.clear();d.remove();
    }
  };
}
