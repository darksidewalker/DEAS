"""Ctrl+F in real GTK/WebKit with mocked IPC, rendered off screen.
Run: GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1 WEBKIT_DISABLE_COMPOSITING_MODE=1 LIBGL_ALWAYS_SOFTWARE=1 \
     /usr/bin/python tools/verify_find.py URL [OUTPUT_DIRECTORY]
Use an isolated Vite --host 127.0.0.1 --port PORT --strictPort server.

Checks: Ctrl+F opens the bar over Generate; page text gets CSS highlights; the prompt textarea is searched without its
value or selection changing and its box sits where the engine draws the word; a match far down a long prompt and far up
the Logs view is scrolled into sight; with the highlight API removed, page text is drawn as boxes on the words; hidden
views are not counted; Escape returns focus and leaves nothing behind.
"""
import json
from pathlib import Path
import sys
from verify_spellcheck import fixture
import gi

gi.require_version('Gtk', '3.0')
gi.require_version('WebKit2', '4.1')
from gi.repository import Gtk, WebKit2, GLib

URL = sys.argv[1] if len(sys.argv) > 1 else 'http://127.0.0.1:1420'
OUT = Path(sys.argv[2]) if len(sys.argv) > 2 else Path.home()/'.cache/deas-find'

TEST = r"""window.__RESULT=null;(async()=>{
const wait=async(f)=>{for(let i=0;i<200;i++){const v=f();if(v)return v;await new Promise(r=>setTimeout(r,50));}throw Error('Timed out: '+f);};
const check=(ok,msg)=>{if(!ok)throw Error(msg);};
const tick=(ms=250)=>new Promise(r=>setTimeout(r,ms));
const click=async(s)=>{(await wait(()=>document.querySelector(s))).click();await tick();};
const set=(el,value)=>{const proto=el instanceof HTMLTextAreaElement?HTMLTextAreaElement:HTMLInputElement;Object.getOwnPropertyDescriptor(proto.prototype,'value').set.call(el,value);el.dispatchEvent(new Event('input',{bubbles:true}));};
const key=(el,k,more={})=>el.dispatchEvent(new KeyboardEvent('keydown',{key:k,bubbles:true,cancelable:true,...more}));
const bar=()=>document.querySelector('.find-bar');
const query=()=>document.querySelector('[data-find-input]');
const count=()=>document.querySelector('.find-count').textContent;
const boxes=()=>[...document.querySelectorAll('.find-box')];
const inside=(a,b)=>a.left>=b.left-2&&a.right<=b.right+2&&a.top>=b.top-2&&a.bottom<=b.bottom+2;
const textX=(el,prefix)=>{const s=getComputedStyle(el),c=document.createElement('canvas').getContext('2d');c.font=s.font;return el.getBoundingClientRect().left+parseFloat(s.paddingLeft)+parseFloat(s.borderLeftWidth)+c.measureText(prefix).width;};
const report={highlightApi:!!(CSS.highlights&&window.Highlight)};
await click('[data-node=studio]');await click('[data-studio-tab=generate]');
const prompt=await wait(()=>document.querySelector('#run-positive'));
set(prompt,'a zebrafish and a second zebrafish');await tick();
prompt.focus();prompt.setSelectionRange(2,5);
check(!key(prompt,'f',{ctrlKey:true}),'Ctrl+F default not prevented');
await wait(query);check(document.activeElement===query(),'query not focused');
set(query(),'ZEBRAFISH');await tick();
check(count()==='1 of 2','prompt count '+count());
let found=boxes();check(found.length===2,'prompt boxes '+found.length);
const pr=prompt.getBoundingClientRect(),b0=found[0].getBoundingClientRect();
check(inside(b0,pr)&&b0.width>20,'box outside the prompt '+JSON.stringify({b0,pr}));
check(Math.abs(b0.left-textX(prompt,'a '))<2,'box x '+b0.left+' expected '+textX(prompt,'a '));
check(prompt.value==='a zebrafish and a second zebrafish'&&prompt.selectionStart===2&&prompt.selectionEnd===5,'prompt changed');
report.textarea={x:b0.left,expected:textX(prompt,'a '),width:b0.width};
// A match far below the visible rows scrolls the prompt, not its value.
set(prompt,'filler line\n'.repeat(80)+'quagga at the end');await tick();
set(query(),'quagga');await tick(400);
check(count()==='1 of 1','long prompt count '+count());
check(prompt.scrollTop>100,'long prompt did not scroll: '+prompt.scrollTop);
found=boxes();check(found.length===1&&inside(found[0].getBoundingClientRect(),prompt.getBoundingClientRect()),'long prompt box '+found.length);
report.longPromptScroll=prompt.scrollTop;
// Page text: the highlight API carries it, so no boxes are drawn for it.
set(prompt,'');await tick();
const label=document.querySelector('[data-pipeline]').closest('label')||document.querySelector('[data-pipeline]').parentElement;
const walker=document.createTreeWalker(label,NodeFilter.SHOW_TEXT);let node=walker.nextNode();while(node&&node.data.trim().length<3)node=walker.nextNode();
check(node,'no pipeline label text');const word=node.data.trim();
set(query(),word);await tick();
check(/^1 of \d+$/.test(count()),'label count '+count());
if(report.highlightApi){
 check(CSS.highlights.get('deas-find').size===Number(count().split(' of ')[1]),'highlight size '+CSS.highlights.get('deas-find').size);
 check(CSS.highlights.get('deas-find-current').size===1,'current highlight');
 check(boxes().length===0,'boxes beside highlights');
}
report.label={word,count:count()};
// Without the API (older WebKitGTK) the same text is drawn as boxes on the words.
CSS.highlights&&CSS.highlights.clear();
Object.defineProperty(CSS,'highlights',{value:undefined,configurable:true});
set(query(),word+' ');set(query(),word);await tick(400);
found=boxes();check(found.length>=1,'no fallback boxes');
const range=document.createRange();range.setStart(node,node.data.indexOf(word));range.setEnd(node,node.data.indexOf(word)+word.length);
const want=range.getBoundingClientRect();
check(found.some(b=>{const r=b.getBoundingClientRect();return Math.abs(r.left-want.left)<2&&Math.abs(r.top-want.top)<2&&Math.abs(r.width-want.width)<2;}),'fallback box misplaced');
report.fallback={boxes:found.length,count:count()};
// Another view: Generate is retained and hidden, so its text no longer counts; long Logs scroll to the match.
set(query(),'needle-line');await tick();
check(count()==='No matches','hidden log text counted '+count());
await click('[data-node=logs]');await wait(()=>/^1 of 1$/.test(count()));
const view=document.querySelector('.logs-view');
set(query(),'needle-lin');await tick(400);
check(view.scrollTop<view.scrollHeight-view.clientHeight-200,'logs did not scroll to the match '+view.scrollTop+'/'+view.scrollHeight);
found=boxes();check(found.length===1&&inside(found[0].getBoundingClientRect(),view.getBoundingClientRect()),'logs box '+found.length);
report.logs={scrollTop:view.scrollTop,scrollHeight:view.scrollHeight};
set(query(),'zebrafish');await tick();
check(count()==='No matches','hidden Generate text counted '+count());
key(query(),'Escape');await tick();
check(!bar()&&!boxes().length,'bar or boxes left behind');
check(!window.__errors.length,'Browser errors: '+window.__errors);
window.__RESULT={passed:true,viewport:innerWidth,...report};
})().catch(e=>window.__RESULT={error:String(e),stack:e.stack,text:document.body.innerText.slice(-3000)});'started'"""


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    manager = WebKit2.UserContentManager()
    init = fixture().replace("if(command==='native_job_current')return null;", """if(command==='native_job_current')return null;
if(command==='native_logs_file')return null;
if(command==='native_logs')return args.after?[]:Array.from({length:300},(_, i)=>({seq:i+1,time:0,source:'deas',text:i===3?'needle-line':'ordinary line '+i}));""") + r"""
localStorage.clear();window.__unexpected=[];window.__errors=[];window.__checked=[];window.__suggested=[];
window.addEventListener('error',e=>window.__errors.push(e.message));
window.addEventListener('unhandledrejection',e=>window.__errors.push(String(e.reason)));
localStorage.setItem('deas.pref.install.root',JSON.stringify('/fixture/env'));
localStorage.setItem('deas.pref.backend.autostart','false');
localStorage.setItem('deas.pref.interface.experience',JSON.stringify('advanced'));
localStorage.setItem("deas.locale.v1","en");"""
    manager.add_script(WebKit2.UserScript.new(init, WebKit2.UserContentInjectedFrames.TOP_FRAME, WebKit2.UserScriptInjectionTime.START, None, None))
    view = WebKit2.WebView.new_with_user_content_manager(manager)
    window = Gtk.OffscreenWindow(); window.set_default_size(1440, 1000); view.set_size_request(1440, 1000); window.add(view)
    failures, report, started = [], {}, False

    def fail(error):
        failures.append(str(error)); Gtk.main_quit()

    def checked(web, result, *_):
        try:
            value = json.loads(web.evaluate_javascript_finish(result).to_string())
            if value is None:
                GLib.timeout_add(100, poll); return
            assert value.get('passed'), value
            report.update(value)
            Gtk.main_quit()
        except Exception as error: fail(error)

    def poll():
        view.evaluate_javascript('JSON.stringify(window.__RESULT)', -1, None, None, None, checked, None)
        return False

    def loaded(web, event):
        nonlocal started
        if event == WebKit2.LoadEvent.FINISHED and not started:
            started = True
            view.evaluate_javascript(TEST, -1, None, None, None, None, None)
            GLib.timeout_add(100, poll)

    view.connect('load-changed', loaded)
    GLib.timeout_add_seconds(60, lambda: fail('Find fixture timeout'))
    window.show_all(); view.load_uri(URL); Gtk.main()
    (OUT/'results.json').write_text(json.dumps(report, indent=2)+'\n', encoding='utf-8')
    assert not failures, failures
    print('PASS GTK/WebKit find', json.dumps(report), WebKit2.get_major_version(), WebKit2.get_minor_version(), WebKit2.get_micro_version())


if __name__ == '__main__':
    main()
