export type SyncRow={id:string;name:string;user:string;host:string;port:number;favorite:boolean;folder:string};
export function installSync(options:{
  button:HTMLElement;call:(action:string,data:unknown)=>Promise<unknown>;
  local:()=>Promise<SyncRow[]>;apply:(rows:SyncRow[])=>Promise<void>;ready:()=>boolean;
  notify:(text:string)=>void;
}):HTMLDialogElement;
