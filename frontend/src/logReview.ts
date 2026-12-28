import type {LogEntry} from './logEntries';

export type Invoke=<T>(command:string,args:Record<string,unknown>)=>Promise<T>;
type Provider={endpoint:string,model:string,cloud:boolean};

export async function reviewLogs(invoke:Invoke,rows:LogEntry[]){
  const dialog=document.createElement('dialog');
  dialog.className='logs log-review';
  dialog.innerHTML=`
    <div class="log-title"><h2>Review before sending</h2><button>Close</button></div>
    <small>Checking AI settings…</small>
    <label>Selected events · remove secrets before sending
      <textarea rows="7" spellcheck="false"></textarea>
    </label>
    <input aria-label="Question" value="What happened and what should I check next?">
    <div class="log-filters"><button disabled>Send to Eiksy</button><small></small></div>
    <pre role="status"></pre>`;
  const excerpt=dialog.querySelector('textarea')!;
  excerpt.value=rows.map(e=>JSON.stringify(e)).join('\n');
  const question=dialog.querySelector('input')!;
  const send=dialog.querySelector<HTMLButtonElement>('.log-filters button')!;
  const answer=dialog.querySelector('pre')!;
  const [destination,count]=Array.from(dialog.querySelectorAll('small'));
  dialog.querySelector('button')!.onclick=()=>dialog.close();
  dialog.onclose=()=>dialog.remove();
  document.body.append(dialog);
  dialog.showModal();
  try{
    const provider=await invoke<Provider|null>('ai_settings',{});
    if(!provider)throw Error('Configure a provider in AI settings first.');
    destination.textContent=provider.model+' · '+provider.endpoint+' · One request, no tools or chat history';
    function validate(){
      const bytes=new TextEncoder().encode(excerpt.value).length;
      count.textContent=bytes+' / 32768 bytes';
      send.disabled=bytes>32768||!excerpt.value.trim()||!question.value.trim();
    }
    excerpt.oninput=question.oninput=validate;
    validate();
    send.onclick=async()=>{
      question.disabled=excerpt.disabled=send.disabled=true;
      answer.textContent='Analyzing…';
      try{
        answer.textContent=await invoke<string>('analyze_logs',{provider,question:question.value,context:excerpt.value});
      }catch(error){answer.textContent=String(error);}
      finally{question.disabled=excerpt.disabled=false;validate();}
    };
  }catch(error){destination.textContent=String(error);}
}
