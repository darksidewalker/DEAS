"""Region editor and the image dial rows: real Chromium geometry, mouse and keyboard; synthetic IPC, no models/backend.

Run: uv run --no-project --with playwright==1.64.1 python tools/verify_regions.py
"""
import json
from playwright.sync_api import expect
import verify_continuity as continuity
import verify_postprocessing as runner

NIGHT, DAWN = 'dials/moss_night.safetensors', 'dials/moss_dawn.safetensors'
FIXTURE = continuity.INIT + r"""
localStorage.setItem('deas.pref.studio.run.pipeline','"t2i"');
localStorage.setItem('deas.pref.studio.run.checkpoint',JSON.stringify(CHECKPOINT));
localStorage.setItem('deas.pref.studio.run.imageDials',JSON.stringify({'moss-image':[{dial:'dials/moss_night.safetensors',strength:4,on:true},{dial:'dials/moss_dawn.safetensors',strength:-2,on:true}]}));
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener(){}};
const previousInvoke=window.__TAURI_INTERNALS__.invoke;
const file=(category,name,family)=>({category,name,family,path:'/m/'+category+'/'+name,size:1,info:null});
window.__TAURI_INTERNALS__.invoke=async(command,args={})=>{
 if(command==='native_audio_enhance_install_status')return {running:false,mode:'',stage:'',downloaded:0,total:0};
 if(command==='native_dial_catalog')return {dials:[],dropped:0,truncated:false};
 if(command==='native_models_scan')return [file('checkpoints','sdxl.safetensors','sdxl'),file('diffusion_models','moss.safetensors','moss-image'),file('text_encoders','qwen3.5_9b.safetensors'),file('vae','flux2-vae.safetensors')];
 if(command==='native_recipe_prerequisites')return {baseUrl:args.baseUrl,recipeId:'checkpoint-text-to-image-diagnostic',version:1,missingNodes:[],generationReady:false,allowlist:{
  nodes:['CheckpointLoaderSimple','CLIPTextEncode','EmptyLatentImage','KSampler','VAEDecode','SaveImage','UNETLoader','CLIPLoader','VAELoader','EmptyFlux2LatentImage','SkipLayerGuidanceDiTSimple','MAIDialRack','ConditioningSetAreaPercentage','ConditioningCombine'],
  checkpoints:['sdxl.safetensors'],diffusionModels:['moss.safetensors'],textEncoders:['qwen3.5_9b.safetensors'],vaes:['flux2-vae.safetensors'],clipTypes:['moss_image'],loras:['dials/moss_night.safetensors','dials/moss_dawn.safetensors'],samplers:['euler'],schedulers:['simple']}};
 return previousInvoke(command,args);
};
"""
GEOMETRY = r"""()=>{const r=e=>{const b=e.getBoundingClientRect();return {left:b.left,top:b.top,right:b.right,bottom:b.bottom,width:b.width,height:b.height};};
 const d=document.querySelector('[data-region-editor]'),body=d.querySelector('.region-editor-body');
 return {dialog:r(d),canvas:r(d.querySelector('[data-region-canvas]')),body:{scroll:body.scrollWidth,client:body.clientWidth},page:document.documentElement.scrollWidth,
  tools:[...d.querySelectorAll('.region-tools')].map(g=>({group:r(g),parts:[...g.children].map(r)}))};}"""
SHELL = "()=>[...document.querySelectorAll('.wb-body,.wb-side,.wb-stage')].map(e=>{const b=e.getBoundingClientRect();return [b.left,b.top,b.width,b.height];})"


def apart(a, b):
    return a['right'] <= b['left'] + 1 or b['right'] <= a['left'] + 1 or a['bottom'] <= b['top'] + 1 or b['bottom'] <= a['top'] + 1


def saved(page, key):
    return page.evaluate(f"JSON.parse(localStorage.getItem('deas.pref.studio.run.{key}'))")


def open_page(browser, url, locale, checkpoint):
    context = browser.new_context(viewport={'width': 1440, 'height': 960}, reduced_motion='reduce')
    page = context.new_page()
    page.errors = []
    page.on('pageerror', lambda error: page.errors.append(str(error)))
    page.add_init_script(FIXTURE.replace('LOCALE', json.dumps(locale)).replace('CHECKPOINT', json.dumps(checkpoint)))
    page.goto(url + '/tools/inpaint-fixture.html', wait_until='domcontentloaded')
    return context, page


def verify(browser, url, shots):
    checks = []
    for locale in ('en', 'de', 'fr', 'ja', 'ko-KR', 'ru', 'tr', 'zh'):
        context, page = open_page(browser, url, locale, 'sdxl.safetensors')
        try:
            opener = page.locator('[data-open-regions]')
            expect(opener).to_be_visible()
            before = page.evaluate(SHELL)
            opener.click()
            dialog = page.locator('[data-region-editor]')
            expect(dialog.locator('[data-region-close]')).to_be_focused()
            assert page.evaluate(SHELL) == before, 'the editor moved the shell'
            c = dialog.locator('[data-region-canvas]').bounding_box()
            at = lambda x, y: (c['x'] + x * c['width'], c['y'] + y * c['height'])
            drag = lambda a, b: (page.mouse.move(*at(*a)), page.mouse.down(), page.mouse.move(*at((a[0] + b[0]) / 2, (a[1] + b[1]) / 2)), page.mouse.move(*at(*b)), page.mouse.up())
            drag((0.05, 0.1), (0.45, 0.9))
            drag((0.55, 0.2), (0.95, 0.7))
            rows = saved(page, 'regions')
            assert len(rows) == 2 and abs(rows[0]['x'] - 0.05) < 0.011 and abs(rows[0]['width'] - 0.4) < 0.011 and abs(rows[1]['height'] - 0.5) < 0.011, rows
            # Move the second box past the edge, then resize it by its corner.
            drag((0.75, 0.45), (0.9, 0.45))
            row = saved(page, 'regions')[1]
            assert abs(row['x'] + row['width'] - 1) < 1e-6 and abs(row['width'] - rows[1]['width']) < 1e-6, row
            corner = dialog.locator('[data-region-box="1"] [data-region-corner]').bounding_box()
            page.mouse.move(corner['x'] + 8, corner['y'] + 8)
            page.mouse.down()
            page.mouse.move(*at(0.9, 0.95))
            page.mouse.up()
            grown = saved(page, 'regions')[1]
            assert grown['x'] == row['x'] and grown['width'] < row['width'] and grown['height'] > row['height'], (row, grown)
            dialog.locator('[data-region-box="0"]').focus()
            page.keyboard.press('ArrowRight')
            assert abs(saved(page, 'regions')[0]['x'] - rows[0]['x'] - 0.01) < 1e-6
            prompts = dialog.locator('textarea')
            prompts.nth(0).fill('a red fox in the snow')
            prompts.nth(1).fill('a blue owl on a branch, ' * 6)
            for width, height in ((1440, 960), (1024, 700), (760, 900), (390, 844), (320, 480)):
                page.set_viewport_size({'width': width, 'height': height})
                page.wait_for_timeout(60)
                label, g = f'{locale}:{width}x{height}', page.evaluate(GEOMETRY)
                d = g['dialog']
                assert g['page'] <= width + 1 and d['left'] >= -1 and d['right'] <= width + 1 and d['top'] >= -1 and d['bottom'] <= height + 1, (label, 'leaves the window', d)
                assert g['body']['scroll'] <= g['body']['client'] + 1, (label, 'overflows sideways', g['body'])
                assert abs(g['canvas']['width'] / g['canvas']['height'] - c['width'] / c['height']) < 0.02 and g['canvas']['width'] > 150, (label, 'canvas shape', g['canvas'])
                for group in g['tools']:
                    for i, a in enumerate(group['parts']):
                        assert a['left'] >= group['group']['left'] - 1 and a['right'] <= group['group']['right'] + 1, (label, 'control leaves its row', a, group['group'])
                        assert all(apart(a, b) for b in group['parts'][i + 1:]), (label, 'controls overlap')
                if locale in ('en', 'de', 'ja') and width in (1440, 390):
                    page.screenshot(path=str(shots / f'regions-{label.replace(":", "-")}.png'))
                checks.append(label)
            page.set_viewport_size({'width': 1440, 'height': 960})
            page.keyboard.press('Escape')
            expect(dialog).to_have_count(0)
            expect(opener).to_be_focused()
            assert not page.errors, page.errors
        finally:
            context.close()
        context, page = open_page(browser, url, locale, 'moss.safetensors')
        try:
            page.locator('[data-open-dials]').click()
            panel = page.locator('[data-dials-settings]')
            expect(panel.locator('[data-dial-row]')).to_have_count(2)
            # The grip reorders with a real mouse drag and with the keyboard.
            grips = panel.locator('[data-dial="move"]')
            a, b = grips.nth(0).bounding_box(), panel.locator('[data-dial-row]').nth(1).bounding_box()
            page.mouse.move(a['x'] + 5, a['y'] + 5)
            page.mouse.down()
            page.mouse.move(a['x'] + 5, a['y'] + 15, steps=3)
            page.mouse.move(a['x'] + 5, b['y'] + b['height'] - 3, steps=5)
            page.mouse.up()
            order = lambda: [r['dial'] for r in saved(page, 'imageDials')['moss-image']]
            assert order() == [DAWN, NIGHT], order()
            grips.nth(1).focus()
            page.keyboard.press('ArrowUp')
            assert order() == [NIGHT, DAWN], order()
            expect(grips.nth(0)).to_be_focused()
            for width in (1440, 390):
                page.set_viewport_size({'width': width, 'height': 844})
                page.wait_for_timeout(60)
                assert panel.locator('.continuity-overlay-body').evaluate('e=>e.scrollWidth<=e.clientWidth+1'), (locale, width, 'dials overflow')
                if locale in ('en', 'de'):
                    page.screenshot(path=str(shots / f'moss-dials-{locale}-{width}.png'))
                checks.append(f'{locale}:dials:{width}')
            assert not page.errors, page.errors
        finally:
            context.close()
    result = {'status': 'PASS', 'checksPassed': len(checks), 'kind': 'Chromium geometry, mouse and keyboard; synthetic IPC only', 'screenshots': str(shots)}
    print(json.dumps(result))


if __name__ == '__main__':
    from pathlib import Path
    runner.verify = verify
    runner.main(artifact_root=Path(__file__).resolve().parents[1] / 'output/playwright')
