"""Exercise the desktop SFTP workflow against a local, mocked Tauri bridge."""
from pathlib import Path
import shutil
from playwright.sync_api import sync_playwright

dist = Path(__file__).resolve().parents[1] / 'dist'
with sync_playwright() as p:
    browser = p.chromium.launch(executable_path=shutil.which('google-chrome') or shutil.which('chromium'))
    page = browser.new_page(viewport=dict(width=1120,height=710))
    page.route('http://localhost/**',lambda r:r.fulfill(path=dist/(r.request.url.split('localhost/')[1] or 'index.html')))
    page.add_init_script("""
      const profile={name:'Demo',username:'ops',host:'demo.example',port:22,id:'demo'};
      const agent={messages:[],limits:{share:false},audit:[]};
      let files=false;
      window.__TAURI__={core:{invoke:async (k,a)=>{
        switch(k){
          case 'overview':return {profiles:[profile],history:[],storage:'unlocked'};
          case 'session_layout':return '{}';
          case 'session_connect':return {session:a.mode,profile:profile.name};
          case 'sftp_list':files=true;return;
          case 'sftp_poll':
            if(!files)return null;
            files=false;
            return {kind:'directory',path:'/home/ops',entries:['deploy.sh','demo.log'].map(name=>({name,dir:false,size:10}))};
          case 'sftp_text':
            if(a.content==null)return 'echo hello';
            window.saved=a;return '';
          case 'sftp_upload':window.uploaded=a;return;
          case 'ai_snapshot':return agent;
          case 'ai_ask':return {...agent,file:{action:'edit',path:'/home/ops/deploy.sh',find:'hello',text:'updated'}};
          default:return [];
        }
      }}};
    """)
    errors=[]
    page.on('pageerror',lambda err:errors.append(str(err)))
    page.set_default_timeout(6000)
    page.goto('http://localhost/')
    page.dblclick('.profile[data-kind=SSH] >> nth=0')
    page.click('#tools button:text("SFTP")')
    page.wait_for_selector(".filelist button:visible")
    page.fill('.filebar input[type=search]','deploy')
    page.wait_for_selector('.filelist button:visible')
    assert page.locator('.filelist button:visible').count()==1
    page.click('.filelist button:visible',button='right')
    page.click('text=Edit text')
    page.wait_for_selector('.cm-content')
    assert 'echo hello' in page.inner_text('.cm-content')
    page.click('#modal button:text("Attach to AI")')
    page.wait_for_selector('.agent textarea:visible')
    page.click('.agent button:text("Remove")')
    page.fill('.agent textarea:visible','change hello')
    page.click('.agent button:text-is("Send")')
    page.click('text=Review SFTP edit')
    page.wait_for_selector('.cm-content')
    page.click('#modal button:text("Save changes")')
    assert page.evaluate("saved.original==='echo hello' && saved.content==='echo updated'")
    page.click('text=New text file')
    page.fill('#modal input','/home/ops/notes.txt')
    page.locator('.cm-content').fill('text')
    page.click('#modal button:text("Create file")')
    assert page.evaluate('saved.original===null')
    page.evaluate("""()=>{let d=new DataTransfer();d.items.add(new File(['abc'],'notes.txt'));document.querySelector('.file-browser').dispatchEvent(new DragEvent('drop',{dataTransfer:d,bubbles:true}))}""")
    page.click('#modal button:text("Upload")')
    page.wait_for_function('!!window.uploaded')
    assert page.evaluate('uploaded.path')=='/home/ops/notes.txt'
    assert page.evaluate('uploaded.bytes')==[97,98,99]
    assert not errors,errors
    browser.close()
