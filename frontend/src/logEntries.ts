export type LogEntry={time:string;origin:string;level:string;message:string};
const levels=['emergency','alert','critical','error','warning','notice','info','debug'];
function severity(text:string){
  const label=text.match(/\b(emerg(?:ency)?|alert|crit(?:ical)?|fatal|err(?:or)?|warn(?:ing)?|notice|info|debug|trace)\b/i)?.[1].toLowerCase();
  if(!label)return 'unknown';
  return ({err:'error',warn:'warning',crit:'critical',emerg:'emergency',fatal:'critical'} as Record<string,string>)[label]??label;
}
export function parseSyslog(text:string):LogEntry[]{
  return text.split(/\r?\n/).filter(Boolean).slice(-500).reverse().map(line=>{
    const pri=line.match(/^<(\d{1,3})>/);
    const body=line.slice(pri?.[0].length??0);
    const match=body.match(/^(?:1 )?(\d{4}-\d\d-\d\dT\S+|[A-Z][a-z]{2} +\d{1,2} \d\d:\d\d:\d\d) (\S+) (.*)$/);
    const message=match?.[3]??body;
    return {time:match?.[1]??'',origin:match?.[2]??'',message,
      level:pri&&Number(pri[1])<=191?levels[Number(pri[1])%8]:severity(message)};
  });
}
export function elasticEntry(source:unknown):LogEntry{
  const row=(source??{}) as Record<string,unknown>;
  function field(name:string){
    const [key,sub]=name.split('.');
    const value=row[name]??(row[key] as Record<string,unknown>|undefined)?.[sub];
    return typeof value==='string'?value:'';
  }
  const message=field('message')||JSON.stringify(row);
  return {time:field('@timestamp'),origin:[field('host.name'),field('service.name')].filter(Boolean).join(' / '),
    level:severity(field('log.level')||message),message};
}
