// Each result ID is single-use. Stop at a manual approval or loss of consent.
export async function continueDiagnostics<T extends {diagnostic_id?:string;pending?:unknown}>(
  result:T, consent:()=>boolean, next:(id:string,step:number)=>Promise<T>, limit=5
){
  for(let step=1;step<=Math.min(12,limit) && !result.pending && result.diagnostic_id && consent();step++){
    result=await next(result.diagnostic_id,step);
  }
  return result;
}
