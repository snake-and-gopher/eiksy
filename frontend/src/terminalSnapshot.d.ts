import type { Terminal } from '@xterm/xterm';
export function terminalSnapshot(term:Terminal):{text:string;selected:boolean;truncated:boolean};
export function pickTerminal(term:Terminal,onAttach:(data:{text:string;label:string})=>void):void;
