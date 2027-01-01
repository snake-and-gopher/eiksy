// Shared by desktop and the Android WebView. Only allowlisted SSH metadata enters an archive.
const syncBytes=s=>new TextEncoder().encode(s).length;
const sameSync=(a,b)=>JSON.stringify(a)===JSON.stringify(b);

export function syncRows(rows){
  if(!Array.isArray(rows)||rows.length>2000)throw Error('Expected up to 2,000 SSH profiles.');
  const ids=new Set();
  const clean=rows.map(({id,name,host,user,port,folder='',favorite=false})=>{
    if([id,name,host,user].some(v=>typeof v!=='string'||!v.trim()||syncBytes(v)>256||/[\p{Cc}\p{Cf}]/u.test(v))||
        /^(db|log):/.test(id)||/\s|\//.test(host)||syncBytes(host)>253||/\s/.test(user)||
        !Number.isInteger(port)||port<1||port>65535||typeof favorite!=='boolean'||
        typeof folder!=='string'||folder.length>256||/[\p{Cc}\p{Cf}]/u.test(folder)||
        (folder&&folder.split('/').some(p=>!p||p!==p.trim()))||ids.has(id))
      throw Error('Invalid or duplicate SSH profile. No changes applied.');
    ids.add(id);
    return {id,name,host,user,port,folder,favorite};
  }).sort((a,b)=>a.id<b.id?-1:a.id===b.id?0:1);
  if(syncBytes(JSON.stringify(clean))>700000)throw Error('Directory exceeds 700 KB.');
  return clean;
}
function syncDecode(text){
  const doc=JSON.parse(text);
  if(doc?.version!==1||!Array.isArray(doc.profiles))throw Error('Unsupported archive.');
  return syncRows(doc.profiles);
}
const syncEncode=rows=>JSON.stringify({version:1,profiles:syncRows(rows)});
const syncDescription=p=>p.name+' · '+p.user+'@'+p.host+':'+p.port+(p.folder?' · '+p.folder:'')+(p.favorite?' ★':'');

export function syncPlan(local,remote,base=[]){
  const map=rows=>new Map(syncRows(rows).map(p=>[p.id,p]));
  const here=map(local),there=map(remote),before=map(base);
  const conflicts=[],changes=[],publish=[];
  for(const [id,row] of there){
    const current=here.get(id),last=before.get(id);
    if(!current){
      // Keep local deletions local, without deleting another device's copy.
      if(!last)changes.push(row);
      continue;
    }
    if(sameSync(current,row))continue;
    if(['host','user','port'].some(k=>current[k]!==row[k]))
      throw Error('Endpoint conflict for '+current.name+'. Create a separate profile for a different host or account.');
    if(sameSync(row,last))publish.push(current);
    else if(sameSync(current,last))changes.push(row);
    else conflicts.push({current,row});
  }
  for(const [id,row] of here)if(!there.has(id))publish.push(row);
  return {changes,publish,conflicts};
}

export async function runSync({call,local,apply,review},settings,base,automatic=false,archive=null){
  const importing=archive!==null;
  const start=syncRows(await local());
  const response=importing?{text:archive}:await call('pull',settings);
  if(!response&&(automatic||base.length))throw Error('Remote file missing. Check the URL before creating a new archive.');
  const remote=response?syncDecode(response.text):[];
  const plan=syncPlan(start,remote,importing?[]:base);
  if(importing)plan.publish=[];
  if(automatic&&plan.conflicts.length)throw Error('Conflicting changes. Open Sync to review.');
  if(!automatic&&(plan.changes.length||plan.publish.length||plan.conflicts.length||!response)){
    const acceptRemote=await review(plan);
    for(const {current,row} of plan.conflicts){
      if(acceptRemote.has(row.id))plan.changes.push(row);
      else if(!importing)plan.publish.push(current);
    }
  }
  const merged=new Map(remote.map(p=>[p.id,p]));
  for(const p of plan.publish)merged.set(p.id,p);
  const rows=syncRows([...merged.values()]);
  const check=async()=>{
    if(!sameSync(start,syncRows(await local())))throw Error('Local profiles changed. Try again.');
  };
  await check();
  if(!importing&&(!response||plan.publish.length)){
    if(response&&!/^"[^"\r\n]+"$/.test(response.etag))throw Error('WebDAV requires a strong ETag for safe updates.');
    await call('push',{...settings,etag:response?.etag??'',text:syncEncode(rows)});
    await check();
  }
  if(plan.changes.length){
    syncRows([...new Map([...start,...plan.changes].map(p=>[p.id,p])).values()]);
    await apply(plan.changes);
  }
  return {rows,received:plan.changes.length,sent:plan.publish.length};
}

export function installSync({button,call,local,apply,ready,notify,mobile=false}){
  const d=document.createElement('dialog');
  d.className='sync-dialog';
  d.setAttribute('aria-label','Synchronization');
  d.innerHTML=`
    <header><h2>Synchronization</h2><button data-close>Close</button></header>
    <p>SSH profiles, favorites and folder paths. Keys, passwords, trust and permissions stay local. Deletions stay local.</p>
    <fieldset>
      <label>Sync passphrase<input type="password" name="pass" autocomplete="new-password" placeholder="12 or more characters"></label>
      <small>Use the same passphrase on each device. It cannot be recovered from the archive.</small>
      <div><button data-export>Export .eiksy</button><button data-import>Import .eiksy</button></div>
      <h3>WebDAV</h3>
      <label>Archive URL<input type="url" name="url" placeholder="https://cloud.example/dav/sessions.eiksy" autocomplete="off"></label>
      <label>Username<input name="user" autocomplete="off" autocapitalize="off"></label>
      <label>App password<input type="password" name="password" autocomplete="off"></label>
      <label>Automatic sync<select name="minutes"><option value="0">Off</option><option value="5">Every 5 minutes</option><option value="15">Every 15 minutes</option><option value="60">Hourly</option></select></label>
      <small>Save stores credentials and the passphrase in encrypted local storage. Automatic sync runs while the app is active.</small>
      <div><button data-test>Test</button><button data-save>Save</button><button data-now>Sync now</button><button data-clear>Forget</button></div>
    </fieldset>
    <section hidden></section><p role="status"></p>`;
  document.body.append(d);
  const get=q=>d.querySelector(q);
  const status=get('[role=status]'),fields=get('fieldset'),reviewPane=get('section');
  const names=['url','user','password','pass','minutes'];
  const input=k=>get('[name='+k+']');
  for(const k of ['url','user'])input(k).oninput=()=>{input('password').value='';};
  const read=()=>Object.fromEntries(names.map(k=>[k,input(k).value]));
  const fill=s=>names.forEach(k=>input(k).value=s?.[k]??(k==='minutes'?'0':''));
  let busy=false,cancel=null,lastRun=0;
  function show(text){status.textContent=text;status.scrollIntoView({block:'nearest'});}
  function review({changes,publish,conflicts}){
    return new Promise((resolve,reject)=>{
      fields.hidden=true;reviewPane.hidden=false;reviewPane.replaceChildren();
      const make=(tag,text)=>{const n=document.createElement(tag);n.textContent=text;reviewPane.append(n);return n;};
      make('h3','Review changes');
      make('p','Receive '+changes.length+' · Send '+publish.length+' · Conflicts '+conflicts.length);
      if(!changes.length&&!publish.length&&!conflicts.length)make('p','Create an empty archive on this server?');
      for(const row of changes)make('p','↓ '+syncDescription(row));
      for(const row of publish)make('p','↑ '+syncDescription(row));
      const choices=conflicts.map(({current,row})=>{
        const select=make('select','');
        select.add(new Option('Local · '+syncDescription(current),'local'));
        select.add(new Option('Incoming · '+syncDescription(row),'remote'));
        return {select,id:row.id};
      });
      cancel=()=>reject(Error('Cancelled. No changes applied.'));
      make('button','Cancel').onclick=cancel;
      make('button','Apply changes').onclick=()=>resolve(new Set(choices.filter(c=>c.select.value==='remote').map(c=>c.id)));
      d.scrollTop=0;
    }).finally(()=>{cancel=null;fields.hidden=false;reviewPane.hidden=true;reviewPane.replaceChildren();});
  }
  function validate(s){
    if([...s.pass].length<12)throw Error('Choose a sync passphrase of at least 12 characters.');
    let url;
    try{url=new URL(s.url);}catch{throw Error('Enter a WebDAV file URL.');}
    if(url.protocol!=='https:'||url.username||url.password||url.search||url.hash||!url.pathname.endsWith('.eiksy')||!s.user||s.user.includes(':')||!s.password)
      throw Error('Use HTTPS, a file ending in .eiksy, a username and an app password.');
  }
  async function execute(action,extra){
    if(busy)return;
    const auto=action==='auto';
    busy=true;fields.disabled=true;
    try{
      if(!ready())throw Error('Unlock your vault to sync.');
      if(!auto)show('Working…');
      const state=await call('load',{})||{};
      if(action==='open'){
        fill(state.settings);
        show(state.last?'Last sync · '+new Date(state.last).toLocaleString():'No completed sync yet.');
        d.scrollTop=0;return;
      }
      if(action==='clear'){
        await call('save',{});fill();show('Local sync settings cleared.');return;
      }
      const s=auto?state.settings:read();
      if(action==='export'){
        const text=syncEncode(await local());
        const location=await call('export',{pass:s.pass,text});
        show('Saved · '+location);return;
      }
      if(auto){
        if(!state.last||!Number(s?.minutes)||Date.now()-Math.max(lastRun,state.last||0)<Number(s.minutes)*60000)return;
        lastRun=Date.now();
      }
      const importing=action==='import';
      const linked=s.url===state.settings?.url&&s.user===state.settings?.user;
      if(!importing)validate(s);
      if(action==='save'){
        await call('save',{settings:s,base:linked?state.base:[],last:linked?state.last:0});
        lastRun=0;show('Sync settings saved. Use Sync now once to enable scheduled updates.');return;
      }
      if(action==='test'){
        const response=await call('pull',s);
        if(!response)show('No archive found. Check the folder and use Sync now to create it.');
        else show('Archive verified · '+syncDecode(response.text).length+' profiles.');
        return;
      }
      const archive=importing?await call('import',{pass:s.pass,text:extra||''}):null;
      const result=await runSync({call,local,apply,review},s,linked?state.base||[]:[],auto,archive);
      if(!importing&&linked)await call('save',{...state,base:result.rows,last:Date.now()});
      const text='Received '+result.received+' · Sent '+result.sent;
      if(!auto)show(text);else if(result.received||result.sent)notify(text);
    }catch(error){
      const detail=error instanceof Error?error.message:String(error);
      if(auto)notify('Sync · '+detail);else show(detail);
    }finally{busy=false;fields.disabled=false;}
  }
  button.onclick=()=>{if(busy)return;d.showModal();void execute('open');};
  get('[data-close]').onclick=()=>{if(cancel)cancel();else if(!busy)d.close();};
  d.oncancel=e=>{if(busy){e.preventDefault();cancel?.();}};
  d.onclose=()=>{fill();status.textContent='';};
  for(const name of ['save','clear','test','now','export'])get('[data-'+name+']').onclick=()=>execute(name);
  get('[data-import]').onclick=()=>{
    if(mobile)return execute('import');
    const file=document.createElement('input');file.type='file';file.accept='.eiksy';
    file.onchange=async()=>{
      const source=file.files?.[0];if(!source)return;
      if(source.size>2097152)return show('Archive exceeds 2 MiB.');
      try{await execute('import',await source.text());}catch{show('Cannot read archive.');}
    };
    file.click();
  };
  setInterval(()=>{
    if(!busy&&!document.hidden&&!document.querySelector('dialog[open]')&&ready())void execute('auto');
  },60000);
  return d;
}
