"""LTX Storyboard overlay: real Chromium layout + interaction, mocked IPC, no generation.

uv run --no-project --with playwright==1.64.1 python tools/verify_storyboard.py URL OUT
"""
from pathlib import Path
import json
import re
import sys
from playwright.sync_api import sync_playwright, expect

ROOT = Path(__file__).resolve().parents[1]
URL = (sys.argv[1] if len(sys.argv) > 1 else 'http://127.0.0.1:1431').rstrip('/')
OUT = Path(sys.argv[2]) if len(sys.argv) > 2 else ROOT / 'artifacts/verification/storyboard'
PLAN = {'enabled': True, 'session': 'story-fixture', 'outputMode': 'full', 'steps': [
    {'id': 'g1', 'seconds': 5, 'action': '', 'segments': [{'id': 's1', 'seconds': 5, 'prompt': ''}]},
    {'id': 'g2', 'seconds': 6, 'action': '', 'segments': [
        {'id': 's2', 'seconds': 3, 'prompt': 'She turns toward the window, rain streaks the glass.'},
        {'id': 's3', 'seconds': 3, 'prompt': 'Close-up: she smiles, the camera slowly pushes in.'}]}]}
INIT = r"""
localStorage.clear(); localStorage.setItem('deas.locale.v1', LOCALE);
localStorage.setItem('deas.pref.studio.run.pipeline', JSON.stringify('t2v'));
localStorage.setItem('deas.pref.studio.run.continuity.ltx', JSON.stringify(PLAN));
localStorage.setItem('deas.pref.studio.run.positive', JSON.stringify('A woman in a red coat stands in a dim café, cinematic, 35mm film grain.'));
window.isTauri=true; window.__calls=[]; window.__unexpected=[];
let callback=0;
window.__TAURI_INTERNALS__={metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},transformCallback:()=>++callback,
 convertFileSrc:path=>path,
 invoke:async(command,args={})=>{
  window.__calls.push({command,args});
  if(command==='plugin:event|listen')return ++callback;
  if(command==='plugin:event|unlisten')return null;
  if(command==='native_workbench_current')return {jobs:[],preparing:0,capacity:20,stopAvailable:false,stopping:false,admissionEpoch:0};
  if(command==='native_llm_read')return {provider:'ollama',baseUrl:'http://127.0.0.1:11434'};
  if(command==='native_wildcard_library')return JSON.stringify({categories:[]});
  if(command==='native_audio_enhance_capabilities')return {};
  if(command==='native_media_thumbnail')return null;
  if(command==='native_media_reference_thumbnail')return null;
  if(command==='native_media_star_status')return {starred:false,unavailable:null};
  if(command==='native_media_star_notice')return null;
  if(command==='native_media_describe')return null;
  if(command==='native_media_list')return {path:args.path,parent:null,entries:[
    {name:'portrait.png',path:'/in/portrait.png',kind:'file',media:'image',size:1,modified:1},
    {name:'window.png',path:'/in/window.png',kind:'file',media:'image',size:1,modified:2}],truncated:false};
  if(command==='native_recipe_prerequisites')return {baseUrl:args.baseUrl,recipeId:'checkpoint-text-to-image-diagnostic',version:1,missingNodes:[],generationReady:false,allowlist:{nodes:[],checkpoints:[],loras:[],samplers:['euler'],schedulers:['simple']}};
  if(command==='native_ltx_session')return {latestId:'ltxroot0001',clips:[{clipId:'ltxroot0001',parent:null,frames:121,completed:1,export:null},{clipId:'ltxstep0002',parent:'ltxroot0001',frames:265,completed:2,export:{filename:'b.mp4',subfolder:'raw/video',type:'output',startFrame:121,frames:144}}]};
  if(command==='native_models_scan')return [
   {category:'diffusion_models',name:'LTX2/ltx-2.3-dev.safetensors',path:'/m/ltx.safetensors',size:1,info:null,family:'ltx-2'},
   {category:'text_encoders',name:'gemma_3_12B_it_fp8_e4m3fn.safetensors',path:'/m/g.safetensors',size:1,info:null},
   {category:'text_encoders',name:'ltx-2.3_text_projection_bf16.safetensors',path:'/m/p.safetensors',size:1,info:null,component:'ltx-2.3-text-projection'},
   {category:'vae',name:'LTX2/LTX23_video_vae_bf16.safetensors',path:'/m/v.safetensors',size:1,info:null},
   {category:'vae',name:'LTX2/LTX23_audio_vae_bf16.safetensors',path:'/m/a.safetensors',size:1,info:null,component:'ltx-2.3-audio-vae'}];
  window.__unexpected.push(command);return null;
 }};
"""


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    locales = sys.argv[3].split(',') if len(sys.argv) > 3 else ['en']
    widths = [1440, 1100, 760, 420]
    with sync_playwright() as p:
        browser = p.chromium.launch(headless=True)
        for locale in locales:
            for width in widths:
                context = browser.new_context(viewport={'width': width, 'height': 2400 if width < 800 else 1600})
                page = context.new_page()
                errors = []
                page.on('pageerror', lambda e: errors.append(str(e)))
                page.add_init_script(INIT.replace('LOCALE', json.dumps(locale)).replace('PLAN', json.dumps(PLAN)))
                page.goto(URL + '/tools/inpaint-fixture.html', wait_until='networkidle')
                opener = page.locator('[data-continuity-open]')
                expect(opener).to_be_visible(timeout=15000)
                opener.click()
                dialog = page.get_by_role('dialog')
                expect(dialog).to_be_visible()
                page.wait_for_timeout(300)
                dialog.screenshot(path=str(OUT / f'{locale}-{width}.png'))
                # Overlap check: no two visible interactive controls inside the dialog intersect.
                overlaps = dialog.evaluate('''d=>{const els=[...d.querySelectorAll('button,input,select,textarea')].filter(e=>e.offsetParent!==null&&e.checkVisibility({contentVisibilityAuto:true})&&!(e.type==='hidden'));
                  const r=els.map(e=>[e,e.getBoundingClientRect()]);const out=[];
                  for(let i=0;i<r.length;i++)for(let j=i+1;j<r.length;j++){const a=r[i][1],b=r[j][1];
                    if(a.width&&b.width&&a.left<b.right-1&&b.left<a.right-1&&a.top<b.bottom-1&&b.top<a.bottom-1)out.push((r[i][0].outerHTML.slice(0,60))+' X '+(r[j][0].outerHTML.slice(0,60)));}
                  const wide=els.filter(e=>e.getBoundingClientRect().right>d.getBoundingClientRect().right+1).map(e=>e.outerHTML.slice(0,60));
                  return {out,wide};}''')
                print(locale, width, 'overlaps', len(overlaps['out']), 'overflow', len(overlaps['wide']), 'errors', errors[:2])
                for o in overlaps['out'][:6]: print('  ', o)
                for o in overlaps['wide'][:4]: print('  wide', o)
                assert not overlaps['out'] and not overlaps['wide'], (locale, width)
                assert not errors, errors
                if width == 1440:
                    # Generation 1 shows the inherited main prompt; the drag handle moves the boundary (pair total kept).
                    expect(dialog.locator('[data-story-card]').first.locator('textarea').first).to_have_attribute('placeholder', re.compile('red coat'))
                    handle = dialog.locator('[data-story-handle="0"]')
                    box = handle.bounding_box(); bar = dialog.locator('.story-segbar').nth(1).bounding_box()
                    page.mouse.move(box['x'] + box['width'] / 2, box['y'] + box['height'] / 2); page.mouse.down()
                    page.mouse.move(box['x'] + bar['width'] / 6, box['y'] + box['height'] / 2, steps=5); page.mouse.up()
                    segs = page.evaluate('JSON.parse(localStorage.getItem("deas.pref.studio.run.continuity.ltx")).steps[1].segments.map(s=>s.seconds)')
                    assert segs[0] > 3 and abs(sum(segs) - 6) < 1e-6, segs
                    handle.focus(); page.keyboard.press('ArrowLeft')
                    segs2 = page.evaluate('JSON.parse(localStorage.getItem("deas.pref.studio.run.continuity.ltx")).steps[1].segments.map(s=>s.seconds)')
                    assert abs(segs2[0] - (segs[0] - 0.25)) < 1e-6, (segs, segs2)
                    # Edit References opens the References overlay ON TOP of the storyboard; a picked image becomes a reference.
                    dialog.locator('[data-story-open-references]').click()
                    refs = page.locator('dialog.references-overlay, dialog[data-references-overlay]').last
                    page.wait_for_timeout(400)
                    top = page.evaluate('(()=>{const ds=[...document.querySelectorAll("dialog")].filter(d=>d.open);return ds.map(d=>d.className)})()')
                    print('  open dialogs', top)
                    tile = page.get_by_text('portrait.png').last
                    tile.click()
                    page.locator('[data-video-role="reference"]').last.click()
                    page.screenshot(path=str(OUT / f'{locale}-refs-overlay.png'))
                    page.keyboard.press('Escape')
                    page.wait_for_timeout(300)
                    expect(dialog.locator('[data-story-ref]')).to_have_count(1)
                    focused = page.evaluate('document.activeElement?.getAttribute("data-story-open-references")')
                    assert focused is not None, 'focus did not return to Edit References'
                    guide = dialog.locator('[data-story-guide-image]').nth(2)
                    guide.select_option('/in/portrait.png')
                    dialog.locator('[data-story-card]').nth(1).locator('[data-story-guide-at="end"]').last.click()
                    expect(dialog.locator('[data-story-ref]')).to_contain_text(re.compile(r'2\D+2'))
                    expect(dialog.locator('[data-story-ref] input')).to_have_count(1)  # pinned: only strength, no second
                    page.wait_for_timeout(200)
                    dialog.screenshot(path=str(OUT / f'{locale}-{width}-refs.png'))
                context.close()
        browser.close()


if __name__ == '__main__':
    main()
