import {parseSyslog,elasticEntry,type LogEntry} from './logEntries';
import './logs.css';

type Invoke=<T>(command:string,args:Record<string,unknown>)=>Promise<T>;
export function openLogs(invoke:Invoke,sessions:[string,string][]){
  const d=document.createElement('dialog');
  d.className='logs';
  d.setAttribute('aria-labelledby','logs-heading');
  d.innerHTML=`
    <div class="log-title"><h2 id="logs-heading">Logs <small>Experimental</small></h2><button type="button">Close</button></div>
    <form>
      <label>Source<select name="source"><option value="ssh">Syslog · SSH</option><option value="elk">ELK · Elasticsearch</option><option value="file">Local file</option></select></label>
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
    <div class="log-list"></div>`;
  const form=d.querySelector('form')!;
  const field=(name:string)=>form.elements.namedItem(name) as HTMLInputElement|HTMLSelectElement;
  const session=field('session') as HTMLSelectElement;
  for(const [id,label] of sessions)session.add(new Option(label,id));
  if(!sessions.length)session.add(new Option('Open an SSH session first',''));
  const load=form.querySelector('button')!;
  const list=d.querySelector<HTMLElement>('.log-list')!;
  const status=d.querySelector<HTMLElement>('[role=status]')!;
  const hint=d.querySelector<HTMLElement>('.log-hint')!;
  const search=d.querySelector<HTMLInputElement>('[type=search]')!;
  const level=d.querySelector<HTMLSelectElement>('.log-filters select')!;
  let events:LogEntry[]=[];
  let revision=0;
  function render(){
    const needle=search.value.trim().toLowerCase();
    const rows=events.filter(e=>(!level.value||level.value===e.level)&&
      [e.time,e.origin,e.message,e.level].some(s=>s.toLowerCase().includes(needle)));
    status.textContent=rows.length+' of '+events.length+' events · newest first';
    list.replaceChildren();
    if(!rows.length){list.textContent=events.length?'No matching events.':'No events returned.';return;}
    list.innerHTML='<div class="log-head"><span>Time</span><span>Level</span><span>Host / service</span><span>Message</span></div>';
    list.scrollTop=0;
    for(const e of rows){
      const row=document.createElement('div');
      row.dataset.level=e.level;
      for(const value of [e.time,e.level,e.origin,e.message]){
        const span=document.createElement('span');
        span.textContent=value||'—';
        row.append(span);
      }
      list.append(row);
    }
  }
  search.oninput=level.onchange=render;
  function reset(){
    revision++;
    const source=field('source').value;
    for(const group of Array.from(form.querySelectorAll('fieldset')))group.disabled=group.hidden=group.dataset.source!==source;
    hint.textContent=source==='ssh'?'Uses a separate SSH connection to the saved profile. Last 32 KB or 150 journal entries. No sudo.':
      source==='elk'?'Up to 200 events by @timestamp. Use a read-only key. Credentials are cleared on close.':
      'Last 500 lines from the final 1 MiB. Files stay on this device.';
    events=[];status.textContent='';search.value='';level.options.length=1;
    load.disabled=source==='ssh'&&!session.value;
    list.textContent=load.disabled?'Connect to a host or select another source.':'Load a snapshot to inspect events.';
  }
  form.oninput=event=>{if(event.target===field('base')||field('source').value!=='elk')field('token').value='';reset();};
  form.onsubmit=async event=>{
    event.preventDefault();
    const id=++revision;
    const value=(name:string)=>field(name).value.trim();
    load.disabled=true;
    list.textContent='Loading…';
    status.textContent='';
    try{
      let rows:LogEntry[];
      if(value('source')==='elk'){
        const data=await invoke<unknown[]>('search_elastic',{base:value('base'),index:value('index'),
          token:value('token'),minutes:Number(value('minutes')),query:value('query')});
        rows=data.map(elasticEntry);
      }else if(value('source')==='ssh'){
        rows=parseSyslog(await invoke<string>('read_syslog',{session:session.value,source:value('path')}));
      }else{
        const file=(field('local') as HTMLInputElement).files![0];
        rows=parseSyslog(await file.slice(-1048576).text());
      }
      if(id!==revision)return;
      events=rows;
      const current=level.value;
      level.options.length=1;
      for(const label of new Set(events.map(e=>e.level)))level.add(new Option(label,label));
      level.value=current;
      if(level.selectedIndex<0)level.selectedIndex=0;
      render();
    }catch(error){
      if(id===revision){events=[];list.textContent=String(error);}
    }finally{if(id===revision)load.disabled=false;}
  };
  d.querySelector('button')!.onclick=()=>d.close();
  d.onclose=()=>{revision++;field('token').value='';events=[];d.remove();};
  reset();
  document.body.append(d);
  d.showModal();
}
