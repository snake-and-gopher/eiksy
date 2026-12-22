export function parentDirectory(path: string): string {
  let current = path.replace(/\/+$/, '');
  while (current.endsWith('/.')) current = current.slice(0, -2).replace(/\/+$/, '');
  if (!current) return '/';
  const separator = current.lastIndexOf('/');
  const leaf = current.slice(separator + 1);
  if (leaf === '..') return current + '/..';
  if (leaf === '.') return '..';
  if (separator < 0) return '.';
  return current.slice(0, separator) || '/';
}

export type Entry = {name:string;dir:boolean;size:number|null};
export const join = (parent:string,name:string)=>parent.replace(/\/$/,'')+'/'+name;

export function sortedEntries(entries:Entry[]){
  return entries.filter(e=>e.name && e.name!=='.' && e.name!=='..' && !e.name.includes('/'))
    .sort((a,b)=>Number(b.dir)-Number(a.dir)||a.name.localeCompare(b.name,undefined,{numeric:true}));
}

export function fileSize(bytes:number|null){
  if(bytes==null)return '—';
  let unit=0;
  const units=['B','KiB','MiB','GiB','TiB'];
  while(bytes>=1024 && unit<units.length-1){bytes/=1024;unit++;}
  return Number(bytes.toFixed(1))+' '+units[unit];
}

// Cache only folder names. A branch is populated on its first successful listing.
export class FolderTree {
  root='.';
  children=new Map<string,string[]>();
  expanded=new Set<string>();

  visit(path:string,entries:Entry[]){
    // Reveal the selected branch even if it was previously collapsed.
    // A manually entered path outside the known tree becomes a new root.
    let cursor=path;
    const ancestors:string[]=[];
    while(cursor!==this.root){
      const parent=parentDirectory(cursor);
      if(parent===cursor || !this.children.get(parent)?.some(name=>join(parent,name)===cursor)){
        this.children.clear();
        this.expanded.clear();
        ancestors.length=0;
        this.root=path;
        break;
      }
      ancestors.push(parent);
      cursor=parent;
    }
    this.children.set(path,entries.filter(e=>e.dir).map(e=>e.name));
    this.expanded.add(path);
    for(const ancestor of ancestors)this.expanded.add(ancestor);
  }

  rows(){
    const rows:{path:string;name:string;depth:number}[]=[];
    const stack=[{path:this.root,name:this.root==='.'?'Home':this.root,depth:0}];
    while(stack.length){
      const row=stack.pop()!;
      rows.push(row);
      if(!this.expanded.has(row.path))continue;
      const names=this.children.get(row.path)??[];
      for(let i=names.length-1;i>=0;i--){
        stack.push({path:join(row.path,names[i]),name:names[i],depth:row.depth+1});
      }
    }
    return rows;
  }
}
