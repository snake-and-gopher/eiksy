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

export type DatabaseProfile={id:string,name:string,engine:string,tls:boolean,jump:string|null};

export function databasePanel(invoke:Invoke,profile:DatabaseProfile,settings:(ai:boolean)=>void){
  const panel=document.createElement('section');
  panel.className='database';
  panel.innerHTML=`
    <div class="db-layout">
      <section class="db-browser" aria-label="Database tree">
        <div class="db-tree-head">
          <strong>Tree</strong>
          <button data-db="load" title="Reload tree" aria-label="Reload tree">↻</button>
        </div>
        <div data-db="tree"></div>
      </section>
      <div class="db-work">
        <div class="db-tools">
          <button data-db="execute-tab">Execute</button>
          <button data-db="ai-tab">AI</button>
          <button data-db="settings">⚙</button>
        </div>
        <div class="db-content">
          <div data-db="execute">
            <textarea data-db="query" rows="8" spellcheck="false" aria-label="Query"></textarea>
            <div class="db-line"><button data-db="run">Run</button><span>New connection per run · closing does not cancel a query</span></div>
            <div data-db="results"></div>
          </div>
          <div data-db="ai" hidden>
            <h2>Database AI</h2>
            <p data-db="context"></p>
            <textarea data-db="question" rows="4" placeholder="Ask about the selected table or the last result" aria-label="Question"></textarea>
            <div class="db-line"><button data-db="draft">Draft query</button><button data-db="analyze">Analyze</button></div>
            <small>Review before sending. Draft shares the selected name and columns. Analyze shares up to 20 rows of the last result.</small>
            <pre data-db="answer"></pre>
          </div>
          <div data-db="status" role="status"></div>
        </div>
      </div>
    </div>`;
  const get=<T extends HTMLElement=HTMLElement>(key:string)=>panel.querySelector<T>('[data-db="'+key+'"]')!;
  function switchTo(ai:boolean){
    get('execute').hidden=ai;
    get('ai').hidden=!ai;
    get('execute-tab').classList.toggle('active',!ai);
    get('ai-tab').classList.toggle('active',ai);
    get('settings').title=ai?'AI settings':'Database settings';
  }
  get('execute-tab').onclick=()=>switchTo(false);
  get('ai-tab').onclick=()=>switchTo(true);
  get('settings').onclick=()=>settings(get('execute').hidden);
  switchTo(false);
  const engine=profile.engine;
  const query=get<HTMLTextAreaElement>('query');
  query.placeholder=engine==='MongoDB'?'MongoDB command in Extended JSON':'Enter SQL';
  const question=get<HTMLTextAreaElement>('question');
  const tree=get('tree'), results=get('results'), answer=get('answer'), status=get('status');
  let selected:Relation|undefined;
  let last:Grid|undefined;
  function contextLabel(){
    get('context').textContent=(selected?selected.schema+'.'+selected.name:'Choose a table or collection')+
      ' · '+(last?last.rows.length+' rows in the last result':'Run a query in Execute to analyze results');
  }
  contextLabel();
  function action(id:string,fn:()=>Promise<void>){
    get(id).onclick=async()=>{
      const controls=panel.querySelectorAll<HTMLInputElement>('button:not(.db-tools button),input,select,textarea');
      controls.forEach(c=>c.disabled=true);
      status.textContent='Working…';
      try{await fn();status.textContent='';}
      catch(error){status.textContent=String(error);}
      finally{controls.forEach(c=>c.disabled=false);}
    };
  }
  function execute(sql:string|null){
    return invoke<Grid[]>('execute_database',{id:profile.id,query:sql});
  }
  action('load',async()=>{
    const [grid]=await execute(null);
    selected=undefined;contextLabel();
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
          selected=item;contextLabel();
          if(!get('execute').hidden)query.value=preview(engine,item);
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
  action('run',async()=>{
    if(!query.value.trim()||!await review('Execute on '+profile.name+'?',query.value,'Execute'))return;
    last=undefined;contextLabel();
    results.replaceChildren();
    answer.textContent='';
    const grids=await execute(query.value);
    last=grids.at(-1);contextLabel();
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
    const reply=await invoke<string>('ask_database',{engine,question:question.value,context,analyze});
    answer.textContent=reply;
    if(!panel.isConnected||panel.closest('[hidden]'))return;
    if(!analyze&&await review('Review AI suggestion before running',reply,'Copy to editor')){query.value=reply;switchTo(false);}
  }
  action('draft',()=>ask(false));
  action('analyze',()=>ask(true));
  return {panel,load:()=>get('load').click()};
}
