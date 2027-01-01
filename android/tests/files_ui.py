"""Run after npm ci --prefix frontend with Python Playwright and Chromium installed."""
from pathlib import Path
import shutil
from playwright.sync_api import sync_playwright

root = Path(__file__).resolve().parents[2]
assets = root / 'android/assets'
frontend = root / 'frontend'
xterm = frontend / 'node_modules/@xterm'


def asset(route):
    name = route.request.url.split('localhost/')[1] or 'index.html'
    if name in ('terminalSnapshot.js', 'sessionDirectory.js'):
        body = (frontend / 'src' / name).read_text().replace('export function ', 'function ')
        return route.fulfill(body=body, content_type='text/javascript')
    for folder in (assets, frontend / 'src', frontend / 'public/brand', xterm / 'xterm/lib',
                   xterm / 'xterm/css', xterm / 'addon-fit/lib'):
        if (folder / name).is_file():
            return route.fulfill(path=folder / name)
    route.abort()


with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path=shutil.which('google-chrome') or shutil.which('chromium'))
    page = browser.new_page(viewport={'width': 360, 'height': 740}, is_mobile=True, has_touch=True)
    page.set_default_timeout(3000)
    errors = []
    page.on('pageerror', lambda error: errors.append(str(error)))
    page.route('http://localhost/**', asset)
    page.add_init_script("""
      window.calls=[];
      window.Eiksy=new Proxy({fontSize:()=>12}, {get:(o,k)=>o[k]||((...args)=>{
        calls.push([k,...args]); return '[]';
      })});
    """)
    page.goto('http://localhost/')
    def emit(event, data):
        page.evaluate('([k,v])=>receive(k,typeof v==="string"?v:JSON.stringify(v))', [event,data])

    def fits():
        assert page.evaluate('document.body.scrollWidth<=innerWidth && document.querySelector("#files").scrollWidth<=innerWidth')

    page.tap('#newSession')
    emit('open', 'demo')
    page.tap('#filesTab')
    emit('files', ['/srv/services/production/logs', [['archive',True,0],['events.log',False,1097],['x'*190,False,1]]])
    fits()
    page.fill('#filterFiles','EVENT')
    assert page.locator('#listing button:visible').count()==1
    page.tap('#listing button:visible')
    page.tap('#download')
    assert page.evaluate('calls.at(-1)')[0]=='download'
    emit('fileStatus','Download cancelled.')
    page.tap('#returnFiles')
    page.tap('#upload')
    emit('uploadName','../bad')
    page.tap('#confirmName')
    assert page.is_visible('#fileDialog')
    page.tap('#cancelName')
    assert page.evaluate('calls.at(-1)')==['upload','']
    page.tap('#upload')
    emit('uploadName','data.bin')
    page.tap('#confirmName')
    assert page.evaluate('calls.at(-1)')==['upload','/srv/services/production/logs/data.bin']
    emit('uploaded','/srv/services/production/logs/data.bin')
    emit('files',['/tmp',[]])
    assert page.inner_text('#count')=='Empty folder'
    page.tap('#createFile')
    page.fill('#newName','note.txt')
    page.tap('#confirmName')
    assert page.evaluate('calls.at(-1)')==['newFile','/tmp/note.txt']
    emit('editor','')
    page.fill('#editor','Привет')
    page.set_viewport_size({'width':320,'height':406})
    fits()
    page.tap('#saveFile')
    emit('fileStatus','File already exists.')
    assert page.input_value('#editor')=='Привет'
    page.tap('#renameDraft')
    page.fill('#newName','new.txt')
    page.tap('#confirmName')
    emit('editor','')
    assert page.input_value('#editor')=='Привет'
    page.tap('#returnFiles')
    assert page.input_value('#editor')=='Привет'
    page.tap('#returnFiles')
    page.tap('#aiTab')
    emit('fileProposal',dict(action='edit',path='/tmp/test',find='before',text='after'))
    page.tap('#chat button:last-child')
    emit('editor','line before')
    assert page.input_value('#editor')=='line after'
    assert page.evaluate('calls.filter(c=>c[0]==="saveFile").length')==1
    page.tap('#attachFile')
    assert page.input_value('#excerpt')=='after'
    assert not page.evaluate('calls.some(c=>c[0]==="ask")')
    assert not errors, errors
    browser.close()
