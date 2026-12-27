export function sessionDirectory<T extends {id:string;name:string;username:string;host:string;port:number}>(
  profiles:T[], query:string, favorite:(id:string)=>boolean
):T[];
export function favoriteButton(name:string,pinned:boolean,toggle:(value:boolean)=>void):HTMLButtonElement;
