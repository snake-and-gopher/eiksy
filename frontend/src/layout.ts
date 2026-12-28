export type Layout={folders:string[],locations:Map<string,string>,favorites:Set<string>,recent:string[]};
export function readLayout(data:string):Layout{
  const {folders=[],locations=[],favorites=[],recent=[]}=JSON.parse(data);
  return {folders,locations:new Map(locations),favorites:new Set(favorites),recent};
}
export function writeLayout({folders,locations,favorites,recent}:Layout){
  return JSON.stringify({folders,locations:[...locations],favorites:[...favorites],recent});
}
export function addFolder(layout:Layout,path:string){
  const parts=path.split('/').map(s=>s.trim());
  if(parts.some(s=>!s)||path.length>256)throw Error('Enter a folder path of up to 256 characters.');
  let folder='';
  for(const part of parts){
    folder=folder?folder+'/'+part:part;
    if(!layout.folders.includes(folder))layout.folders.push(folder);
  }
  return folder;
}
export function forget(layout:Layout,id:string){
  layout.locations.delete(id);
  layout.favorites.delete(id);
  layout.recent=layout.recent.filter(key=>key!==id);
}
