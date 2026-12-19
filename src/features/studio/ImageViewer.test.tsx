import {cleanup,fireEvent,render,screen} from '@testing-library/react';
import {afterEach,beforeEach,expect,test,vi} from 'vitest';
import {I18nProvider} from '../../i18n/I18nProvider';
import {ImageViewer} from './ImageViewer';
// The viewer's video branch probes the frame rate through this module; keep it inert outside Tauri.
vi.mock('@tauri-apps/api/core',()=>({invoke:vi.fn(async()=>[{fpsNumerator:24,fpsDenominator:1}]),isTauri:vi.fn(()=>false),convertFileSrc:(p:string)=>p}));

beforeEach(()=>{
 localStorage.setItem('deas.locale.v1','en');
 vi.spyOn(HTMLElement.prototype,'getBoundingClientRect').mockReturnValue({left:0,top:0,width:800,height:600} as DOMRect);
});
afterEach(()=>{cleanup();vi.restoreAllMocks();localStorage.clear();});
function mount(width=100,height=50){
 const close=vi.fn();render(<I18nProvider><ImageViewer src="fixture.png" alt="picture" onClose={close}/></I18nProvider>);
 const image=screen.getByRole('dialog').querySelector('img')!;
 Object.defineProperties(image,{naturalWidth:{value:width},naturalHeight:{value:height}});fireEvent.load(image);
 return {close,image,box:document.querySelector('.wb-viewer-box')!};
}
test.each([[100,50,8],[100,200,3],[4000,1000,.2]])('fit fills the available edge without cropping (%i × %i)',(width,height,scale)=>{
 const {image}=mount(width,height);expect(image.style.transform).toContain(`scale(${scale})`);
 fireEvent.click(screen.getByRole('button',{name:'100%'}));expect(image.style.transform).toContain('scale(1)');
 fireEvent.click(screen.getByRole('button',{name:'Fit'}));expect(image.style.transform).toContain(`scale(${scale})`);
});
test('tiny images stay zoomable after an upscaled edge-fit',()=>{
 const {image,box}=mount(1,1);expect(image.style.transform).toContain('scale(600)');
 fireEvent.wheel(box,{deltaY:-100,clientX:200,clientY:150});
 expect(Number(image.style.transform.match(/scale\(([^)]+)\)/)![1])).toBeGreaterThan(600);
});
test('backdrop closes, while image/toolbar clicks and zoom do not',()=>{
 const {close,image,box}=mount();fireEvent.click(image);fireEvent.click(screen.getByRole('button',{name:'Zoom in'}));
 expect(close).not.toHaveBeenCalled();const before=image.style.transform;
 fireEvent.wheel(box,{deltaY:100,clientX:200,clientY:150});expect(image.style.transform).not.toBe(before);
 fireEvent.click(box);expect(close).toHaveBeenCalledTimes(1);
});
test.each(['.wb-viewer-tools','.wb-viewer'])('empty overlay background closes (%s)',selector=>{
 const {close}=mount();fireEvent.click(document.querySelector('.wb-viewer-name')!);expect(close).not.toHaveBeenCalled();
 fireEvent.click(document.querySelector(selector)!);expect(close).toHaveBeenCalledTimes(1);
});
test('dragging the picture onto the backdrop does not dismiss the viewer',()=>{
 const {close,image,box}=mount();
 fireEvent(image,new MouseEvent('pointerdown',{bubbles:true,button:0,clientX:100,clientY:100}));
 fireEvent(window,new MouseEvent('pointermove',{clientX:150,clientY:130}));fireEvent(window,new MouseEvent('pointerup'));
 fireEvent.click(box);expect(close).not.toHaveBeenCalled();
 fireEvent.click(box);expect(close).toHaveBeenCalledTimes(1);
});
test('Left/Right step through siblings, stop at the ends, skip text fields and modifiers; Escape still closes',()=>{
 const close=vi.fn(),prev=vi.fn(),next=vi.fn();
 const view=render(<I18nProvider><input data-outside/><ImageViewer src="a.png" alt="a" onClose={close} onNext={next} position={{index:0,total:2}}/></I18nProvider>);
 expect(document.querySelector('.wb-viewer-name')!.textContent).toContain('1 / 2');
 expect(screen.getByRole('button',{name:'Previous picture'})).toHaveProperty('disabled',true);
 fireEvent.keyDown(window,{key:'ArrowLeft'});expect(prev).not.toHaveBeenCalled();
 fireEvent.keyDown(window,{key:'ArrowRight',ctrlKey:true});fireEvent.keyDown(document.querySelector('[data-outside]')!,{key:'ArrowRight'});expect(next).not.toHaveBeenCalled();
 fireEvent.keyDown(window,{key:'ArrowRight'});expect(next).toHaveBeenCalledTimes(1);
 view.rerender(<I18nProvider><ImageViewer src="b.png" alt="b" onClose={close} onPrev={prev} position={{index:1,total:2}}/></I18nProvider>);
 expect(screen.getByRole('button',{name:'Next picture'})).toHaveProperty('disabled',true);
 fireEvent.keyDown(window,{key:'ArrowRight'});expect(next).toHaveBeenCalledTimes(1);
 fireEvent.click(screen.getByRole('button',{name:'Previous picture'}));fireEvent.keyDown(window,{key:'ArrowLeft'});expect(prev).toHaveBeenCalledTimes(2);
 fireEvent.keyDown(window,{key:'Escape'});expect(close).toHaveBeenCalledTimes(1);
});
test('a new picture refits instead of keeping the previous zoom',()=>{
 const close=vi.fn();const view=render(<I18nProvider><ImageViewer src="a.png" alt="a" onClose={close}/></I18nProvider>);
 const load=(w:number,h:number)=>{const image=screen.getByRole('dialog').querySelector('img')!;Object.defineProperties(image,{naturalWidth:{value:w,configurable:true},naturalHeight:{value:h,configurable:true}});fireEvent.load(image);return image;};
 load(100,50);fireEvent.click(screen.getByRole('button',{name:'100%'}));
 view.rerender(<I18nProvider><ImageViewer src="b.png" alt="b" onClose={close}/></I18nProvider>);
 expect(screen.getByRole('dialog').querySelector('img')!.style.visibility).toBe('hidden');
 expect(load(100,50).style.transform).toContain('scale(8)');
});
test('video items play in place: native controls, no zoom tools, siblings still step',()=>{
 const close=vi.fn(),next=vi.fn();
 render(<I18nProvider><ImageViewer src="clip.mp4" alt="clip" item={{name:'clip.mp4',src:'clip.mp4',media:'video'}} onClose={close} onNext={next} position={{index:0,total:1}}/></I18nProvider>);
 const dialog=screen.getByRole('dialog');
 expect(dialog.querySelector('video')).not.toBeNull();
 expect(dialog.querySelector('img')).toBeNull();
 expect(screen.queryByRole('button',{name:'Zoom in'})).toBeNull();
 expect(screen.queryByRole('button',{name:'Fit'})).toBeNull();
 expect(screen.getByRole('button',{name:'Next picture'})).toHaveProperty('disabled',false);
 fireEvent.keyDown(window,{key:'ArrowRight'});expect(next).toHaveBeenCalledTimes(1);
 const video=dialog.querySelector('video')!;
 fireEvent.keyDown(video,{key:'ArrowRight'});expect(next).toHaveBeenCalledTimes(1);
 fireEvent.keyDown(window,{key:'Escape'});expect(close).toHaveBeenCalledTimes(1);
});
test('a video item reports each end once and keeps the frame-step buttons reachable',()=>{
 const onEnded=vi.fn();
 render(<I18nProvider><ImageViewer src="asset://v.mp4" alt="clip" item={{name:'v.mp4',path:'/v.mp4',src:'asset://v.mp4',media:'video'}} video={{onEnded}} onClose={()=>{}}/></I18nProvider>);
 const el=document.querySelector('[data-viewer-video]');
 expect(el).not.toBeNull();
 fireEvent.ended(el!);
 expect(onEnded).toHaveBeenCalledTimes(1);
 expect(screen.getByRole('button',{name:'One frame forward (. or Shift+→)'})).toBeTruthy();
 expect(screen.getByRole('button',{name:'One frame back (, or Shift+←)'})).toBeTruthy();
});
