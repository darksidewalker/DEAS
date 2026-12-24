"""Compare videos and Assemble videos in real Chromium (PLAN R-01/R-02). Two generated VP9 clips of different size, rate and
length play through the web player path (what Windows uses): the shown pixels are checked in every view, with held last frame,
seek and frame step. The Linux surface is only measured here (its picture is `video_linux.rs`'s ignored GTK test). Both windows
are measured in every bundled locale at three widths. Mocked IPC; no native app, no GPU."""
import json
import subprocess
import tempfile
from io import BytesIO
from pathlib import Path
from playwright.sync_api import expect
import verify_postprocessing as runner
import verify_workspace_layout as layout
from verify_library_media_index import LOCALES, no_overflow

FIXTURE = layout.FIXTURE + r'''
const toolInvoke=window.__TAURI_INTERNALS__.invoke;
window.__tool=[];
window.__TAURI_INTERNALS__.convertFileSrc=path=>'/fixture-video/'+encodeURIComponent(path.split('/').at(-1));
const clip=(path,over)=>({path,name:path.split('/').at(-1),seconds:4,width:640,height:360,fpsNumerator:24,fpsDenominator:1,hasAudio:true,videoCodec:'vp9',pixelFormat:'yuv420p',audioCodec:'opus',sampleRate:48000,channels:2,...over});
window.__TAURI_INTERNALS__.invoke=async(c,a)=>{
 window.__tool.push({c,a});
 if(c==='native_media_list')return {path:a.path,parent:null,entries:['red-with-quite-a-long-output-name_original-00001-audio.webm','blue.webm'].map(n=>({name:n,path:a.path+'/'+n,kind:'file',symlink:false,media:'video',size:1,modified:1})),truncated:false};
 if(c==='native_media_reference_thumbnail')return a.path;
 if(c==='native_tve_finish_inspect')return a.paths.map(p=>clip(p,p.includes('blue')?{width:240,height:240,fpsNumerator:30,seconds:2,hasAudio:false}:{}));
 if(c==='native_video_assembly_plan')return {width:1280,height:360,columns:2,rows:1,fps:30,seconds:4,sounds:1};
 if(c==='native_video_assembly_status')return {id:'j',state:'succeeded',progress:1,seconds:4,path:'/out/a-long-folder-name/assembled-comparison-of-two-long-names-2.mp4',error:null,encoder:'libsvtav1'};
 if(c==='native_video_update')return a.action.kind==='status'?{position:1,duration:4,width:1280,height:360,paused:true,muted:false,volume:100,fps:30,compare:{amount:.5,zoom:1}}:null;
 if(c==='native_video_open')return null;
 return toolInvoke(c,a);
};
'''
RED, BLUE = '/out/raw/red-with-quite-a-long-output-name_original-00001-audio.webm', '/out/raw/blue.webm'
WINDOWS = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0'


def clips(folder):
    for name, source in (('red', 'color=red:s=640x360:r=24:d=4'), ('blue', 'color=blue:s=240x240:r=30:d=2')):
        subprocess.run(['ffmpeg', '-v', 'error', '-y', '-f', 'lavfi', '-i', source, '-c:v', 'libvpx-vp9', '-b:v', '200k',
                        '-cpu-used', '8', '-pix_fmt', 'yuv420p', str(folder/f'{name}.webm')], check=True)


def open_tool(page, tool, paths):
    page.evaluate('''([tool,paths])=>window.dispatchEvent(new CustomEvent('deas:open-video-tool',{detail:{tool,items:paths.map(p=>({name:p.split('/').at(-1),path:p,src:window.__TAURI_INTERNALS__.convertFileSrc(p),media:'video'}))}}))''', [tool, paths])


def near(got, want, what):
    assert all(abs(g-w) < 26 for g, w in zip(got, want)), (what, got, want)


def verify(browser, url, shots):
    from PIL import Image
    checks = []
    with tempfile.TemporaryDirectory() as made:
        folder = Path(made)
        clips(folder)

        def serve(route):
            target = route.request.url
            if '/fixture-video/' in target:
                data = (folder/('red.webm' if 'red' in target else 'blue.webm')).read_bytes()
                # Seeking needs range answers.
                span = route.request.headers.get('range')
                if span:
                    first, _, last = span.removeprefix('bytes=').partition('-')
                    lo, hi = int(first), int(last) if last else len(data)-1
                    route.fulfill(status=206, body=data[lo:hi+1], headers={'content-type': 'video/webm', 'accept-ranges': 'bytes', 'content-range': f'bytes {lo}-{hi}/{len(data)}'})
                else:
                    route.fulfill(body=data, headers={'content-type': 'video/webm', 'accept-ranges': 'bytes'})
            elif target.startswith(url):
                route.continue_()
            else:
                route.abort()

        def session(agent):
            context = browser.new_context(viewport={'width': 1600, 'height': 1000}, **({'user_agent': agent} if agent else {}))
            context.add_init_script(layout.collection.FIXTURE.replace('__MIXED__', 'false')+FIXTURE)
            context.route('**/*', serve)
            page = context.new_page()
            errors = []
            page.on('pageerror', lambda error: errors.append(str(error)))
            page.set_default_timeout(8000)
            page.goto(url, wait_until='domcontentloaded', timeout=30000)
            layout.collection.set_locale(page, 'en', '[data-node="studio"]')
            return context, page, errors

        context, page, errors = session(WINDOWS)
        try:
            open_tool(page, 'compare', [RED, BLUE])
            stage = page.locator('.video-compare-stage')
            expect(page.locator('[data-compare-play]')).to_be_enabled()

            def colour(x, y):
                """Colour at a share of the stage, as shown."""
                image = Image.open(BytesIO(stage.screenshot())).convert('RGB')
                return image.getpixel((int(image.width*x), int(image.height*y)))

            def view(mode, amount=None):
                page.locator(f'[data-compare-mode="{mode}"]').click()
                if amount is not None:
                    page.locator('[data-compare-amount]').evaluate('(e,v)=>{Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(e,v);e.dispatchEvent(new Event("input",{bubbles:true}));}', str(amount))
                page.wait_for_timeout(200)
            red, blue, black = (255, 0, 0), (0, 0, 255), (0, 0, 0)
            page.wait_for_timeout(500)
            near(colour(.25, .5), red, 'side A')
            near(colour(.75, .5), blue, 'side B')
            page.screenshot(path=str(shots/'compare-side-en.png'))
            view('wipe', .4)
            near(colour(.3, .5), red, 'wipe A')
            near(colour(.5, .5), blue, 'wipe B')
            near(colour(.9, .5), black, 'wipe: beside the narrower B, not A')
            page.screenshot(path=str(shots/'compare-wipe-en.png'))
            view('blend', .5)
            near(colour(.5, .5), (128, 0, 128), 'blend')
            view('difference', 0)
            near(colour(.5, .5), (255, 0, 255), 'difference')
            near(colour(.05, .5), red, 'difference beside B')
            page.locator('[data-compare-amount]').press('Home')
            box = stage.bounding_box()
            page.mouse.move(box['x']+box['width']*.5, box['y']+box['height']*.5)
            view('wipe', 0)
            page.mouse.move(box['x']+box['width']*.5, box['y']+box['height']*.5)
            page.mouse.wheel(0, -1400)
            page.wait_for_timeout(300)
            near(colour(.9, .5), blue, 'zoomed at the middle: B fills the stage')
            page.locator('[data-compare-fit]').click()
            page.wait_for_timeout(200)
            near(colour(.9, .5), black, 'fitted again')
            view('side')
            page.locator('[data-compare-seek]').evaluate('(e)=>{Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,"value").set.call(e,"3.5");e.dispatchEvent(new Event("input",{bubbles:true}));}')
            page.wait_for_timeout(600)
            times = page.evaluate('[...document.querySelectorAll(".wb-compare video")].map(v=>v.currentTime)')
            assert abs(times[0]-3.5) < .05 and 1.9 < times[1] <= 2.0, times
            near(colour(.75, .5), blue, 'held last frame of the short clip')
            page.locator('[data-frame-step="1"]').click()
            page.wait_for_timeout(300)
            stepped = page.evaluate('document.querySelector(".wb-compare video").currentTime')
            assert abs(stepped-(106.5/30)) < .01, stepped  # frame 105 of the 30 fps clock -> middle of 106
            page.keyboard.press('Space')
            page.wait_for_timeout(700)
            assert page.evaluate('document.querySelector(".wb-compare video").currentTime') > stepped
            checks.append('web player: side, wipe, blend, difference pixels; seek, step, Space, held short clip')

            def windows(kind):
                for locale in LOCALES:
                    page.locator('[data-video-tool-close]').click()
                    layout.collection.set_locale(page, locale, '[data-node="studio"]')
                    for tool, selector in (('compare', '[data-video-compare]'), ('assemble', '[data-video-assembly]')):
                        open_tool(page, tool, [RED, BLUE])
                        box = page.locator(selector)
                        expect(box).to_be_visible()
                        if tool == 'compare':
                            page.locator('[data-compare-mode="wipe"]').click()
                            expect(page.locator('.video-compare-notes')).to_be_visible()
                        else:
                            page.locator('[data-assembly="layout"]').select_option('grid')
                            if not page.locator('[data-assembly-labels]').is_checked():
                                page.locator('[data-assembly-labels]').check()
                            expect(page.locator('[data-assembly-verdict]')).to_be_visible()
                        for width in (1600, 1100, 720):
                            page.set_viewport_size({'width': width, 'height': 800})
                            page.wait_for_timeout(80)
                            no_overflow(page, selector)
                            if tool == 'compare':
                                s = page.locator('.video-compare-stage').bounding_box()
                                bar = page.locator('.video-compare-controls').bounding_box()
                                assert s['height'] > 220, (locale, width, s)
                                assert bar['y'] >= s['y']+s['height']-1 and bar['y']+bar['height'] <= 801, (locale, width, bar)
                                if kind == 'native':
                                    # NativeVideo shows its surface only when nothing covers these points.
                                    clear = page.locator('.native-video-surface').evaluate('el=>{const r=el.getBoundingClientRect();return r.height>220&&[[r.left+1,r.top+1],[r.right-1,r.top+1],[r.left+1,r.bottom-1],[r.right-1,r.bottom-1],[r.left+r.width/2,r.top+r.height/2]].every(([x,y])=>el.contains(document.elementFromPoint(x,y)));}')
                                    assert clear, (locale, width, 'native surface covered')
                            if locale in ('en', 'de', 'ja') and width in (1600, 720):
                                page.screenshot(path=str(shots/f'{tool}-{kind}-{locale}-{width}.png'))
                        page.set_viewport_size({'width': 1600, 'height': 1000})
                        if tool == 'compare':
                            page.locator('[data-video-tool-close]').click()
                    checks.append(f'{kind} {locale}: both windows at three widths')
            windows('web')
            assert not errors, errors
        finally:
            context.close()
        context, page, errors = session(None)
        try:
            open_tool(page, 'compare', [RED, BLUE])
            windows('native')
            page.locator('[data-video-tool-close]').click()
            # Entry points: Library → Media toolbar, and exactly two picked videos.
            layout.collection.set_locale(page, 'en', '[data-node="studio"]')
            page.locator('[data-node="optional-downloads"]').click()
            page.locator('[data-library-tab="media"]').click()
            expect(page.locator('[data-media-compare]')).to_be_visible()
            page.locator('.library-media .media-pick').first.check()
            assert page.get_by_role('button', name='Compare the two', exact=True).is_disabled()
            page.locator('.library-media .media-pick').nth(1).check()
            page.get_by_role('button', name='Compare the two', exact=True).click()
            expect(page.locator('.video-compare-stage .native-video-surface')).to_be_visible()
            page.keyboard.press('Escape')
            expect(page.locator('[data-video-compare]')).to_have_count(0)
            assert not page.evaluate("__tool.some(x=>x.c==='native_video_assembly_start')"), 'nothing exported by itself'
            checks.append('Library → Media: two picked videos open side by side; Escape closes')
            assert not errors, errors
        finally:
            context.close()
    result = {'status': 'PASS', 'kind': 'Chromium web player and geometry; mocked IPC', 'checks': checks, 'artifacts': str(shots)}
    (shots/'result.json').write_text(json.dumps(result, indent=2)+'\n', encoding='utf-8')
    print(json.dumps(result, indent=2))


if __name__ == '__main__':
    runner.verify = verify
    runner.main(artifact_root=Path(__file__).resolve().parents[1]/'output/playwright')
