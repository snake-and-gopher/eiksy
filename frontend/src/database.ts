type Invoke = <T>(command:string,args:Record<string,unknown>)=>Promise<T>;
type Grid = {columns:string[],rows:(string|null)[][],affected:number,truncated:boolean};
type Relation = {schema:string,name:string,columns:string[]};

export function preview(engine:string,{schema,name}:Relation){
  if(engine==='MongoDB')return JSON.stringify({find:name,filter:{},limit:100},null,2);
  const mark=engine==='MySQL'?'`':'"';
  const quote=(s:string)=>mark+s.replaceAll(mark,mark+mark)+mark;
  return 'SELECT * FROM '+quote(schema)+'.'+quote(name)+' LIMIT 100;';
}

function renderGrid(grid:Grid){
  const block=document.createElement('div');
  const summary=document.createElement('p');
  summary.textContent=grid.columns.length
    ? grid.rows.length+' rows displayed'+(grid.truncated?' · output truncated':'')
    : 'Command complete · '+grid.affected+' rows affected';
  block.append(summary);
  if(grid.columns.length){
    const table=document.createElement('table');
    const head=table.createTHead().insertRow();
    for(const col of grid.columns)head.insertCell().textContent=col;
    const body=table.createTBody();
    for(const row of grid.rows){
      const line=body.insertRow();
      for(const value of row){
        const cell=line.insertCell();
        cell.textContent=value??'NULL';
        if(value===null)cell.className='db-null';
      }
    }
    block.append(table);
  }
  return block;
}

function review(title:string, content:string, label:string){
  const modal=document.createElement('dialog');
  modal.className='db-review';
  modal.innerHTML='<h2></h2><pre></pre><form method="dialog"><button value="cancel" autofocus>Cancel</button><button value="accept"></button></form>';
  modal.querySelector('h2')!.textContent=title;
  modal.querySelector('pre')!.textContent=content;
  modal.querySelector('[value=accept]')!.textContent=label;
  document.body.append(modal);
  return new Promise<boolean>(resolve=>{
    modal.onclose=()=>{
      modal.remove();
      resolve(modal.returnValue==='accept');
    };
    modal.showModal();
  });
}

export function openDatabase(invoke:Invoke){
  const dialog=document.createElement('dialog');
  dialog.className='database';
  dialog.innerHTML=`
    <div class="db-line"><h2>Databases</h2><button id="close">Close</button></div>
    <div class="db-line">
      <select aria-label="Engine"><option>PostgreSQL</option><option>MySQL</option><option>MongoDB</option></select>
      <input type="password" autocomplete="off" aria-label="Connection URI" id="uri">
      <label><input type="checkbox" checked> TLS</label>
      <button id="load">Load tree</button>
    </div>
    <small id="hint"></small>
    <div class="db-layout">
      <div id="tree">Load the tree to browse tables or collections.</div>
      <div class="db-work">
        <textarea id="query" rows="5" spellcheck="false" aria-label="Query"></textarea>
        <div class="db-line"><button id="run">Run</button><span>New connection per run · closing does not cancel a query</span></div>
        <div role="status"></div>
        <div id="results"></div>
        <div class="db-line"><input id="question" placeholder="Ask about this table or result" aria-label="Question">
          <button id="draft">Draft query</button><button id="analyze">Analyze</button></div>
        <small>Draft shares the selected object's name and columns. Analyze shares a sample of the last result. Review before sending.</small>
        <pre id="answer"></pre>
      </div>
    </div>`;
  document.body.append(dialog);
  const get=<T extends HTMLElement=HTMLElement>(selector:string)=>dialog.querySelector<T>(selector)!;
  const engine=get<HTMLSelectElement>('select');
  const uri=get<HTMLInputElement>('#uri');
  const tls=get<HTMLInputElement>('[type=checkbox]');
  const query=get<HTMLTextAreaElement>('#query');
  const question=get<HTMLInputElement>('#question');
  const tree=get('#tree'), results=get('#results'), answer=get('#answer'), status=get('[role=status]');
  let selected:Relation|undefined;
  let last:Grid|undefined;
  function reset(){
    selected=undefined;
    last=undefined;
    tree.replaceChildren();
    results.replaceChildren();
    answer.textContent=status.textContent=query.value='';
    const scheme=engine.value==='PostgreSQL'?'postgresql':engine.value.toLowerCase();
    const example=scheme+'://user:password@host/database';
    uri.placeholder=example;
    get('#hint').textContent=example+' · URI is temporary. The TLS checkbox overrides URI settings.';
    query.placeholder=scheme==='mongodb'?'MongoDB command in Extended JSON, e.g. {"find":"orders","filter":{},"limit":100}':'Enter SQL';
  }
  reset();
  engine.onchange=()=>{uri.value='';reset();};
  uri.oninput=tls.onchange=reset;
  get('#close').onclick=()=>dialog.close();
  dialog.onclose=()=>{uri.value='';dialog.remove();};
  function action(id:string,fn:()=>Promise<void>){
    get(id).onclick=async()=>{
      const controls=dialog.querySelectorAll<HTMLInputElement>('button,input,select,textarea');
      controls.forEach(c=>c.disabled=true);
      get<HTMLButtonElement>('#close').disabled=false;
      status.textContent='Working…';
      try{await fn();status.textContent='';}
      catch(error){status.textContent=String(error);}
      finally{controls.forEach(c=>c.disabled=false);}
    };
  }
  function execute(sql:string|null){
    if(!uri.value.trim())throw Error('Enter a connection URI.');
    return invoke<Grid[]>('execute_database',{uri:uri.value.trim(),engine:engine.value,tls:tls.checked,query:sql});
  }
  action('#load',async()=>{
    const [grid]=await execute(null);
    selected=undefined;
    tree.replaceChildren();
    const groups=new Map<string,HTMLDetailsElement>();
    let current:Relation|undefined;
    let columns:HTMLElement;
    for(const [schema,name,column] of grid.rows){
      if(schema==null||name==null)continue;
      let group=groups.get(schema);
      if(!group){
        group=document.createElement('details');
        const title=document.createElement('summary');
        title.textContent=schema;
        group.open=true;
        group.append(title);
        groups.set(schema,group);
        tree.append(group);
      }
      if(current?.schema!==schema||current.name!==name){
        const item:Relation={schema,name,columns:[]};
        current=item;
        const button=document.createElement('button');
        button.textContent=name;
        columns=document.createElement('div');
        columns.hidden=true;
        const list=columns;
        button.onclick=()=>{
          tree.querySelectorAll('.active').forEach(b=>b.classList.remove('active'));
          button.classList.add('active');
          list.hidden=!list.hidden;
          selected=item;
          query.value=preview(engine.value,item);
        };
        group.append(button,columns);
      }
      if(column!=null){
        current.columns.push(column);
        const label=document.createElement('div');
        label.textContent=column;
        columns!.append(label);
      }
    }
    if(!groups.size)tree.textContent='No visible objects.';
    if(grid.truncated)tree.append('Tree truncated.');
  });
  action('#run',async()=>{
    if(!query.value.trim()||!await review('Execute with your database permissions?',query.value,'Execute'))return;
    last=undefined;
    results.replaceChildren();
    answer.textContent='';
    const grids=await execute(query.value);
    last=grids.at(-1);
    results.append(...grids.map(renderGrid));
  });
  async function ask(analyze:boolean){
    if(!question.value.trim())throw Error('Enter a question first.');
    if(analyze&&!last)throw Error('Run a query first.');
    if(!analyze&&!selected)throw Error('Select a table or collection first.');
    const context=JSON.stringify(analyze&&last?{columns:last.columns,rows:last.rows.slice(0,20),affected:last.affected,
      truncated:last.truncated||last.rows.length>20}:selected);
    if(new TextEncoder().encode(context).length>32768)throw Error('Context exceeds 32 KiB. Narrow your query or selection.');
    if(!await review('Send to your AI provider?',question.value+'\n\n'+context,'Send'))return;
    const reply=await invoke<string>('ask_database',{engine:engine.value,question:question.value,context,analyze});
    if(!dialog.open)return;
    answer.textContent=reply;
    if(!analyze&&await review('Review AI suggestion before running',reply,'Copy to editor'))query.value=reply;
  }
  action('#draft',()=>ask(false));
  action('#analyze',()=>ask(true));
  dialog.showModal();
}
