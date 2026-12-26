// Called only by a user gesture. Manual fallback reads the active screen or selection.
export function terminalSnapshot(term) {
  let text = term.getSelection();
  const selected = !!text;
  if (!selected) {
    const buffer = term.buffer.active;
    for (let i = 0; i < term.rows; i++) {
      const line = buffer.getLine(buffer.viewportY + i);
      if (!line) break;
      if (i && !line.isWrapped) text += '\n';
      text += line.translateToString(true);
    }
  }
  text = text.replace(/\r\n?/g, '\n').replace(/[\p{Cc}\p{Cf}]/gu, c => c === '\n' || c === '\t' ? c : ' ').trimEnd();
  if (/PRIVATE KEY/i.test(text)) throw new Error('Select text without private key material.');
  text = text.replace(/^.*(?:password|passwd|secret|token|api[_-]?key|authorization|cookie|bearer|:\/\/[^/ ]+@).*$/gim,'[redacted]')
    .replace(/[a-zA-Z0-9_+/=-]{32,}/g,'[redacted]');
  if (!text.trim()) throw new Error('The terminal is empty.');
  return { text: text.slice(-8000), selected, truncated: text.length > 8000 };
}

// Parse only the rendered buffer, on demand. Never record input events (including passwords).
export function terminalCommands(term) {
  const buffer = term.buffer.active;
  if (buffer.type === 'alternate') return [];
  const lines = [];
  for (let i = 0; i <= buffer.baseY + buffer.cursorY; i++) {
    const line = buffer.getLine(i);
    if (!line) continue;
    const text = line.translateToString(!buffer.getLine(i+1)?.isWrapped);
    if (line.isWrapped && lines.length) lines[lines.length-1] += text;
    else lines.push(text);
  }
  const prompts = /^(?:(?:\[[^\]]{1,180}\]|[\w.\-]+@[\w.\-]+(?::[^#$]*)?|[\w.\-]+|[~\/][^#$]*)?\s?[$#%❯➜]|(?:PS )?[A-Za-z]:\\[^>]*>)(?:\s+|$)(.*)$/u;
  const commands = [];
  let current;
  for (const line of lines) {
    const match = line.match(prompts);
    if (match) {
      if (current) commands.push(current);
      current = match[1].trim() ? {command:match[1],lines:[]} : null;
    } else if (current) current.lines.push(line);
  }
  // A final line without a following prompt can still be an unfinished input.
  if (current && current.lines.length) commands.push({...current,incomplete:true});
  return commands.slice(-100);
}

export function commandExcerpt(entries, selected, rows) {
  const blocks = entries.filter((_,i)=>selected.has(i));
  if (!blocks.length || (rows && (blocks.length!==1 || !rows.size))) throw Error('Select a command or output lines.');
  const text = blocks.map(({command,lines})=>[command,...lines.filter((_,i)=>!rows||rows.has(i))].join('\n')).join('\n\n');
  if (/PRIVATE KEY/i.test(text)) throw Error('Exclude private key material before attaching.');
  if (text.length>64000) throw Error('Over 64,000 characters. Select fewer commands or lines.');
  return {text,label:blocks.length===1?(rows?rows.size+' selected lines':'Full command output'):blocks.length+' commands'};
}

export function pickTerminal(term, onAttach) {
  const entries=terminalCommands(term);
  const manual=()=>{
    const snapshot=terminalSnapshot(term);
    onAttach({text:snapshot.text,label:(snapshot.selected?'Selection':'Visible terminal')+(snapshot.truncated?' · last 8000 characters':'')});
  };
  if(!entries.length)return manual();
  const dialog=document.createElement('dialog');
  dialog.className='terminal-picker';
  function element(tag,text=''){
    const el=document.createElement(tag);
    el.textContent=text;
    return el;
  }
  const selected=new Set();
  const title=element('h2','Choose commands');
  const hint=element('small','Detected from shell prompts. Check the preview for missing lines and secrets.');
  const list=element('div');
  list.className='terminal-options';
  const status=element('small');
  status.setAttribute('role','alert');
  const controls=element('div');
  controls.className='terminal-actions';
  dialog.append(title,hint,list,status,controls);
  function button(label,fn){
    const b=element('button',label);
    b.onclick=()=>{try{fn();}catch(e){status.textContent=e.message;}};
    return b;
  }
  function row(text,meta,set,index,update){
    const label=element('label');
    const box=element('input');
    box.type='checkbox';
    box.checked=set.has(index);
    box.onchange=()=>{
      if(box.checked)set.add(index);else set.delete(index);
      status.textContent='';
      update();
    };
    const item=element('div');
    item.append(element('code',text||' '),element('small',meta));
    label.append(box,item);
    list.append(label);
  }
  function attach(rows){
    const data=commandExcerpt(entries,selected,rows);
    onAttach(data);
    dialog.close();
  }
  function chooseLines(){
    const rows=new Set();
    const entry=entries[[...selected][0]];
    title.textContent='Choose output lines';
    hint.textContent=entry.command;
    list.replaceChildren();
    const done=button('Attach lines',()=>attach(rows));
    const update=()=>{
      done.disabled=!rows.size;
      done.textContent='Attach lines ('+rows.size+')';
    };
    entry.lines.forEach((line,i)=>row(line,'Line '+(i+1),rows,i,update));
    controls.replaceChildren(button('Back',commands),done);
    update();
    list.scrollTop=0;
  }
  function commands(){
    title.textContent='Choose commands';
    hint.textContent='Detected from shell prompts. Check the preview for missing lines and secrets.';
    list.replaceChildren();
    const lines=button('Choose lines',chooseLines);
    const done=button('Attach',()=>attach());
    const update=()=>{
      lines.hidden=selected.size!==1||!entries[[...selected][0]].lines.length;
      done.disabled=!selected.size;
      done.textContent=selected.size===1?'Full output':'Attach selected ('+selected.size+')';
    };
    for(let i=entries.length-1;i>=0;i--){
      const item=entries[i];
      row(item.command,item.lines.length+' lines'+(item.incomplete?' · possibly incomplete':''),selected,i,update);
    }
    controls.replaceChildren(button('Cancel',()=>dialog.close()),button(term.getSelection()?'Selection':'Visible text',()=>{manual();dialog.close();}),lines,done);
    status.textContent='';
    update();
    list.scrollTop=0;
  }
  dialog.onclose=()=>dialog.remove();
  document.body.append(dialog);
  commands();
  dialog.showModal();
}
