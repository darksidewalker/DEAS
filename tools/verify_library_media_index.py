"""Library → Media index UI and TVE Finish in real Chromium (PLAN L-06 M5–M7): filter bar, details rating/tags/notes and
the bulk dialog in every bundled locale at wide and narrow widths. Strict mocked IPC; no native app,
no index database, no models."""
import json
from pathlib import Path
from playwright.sync_api import expect
import verify_postprocessing as runner
import verify_workspace_layout as layout

FIXTURE = layout.FIXTURE + r'''
window.__indexCalls=[];
const indexInvoke=window.__TAURI_INTERNALS__.invoke;
const entry=(path,media='image')=>({name:path.split('/').at(-1),path,kind:'file',symlink:false,media,size:1,modified:1765000000});
window.__TAURI_INTERNALS__.invoke=async(c,a)=>{
 window.__indexCalls.push({c,a});
 if(c==='native_media_list')return {path:a.path,parent:null,entries:['dragon-hoard.png','night-street.png','clip.mp4'].map(n=>entry(a.path+'/'+n,n.endsWith('.mp4')?'video':'image')),truncated:false};
 if(c==='native_media_thumbnail'||c==='native_media_reference_thumbnail')return a.path;
 if(c==='native_media_star_status')return {starred:false,unavailable:null};
 if(c==='native_media_metadata')return [];
 if(c==='native_media_index_get')return a.paths.map(path=>({path,rating:4,tags:['keeper','release candidate','a rather long tag name'],notes:''}));
 if(c==='native_media_index_set')return a.change.paths.map(path=>({path,rating:a.change.rating??4,tags:['keeper'],notes:a.change.notes??''}));
 if(c==='native_media_index_scan')return {scanned:3,indexed:0,unchanged:3,removed:0,reassociated:0,failed:0,truncated:false,cancelled:false};
 if(c==='native_media_index_query')return {entries:[{...entry(a.query.scope+'/2026-12/dragon-hoard.png'),name:'2026-12/dragon-hoard.png'}],total:1,truncated:false,facets:{
  media:[{value:'image',count:1}],
  model:[{value:'MOSS/dasiwa_moss_twilightkiss_sft_int8_row-wise_convrot_runtime_mixed.safetensors',count:438},{value:'Krea2/DaSiWa-Krea2-Turbo-UC-DarkDesire-v3.safetensors',count:444}],
  lora:[{value:'Krea2/DaSiWa_AlluringAbyss_Krea2-v1.safetensors',count:212}],family:[{value:'krea-2',count:720},{value:'',count:94}],
  rating:[{value:'5',count:3},{value:'0',count:2000}],month:[{value:'2026-12',count:563}],tag:[{value:'keeper',count:4}],review:[{value:'keep',count:12},{value:'',count:2136}],posted:[{value:'Civitai',count:7},{value:'',count:2141}]}};
 if(c==='native_tve_finish_inspect')return a.paths.map(p=>({path:p,name:p.split('/').at(-1),seconds:8,width:1216,height:704,fpsNumerator:24,fpsDenominator:1,hasAudio:true,videoCodec:'av1',pixelFormat:'yuv420p',audioCodec:'aac',sampleRate:48000,channels:2}));
 if(c==='native_tve_finish_plan')return {mode:'encode',reason:'trim',seconds:a.request.clips.reduce((n,c)=>n+c.end-c.start,0),width:1216,height:704};
 if(c==='native_tve_finish_status')return null;
 return indexInvoke(c,a);
};
'''

LOCALES = ['en', 'de', 'fr', 'ja', 'ko-KR', 'ru', 'tr', 'zh']


def no_overflow(page, selector):
    """Every visible child stays inside the box horizontally and the page never scrolls sideways."""
    assert page.evaluate('document.documentElement.scrollWidth<=innerWidth+1'), selector
    assert page.locator(selector).evaluate('''el=>{const b=el.getBoundingClientRect();return [...el.querySelectorAll('button,select,input,textarea,label')].filter(n=>n.offsetParent).every(n=>{const r=n.getBoundingClientRect();return r.left>=b.left-1&&r.right<=b.right+1;});}'''), selector


def verify(browser, url, shots):
    context = browser.new_context(viewport={'width': 1600, 'height': 1000})
    context.add_init_script(layout.collection.FIXTURE.replace('__MIXED__', 'false')+FIXTURE)
    context.route('**/*', lambda route: route.continue_() if route.request.url.startswith(url) else route.abort())
    checks = []
    try:
        page = context.new_page()
        errors = []
        page.on('pageerror', lambda error: errors.append(str(error)))
        page.set_default_timeout(8000)
        page.goto(url, wait_until='domcontentloaded', timeout=30000)
        for locale in LOCALES:
            layout.collection.set_locale(page, locale, '[data-node="studio"]')
            page.locator('[data-node="optional-downloads"]').click()
            page.locator('[data-library-tab="media"]').click()
            expect(page.locator('[data-library-media]')).to_be_visible()
            calls = page.evaluate('__indexCalls.filter(x=>/native_media_index_(scan|query|set|restore)/.test(x.c)).length')
            toggle = page.locator('[data-media-filters]')
            if toggle.get_attribute('aria-pressed') != 'true':
                assert calls == page.evaluate('__indexCalls.filter(x=>/native_media_index_(scan|query|set|restore)/.test(x.c)).length')
                toggle.click()
            expect(page.locator('[data-media-index-bar]')).to_be_visible()
            expect(page.locator('[data-media-facet="model"] option')).to_have_count(3)
            page.locator('.library-media .media-list button[data-media]').first.click()
            details = page.locator('[data-media-index-details]')
            expect(details).to_be_visible()
            expect(details.locator('[data-media-rate]')).to_have_count(5)
            for width in [1600, 1100, 720]:
                page.set_viewport_size({'width': width, 'height': 1000})
                page.wait_for_timeout(120)
                no_overflow(page, '[data-media-index-bar]')
                no_overflow(page, '[data-media-index-details]')
                bar = page.locator('[data-media-index-bar]').bounding_box()
                files = page.locator('.library-media .media-files').bounding_box()
                assert files['y'] >= bar['y']+bar['height']-1, (locale, width, bar, files)
                assert files['height'] > 120, (locale, width, files)
                stars = details.locator('[data-media-rate]').evaluate_all('es=>es.map(e=>{const r=e.getBoundingClientRect();return [Math.round(r.top),Math.round(r.height)];})')
                assert len({s[0] for s in stars}) == 1 and all(s[1] >= 24 for s in stars), (locale, width, stars)
                if locale in ('en', 'de', 'ja') and width in (1600, 720):
                    page.screenshot(path=str(shots/f'media-index-{locale}-{width}.png'))
            page.set_viewport_size({'width': 1600, 'height': 1000})
            checks.append(f'{locale}: bar, details, three widths')
        # Bulk dialog (English) and the shared skin on its buttons.
        layout.collection.set_locale(page, 'en', '[data-node="studio"]')
        page.locator('[data-node="optional-downloads"]').click()
        page.locator('[data-library-tab="media"]').click()
        page.locator('.library-media .media-pick').first.check()
        page.locator('[data-media-bulk-action]').first.click()
        dialog = page.locator('[data-media-index-bulk]')
        expect(dialog).to_be_visible()
        assert dialog.locator('[data-confirm-dialog]').evaluate('e=>getComputedStyle(e).borderRadius')!='0px'
        page.screenshot(path=str(shots/'media-index-bulk-en.png'))
        dialog.get_by_role('button', name='Cancel', exact=True).click()
        # Review overlay: toolbar wraps inside the window, Info panel beside the picture, Esc closes.
        page.locator('.library-media .media-pick').first.uncheck()
        for width in [1600, 720]:
            page.set_viewport_size({'width': width, 'height': 900})
            page.locator('[data-media-review]').click()
            review = page.get_by_role('dialog', name='Review', exact=True)
            expect(review).to_be_visible()
            page.keyboard.press('i')
            expect(page.locator('[data-review-info]')).to_be_visible()
            no_overflow(page, '.wb-viewer-tools')
            box = page.locator('.wb-viewer-box').bounding_box()
            aside = page.locator('.wb-viewer-aside').bounding_box()
            assert box['width'] > 200 and box['height'] > 150, (width, box)
            assert aside['x'] >= box['x']+box['width']-1 or aside['y'] >= box['y']+box['height']-1, (width, box, aside)
            page.screenshot(path=str(shots/f'media-review-en-{width}.png'))
            page.keyboard.press('i')
            page.keyboard.press('Escape')
            expect(review).to_have_count(0)
        checks.append('review overlay: toolbar wraps, info panel beside/below, Esc closes')
        assert not page.evaluate('__indexCalls.some(x=>/native_media_index_(set|restore)|native_media_(star|delete|trash)\\b|native_tve_finish_start/.test(x.c))'), 'browsing, review and the Finish list wrote or exported nothing'
        # TVE → Finish (P-09b2b: now the processing queue): two clips from Media become one merge group; rows, the export
        # verdict and the watermark controls stay inside the panel.
        layout.collection.set_locale(page, 'en', '[data-node="studio"]')
        page.locator('[data-studio-tab="tve"]').click()
        page.evaluate("window.dispatchEvent(new CustomEvent('deas:send-to-tve-finish',{detail:['17-57-59-a-very-long-h3-output-name_original-00001-audio.mp4','second.mp4'].map(n=>({name:n,src:'/x/'+n,media:'video',path:'/out/raw/'+n}))}))")
        finish = page.locator('[data-tve-queue]')
        expect(finish.locator('[data-tve-queue-item]')).to_have_count(2)
        expect(finish.locator('[data-tve-finish-verdict]')).to_be_visible()
        # Open the first row so its Cut/Finish controls (incl. the Sound label) are measured too.
        finish.locator('[data-tve-queue-summary]').first.click()
        # The watermark controls render only while the switch is on (owner density request), so turn it on before measuring them.
        page.locator('[data-tve-finish-watermark]').click()
        for width in [1600, 1100, 720]:
            page.set_viewport_size({'width': width, 'height': 1000})
            page.wait_for_timeout(150)
            no_overflow(page, '[data-tve-queue]')
            for label in ['.tve-finish-mark legend label']:
                assert page.locator(label).first.evaluate('e=>e.getBoundingClientRect().height') < 32, (width, label, 'one line')
            preview = page.locator('[data-tve-finish-preview]').bounding_box()
            assert preview['width'] < 400, (width, preview)
            finish.scroll_into_view_if_needed()
            if width in (1600, 720):
                finish.screenshot(path=str(shots/f'tve-queue-en-{width}.png'))
        checks.append('TVE queue: two clips from Media as one group, rows, verdict and watermark controls inside the panel at three widths')
        assert not errors, errors
        result = {'status': 'PASS', 'kind': 'Chromium geometry; strict mocked IPC; no native index or models', 'checks': checks+['bulk dialog skin', 'no writes while browsing'], 'artifacts': str(shots)}
        (shots/'result.json').write_text(json.dumps(result, indent=2)+'\n', encoding='utf-8')
        print(json.dumps(result, indent=2))
    finally:
        context.close()


if __name__ == '__main__':
    runner.verify = verify
    runner.main(artifact_root=Path(__file__).resolve().parents[1]/'output/playwright')
