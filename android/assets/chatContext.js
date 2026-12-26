'use strict';

// Build complete turns, never replay a terminal transcript or a local /run request.
function chatContext(items,scope){
  if(!scope)return [];
  const turns=[];
  let turn;
  for(const [kind,value,source] of items){
    if(kind==='user'){
      turn=source===scope?{question:value,commands:[],answer:''}:null;
      if(turn)turns.push(turn);
    }else if(turn&&source===scope){
      if(kind==='command')turn.commands.push(JSON.parse(value)[0]);
      if(kind==='answer')turn.answer=value;
    }
  }
  const messages=[];
  let remaining=16000;
  for(const {question,commands,answer} of turns.reverse()){
    if(!answer&&!commands.length)continue;
    const reply=JSON.stringify({...(commands.length?{previousCommands:commands}:{}),answer});
    if(messages.length>=24||remaining<128)break;
    const user=question.slice(0,Math.min(4096,Math.floor(remaining/2)));
    const assistant=reply.length<=remaining-user.length?reply:reply.slice(0,remaining-user.length-1)+'…';
    messages.unshift({role:'user',content:user},{role:'assistant',content:assistant});
    remaining-=user.length+assistant.length;
  }
  return messages;
}

// A direct diagnostic does not use the model. Only repeat a completed safe check,
// through the normal permission gate, when it was the very last exchange.
function repeatDiagnostic(items,question,localScope,isSafe){
  if(!/^(?:повтори(?: ещё раз| еще раз)?|ещ[её] раз|repeat(?: that)?|again)[.!]?$/iu.test(question))return question;
  const last=items[items.length-1];
  if(!last||last[0]!=='command'||last[2]!==localScope)return question;
  const [cmd]=JSON.parse(last[1]);
  return isSafe(cmd)?cmd:question;
}
