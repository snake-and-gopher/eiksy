import {basicSetup,EditorView} from 'codemirror';
import {Compartment,EditorState} from '@codemirror/state';
import {unifiedMergeView} from '@codemirror/merge';
import {oneDark} from '@codemirror/theme-one-dark';
import {StreamLanguage} from '@codemirror/language';
import {properties} from '@codemirror/legacy-modes/mode/properties';
import {shell} from '@codemirror/legacy-modes/mode/shell';
import {json} from '@codemirror/lang-json';
import {python} from '@codemirror/lang-python';
import {javascript} from '@codemirror/lang-javascript';
import {yaml} from '@codemirror/lang-yaml';
import {sql} from '@codemirror/lang-sql';

function language(path:string){
  switch(path.split('.').pop()?.toLowerCase()){
    case 'json':return json();
    case 'py':return python();
    case 'ts':case 'js':return javascript({typescript:path.endsWith('.ts')});
    case 'yaml':case 'yml':return yaml();
    case 'sql':return sql();
    case 'sh':case 'bash':return StreamLanguage.define(shell);
    case 'ini':case 'conf':case 'properties':case 'env':return StreamLanguage.define(properties);
    default:return [];
  }
}

export function editor(parent:HTMLElement,path:string,original:string,draft:string,review:boolean){
  const comparison=new Compartment();
  const newline=original.match(/\r\n|\r|\n/)?.[0]??'\n';
  if(/[\r\n]/.test(original.split(newline).join('')))throw Error('Mixed line endings. Download this file instead.');
  const diff=()=>unifiedMergeView({original:original.split(newline).join('\n'),mergeControls:false});
  const view=new EditorView({parent,doc:draft.replace(/\r\n?|\n/g,newline),extensions:[
    basicSetup,oneDark,language(path),EditorState.lineSeparator.of(newline),comparison.of(review?diff():[])
  ]});
  return {
    text:()=>view.state.sliceDoc(),
    excerpt:()=>{const {from,to}=view.state.selection.main;return from===to?view.state.sliceDoc():view.state.sliceDoc(from,to);},
    toggle(){review=!review;view.dispatch({effects:comparison.reconfigure(review?diff():[])});return review;},
    destroy:()=>view.destroy()
  };
}
